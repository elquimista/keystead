using System.Security.Cryptography;
using Keystead.Core;

namespace Keystead;

/// This PC's sign-in key: an ECDSA P-256 key in the TPM, through Windows' Platform Crypto
/// Provider, so it can't be copied off the PC. It signs without asking; unlocking, with
/// Windows Hello, is what stands before the core using it. The Mac app's counterpart is its
/// Secure Enclave key.
internal sealed class TpmSigner : DeviceSigner, IDisposable
{
    private const string ProviderName = "Microsoft Platform Crypto Provider";
    private static readonly CngProvider Provider = new(ProviderName);

    private readonly CngKey key;
    private readonly ECDsaCng ecdsa;
    private readonly byte[] publicKey;

    private TpmSigner(CngKey key)
    {
        this.key = key;
        ecdsa = new ECDsaCng(key);
        // SEC1, uncompressed: 0x04, then x and y.
        var point = ecdsa.ExportParameters(includePrivateParameters: false).Q;
        publicKey = [0x04, .. point.X!, .. point.Y!];
    }

    /// The key's name in Windows' key storage, one per device.
    public static string KeyName(string deviceId) => $"Keystead sign-in key {deviceId}";

    /// Whether this PC has a TPM that Windows can keep keys in.
    public static bool IsAvailable()
    {
        try
        {
            CngKey.Exists("Keystead TPM probe", Provider);
            return true;
        }
        catch (CryptographicException)
        {
            return false;
        }
    }

    /// Makes a new key in the TPM, which can't be exported.
    public static TpmSigner Create(string name)
    {
        var parameters = new CngKeyCreationParameters
        {
            Provider = Provider,
            KeyUsage = CngKeyUsages.Signing,
            ExportPolicy = CngExportPolicies.None,
        };
        return new TpmSigner(CngKey.Create(CngAlgorithm.ECDsaP256, name, parameters));
    }

    /// Opens a key made before.
    public static TpmSigner Open(string name) => new(CngKey.Open(name, Provider));

    /// Deletes a key, if there is one by this name.
    public static void Delete(string name)
    {
        if (CngKey.Exists(name, Provider))
        {
            using var key = CngKey.Open(name, Provider);
            key.Delete();
        }
    }

    /// Whether the private key stays in the TPM: Windows refuses to export it.
    public bool IsNotExportable => key.ExportPolicy == CngExportPolicies.None;

    public byte[] PublicKey() => (byte[])publicKey.Clone();

    /// Signs with SHA-256; .NET's ECDSA signatures are already raw r‖s, 64 bytes.
    public byte[] Sign(byte[] message)
    {
        try
        {
            return ecdsa.SignData(message, HashAlgorithmName.SHA256);
        }
        catch (CryptographicException error)
        {
            throw new CoreException.Failed($"The TPM couldn't sign: {error.Message}");
        }
    }

    public void Dispose()
    {
        ecdsa.Dispose();
        key.Dispose();
    }
}
