using System.IO;
using System.Text.Json;
using System.Text.Json.Nodes;

namespace Keystead;

/// What this PC keeps, in `AppIdentity.Folder`, as the Mac app keeps it in its container:
///
/// - `profile.json`: the shared profile format, written by the Rust client (server, pinned
///   owner keys, and the encrypted copy of folders and logins).
/// - `device.json`: this PC's device id, the names of its TPM and Windows Hello keys, the
///   challenge they sign, their public keys, and the account secret wrapped for Windows
///   Hello, for a Keystead password, or both (docs/format.md, "The account secret on
///   Windows").
///
/// None of it opens on its own: the secret opens only with Windows Hello's signature,
/// which it gives after the person's PIN, face or fingerprint, or with the signature of a
/// TPM key the TPM uses only with the Keystead password; and the sign-in key never leaves
/// the TPM. On a PC without a TPM, both open with the Keystead password alone, a longer one,
/// which someone with a copy of these files could guess at: `software_keys`.
internal sealed class DeviceStore
{
    /// What `device.json` holds. A PC set up without Windows Hello (0.44.0 and later) has
    /// none of its fields, only the Keystead password's.
    public sealed record Device(
        string DeviceId,
        string SignInKey,
        string? HelloKey,
        byte[] Challenge,
        byte[]? HelloPublicKey,
        JsonObject? AccountSecret,
        // While a change of the Recovery Kit started on this PC waits (0.40.0 and later): the
        // account's new secret, wrapped for Windows Hello as `AccountSecret` is. It takes the
        // old one's place once the change is done.
        JsonObject? NewAccountSecret = null,
        // Unlocking with a Keystead password (0.44.0 and later): the TPM key's name, its
        // public key, and the account secret wrapped for it, with the new one beside it
        // while a change of the Recovery Kit waits, as for Windows Hello.
        string? PasswordKey = null,
        byte[]? PasswordPublicKey = null,
        JsonObject? PasswordSecret = null,
        JsonObject? NewPasswordSecret = null,
        // On a PC without a TPM (0.55.0 and later), in place of all of the above but the
        // device's id: the sign-in key and the account secret, with the new one while a
        // change of the Recovery Kit waits, sealed for the Keystead password alone.
        JsonObject? SoftwareKeys = null)
    {
        /// Windows Hello unlocks.
        public bool HasHello => HelloKey is not null && HelloPublicKey is not null && AccountSecret is not null;

        /// A Keystead password unlocks.
        public bool HasPassword => PasswordKey is not null && PasswordPublicKey is not null && PasswordSecret is not null;

        /// No TPM: the Keystead password alone protects this PC's keys, the sign-in key too.
        public bool WithoutTpm => SoftwareKeys is not null;

        /// Without the Keystead password's fields.
        public Device WithoutPassword() => this with
        {
            PasswordKey = null,
            PasswordPublicKey = null,
            PasswordSecret = null,
            NewPasswordSecret = null,
        };
    }

    private static readonly JsonSerializerOptions Json = new()
    {
        PropertyNamingPolicy = JsonNamingPolicy.SnakeCaseLower,
        WriteIndented = true,
    };

    private readonly string folder = AppIdentity.Folder;
    public string ProfilePath => Path.Combine(folder, "profile.json");
    private string DevicePath => Path.Combine(folder, "device.json");

    public bool IsEnrolled => File.Exists(ProfilePath) && File.Exists(DevicePath);

    public void Save(Device device)
    {
        Directory.CreateDirectory(folder);
        var temporary = DevicePath + ".tmp";
        File.WriteAllText(temporary, JsonSerializer.Serialize(device, Json));
        File.Move(temporary, DevicePath, overwrite: true);
    }

    public Device Load() =>
        JsonSerializer.Deserialize<Device>(File.ReadAllText(DevicePath), Json)
        ?? throw new InvalidDataException("device.json is empty");

    /// Forgets the account on this PC: the profile and the device file. The keys go
    /// separately (see `AppModel.SignOutAsync`).
    public void ForgetAccount()
    {
        if (Directory.Exists(folder))
        {
            File.Delete(ProfilePath);
            File.Delete(DevicePath);
        }
    }
}
