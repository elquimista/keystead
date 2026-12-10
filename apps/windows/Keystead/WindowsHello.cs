using Windows.Security.Credentials;
using Windows.Security.Cryptography;
using Windows.Storage.Streams;

namespace Keystead;

/// Windows Hello's key for this build (`KeyCredentialManager`): RSA, with signatures that
/// are the same every time, made only after the person's PIN, face or fingerprint. Its
/// signature over the device's challenge opens the account secret (docs/format.md).
/// Windows Hello shows its own prompt for each signature; it may open behind the window.
internal static class WindowsHello
{
    /// Windows Hello refused or was cancelled: what it said, for the window.
    public sealed class Refused(string message, bool cancelled) : Exception(message)
    {
        /// The person cancelled; nothing to say about it.
        public bool Cancelled { get; } = cancelled;
    }

    /// Whether Windows Hello is set up for this Windows user, on the desktop.
    public static async Task<bool> IsAvailableAsync() => await KeyCredentialManager.IsSupportedAsync();

    /// Makes the key, replacing one this build made before. Windows Hello asks.
    public static async Task<KeyCredential> CreateAsync(string name) =>
        Credential(
            await KeyCredentialManager.RequestCreateAsync(name, KeyCredentialCreationOption.ReplaceExisting),
            "make its key");

    /// The key made before, or nil if Windows Hello no longer has it, as after a PIN reset.
    public static async Task<KeyCredential?> OpenAsync(string name)
    {
        var result = await KeyCredentialManager.OpenAsync(name);
        return result.Status == KeyCredentialStatus.NotFound ? null : Credential(result, "open its key");
    }

    /// Signs `data`. Windows Hello asks.
    public static async Task<byte[]> SignAsync(KeyCredential key, byte[] data)
    {
        var result = await key.RequestSignAsync(CryptographicBuffer.CreateFromByteArray(data));
        if (result.Status != KeyCredentialStatus.Success)
        {
            throw Refusal(result.Status, "sign");
        }
        return Bytes(result.Result);
    }

    /// The key's public key, as Windows gives it.
    public static byte[] PublicKey(KeyCredential key) => Bytes(key.RetrievePublicKey());

    /// Deletes the key, if there is one.
    public static async Task DeleteAsync(string name)
    {
        try
        {
            await KeyCredentialManager.DeleteAsync(name);
        }
        catch (Exception)
        {
            // Not there: nothing to delete.
        }
    }

    private static KeyCredential Credential(KeyCredentialRetrievalResult result, string what) =>
        result.Status == KeyCredentialStatus.Success
            ? result.Credential
            : throw Refusal(result.Status, what);

    private static Refused Refusal(KeyCredentialStatus status, string what) => new(
        Describe(status, what),
        status is KeyCredentialStatus.UserCanceled or KeyCredentialStatus.UserPrefersPassword);

    private static byte[] Bytes(IBuffer buffer)
    {
        CryptographicBuffer.CopyToByteArray(buffer, out var bytes);
        return bytes;
    }

    private static string Describe(KeyCredentialStatus status, string what) => status switch
    {
        KeyCredentialStatus.UserCanceled => "Windows Hello was cancelled.",
        KeyCredentialStatus.UserPrefersPassword => "Windows Hello was cancelled.",
        KeyCredentialStatus.SecurityDeviceLocked =>
            "Windows Hello is locked after too many tries. Try again later.",
        KeyCredentialStatus.NotFound => "Windows Hello doesn't have Keystead's key.",
        _ => $"Windows Hello couldn't {what} ({status}).",
    };
}
