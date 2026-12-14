using System.Security.Cryptography;
using System.Text;

namespace Keystead;

/// The key a Keystead password opens: RSA in the TPM, through Windows' Platform Crypto
/// Provider, made with the password as its usage authorisation, so the TPM checks the
/// password itself and stops answering after too many wrong ones, as the Mac's Secure
/// Enclave checks Apple's application password. Its PKCS#1 v1.5 signatures are the same
/// for the same message every time, so its signature over the device's challenge is a key
/// only this PC's TPM gives, and only for the password (docs/format.md, "The account secret
/// on Windows"). The key can't be exported.
internal sealed class TpmPasswordKey : IDisposable
{
    private const string ProviderName = "Microsoft Platform Crypto Provider";
    private static readonly CngProvider Provider = new(ProviderName);
    /// Windows' name for a key's PIN, which the Platform Crypto Provider takes as the
    /// usage authorisation the TPM checks.
    private const string PinProperty = "SmartCardPin";

    /// The password wasn't taken: what to say, under the field.
    public class Refused(string message) : Exception(message);

    /// The password wasn't the one: the TPM said so.
    public sealed class WrongPassword() : Refused("The password is incorrect. Try again.");

    /// The TPM stopped taking passwords for a while after too many wrong ones.
    public sealed class LockedOut() : Refused(
        "This PC's TPM is refusing passwords for a while after too many wrong ones. Try again later.");

    private readonly CngKey key;

    private TpmPasswordKey(CngKey key) => this.key = key;

    /// Makes the key in the TPM, protected by `password`. Making an RSA key in a TPM can take a
    /// few seconds.
    public static TpmPasswordKey Create(string name, string password)
    {
        var pin = Pin(password);
        try
        {
            var parameters = new CngKeyCreationParameters
            {
                Provider = Provider,
                KeyUsage = CngKeyUsages.Signing,
                ExportPolicy = CngExportPolicies.None,
                KeyCreationOptions = CngKeyCreationOptions.OverwriteExistingKey,
            };
            parameters.Parameters.Add(new CngProperty("Length", BitConverter.GetBytes(2048), CngPropertyOptions.None));
            parameters.Parameters.Add(new CngProperty(PinProperty, pin, CngPropertyOptions.None));
            return new TpmPasswordKey(CngKey.Create(CngAlgorithm.Rsa, name, parameters));
        }
        finally
        {
            CryptographicOperations.ZeroMemory(pin);
        }
    }

    /// Opens a key made before, without any prompt of Windows' own.
    public static TpmPasswordKey Open(string name) => new(CngKey.Open(name, Provider, CngKeyOpenOptions.Silent));

    public static bool Exists(string name)
    {
        try
        {
            return CngKey.Exists(name, Provider);
        }
        catch (CryptographicException)
        {
            return false;
        }
    }

    /// Deletes a key, if there is one by this name.
    public static void Delete(string name)
    {
        if (Exists(name))
        {
            using var key = CngKey.Open(name, Provider, CngKeyOpenOptions.Silent);
            key.Delete();
        }
    }

    /// The key's public key, as SubjectPublicKeyInfo, as Windows Hello gives its own.
    public byte[] PublicKey()
    {
        using var rsa = new RSACng(key);
        return rsa.ExportSubjectPublicKeyInfo();
    }

    /// Signs with SHA-256 and PKCS#1 v1.5, once the TPM has taken the password.
    public byte[] Sign(byte[] data, string password)
    {
        var pin = Pin(password);
        try
        {
            key.SetProperty(new CngProperty(PinProperty, pin, CngPropertyOptions.None));
            using var rsa = new RSACng(key);
            return rsa.SignData(data, HashAlgorithmName.SHA256, RSASignaturePadding.Pkcs1);
        }
        catch (CryptographicException error)
        {
            throw Refusal(error);
        }
        finally
        {
            CryptographicOperations.ZeroMemory(pin);
        }
    }

    public void Dispose() => key.Dispose();

    /// The password as Windows takes a PIN: UTF-16, ending in a zero.
    private static byte[] Pin(string password) => Encoding.Unicode.GetBytes(password + "\0");

    /// What a refusal means: the wrong password, the TPM waiting after too many, or else.
    private static Exception Refusal(CryptographicException error) => error.HResult switch
    {
        // NTE_PERM, as the Platform Crypto Provider says it; TPM_E_AUTHFAIL, TPM_20_E_AUTH_FAIL,
        // TPM_20_E_BAD_AUTH, and the smart card providers' wrong PIN.
        unchecked((int)0x80090010) or unchecked((int)0x80280001) or unchecked((int)0x8028008E)
            or unchecked((int)0x802800A2) or unchecked((int)0x8010006B) => new WrongPassword(),
        // TPM_E_DEFEND_LOCK_RUNNING, TPM_20_E_LOCKOUT, the providers' blocked PIN.
        unchecked((int)0x80280803) or unchecked((int)0x80280921) or unchecked((int)0x8010006C) => new LockedOut(),
        _ => new CryptographicException($"This PC's TPM couldn't use Keystead's key ({error.Message.Trim()}).", error),
    };
}
