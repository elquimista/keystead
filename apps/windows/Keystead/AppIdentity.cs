using System.IO;

namespace Keystead;

/// Who this build is. Debug builds are "Keystead Dev", with a folder, a TPM key and a
/// Windows Hello key of their own, as the Mac's Debug app has its own app id: a Debug build
/// never opens or changes the account a Release build keeps on the same PC.
internal static class AppIdentity
{
#if DEBUG
    public const string Name = "Keystead Dev";
#else
    public const string Name = "Keystead";
#endif

    /// Where this build keeps its files: `%LOCALAPPDATA%\Keystead`, or `Keystead Dev`.
    /// Only the Windows user can read their local app data folder.
    public static string Folder { get; } = Path.Combine(
        Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), Name);

    /// This build's key in Windows Hello, one per Windows user.
    public const string HelloKeyName = Name;

    /// The name of a device's sign-in key in the TPM.
    public static string SignInKeyName(string deviceId) => $"{Name} sign-in key {deviceId}";
}
