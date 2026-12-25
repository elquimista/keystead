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

    /// Its setup's AppId (installer\Keystead.iss), by which Settings › Apps knows it: the same
    /// for every version.
#if DEBUG
    public const string SetupId = "{136249A3-EED5-4C4E-ABDF-A5505166FCA1}";
#else
    public const string SetupId = "{ADD82E83-5C41-419E-AD0E-668AE4B6416C}";
#endif

    /// Where this build keeps its files: `%LOCALAPPDATA%\Keystead`, or `Keystead Dev`.
    /// Only the Windows user can read their local app data folder.
#if DEBUG
    /// `--notpmcheck` uses one of its own.
    public static string Folder { get; internal set; } = Path.Combine(
#else
    public static string Folder { get; } = Path.Combine(
#endif
        Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), Name);

    /// This build's key in Windows Hello, one per Windows user.
    public const string HelloKeyName = Name;

    /// The name of a device's sign-in key in the TPM.
    public static string SignInKeyName(string deviceId) => $"{Name} sign-in key {deviceId}";

    /// A new name for the TPM key a Keystead password opens: each password has its own key, so
    /// changing it keeps the old one until the new one is saved.
    public static string PasswordKeyName() => $"{Name} password key {Guid.NewGuid():N}";
}
