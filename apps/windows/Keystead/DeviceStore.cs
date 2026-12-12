using System.IO;
using System.Text.Json;
using System.Text.Json.Nodes;

namespace Keystead;

/// What this PC keeps, in `AppIdentity.Folder`, as the Mac app keeps it in its container:
///
/// - `profile.json`: the shared profile format, written by the Rust client (server, pinned
///   owner keys, and the encrypted copy of folders and logins).
/// - `device.json`: this PC's device id, the names of its TPM and Windows Hello keys, the
///   challenge Windows Hello signs, its key's public key, and the account secret wrapped
///   for Windows Hello (docs/format.md, "The account secret on Windows").
///
/// None of it opens on its own: the secret opens only with Windows Hello's signature,
/// which it gives after the person's PIN, face or fingerprint, and the sign-in key never
/// leaves the TPM.
internal sealed class DeviceStore
{
    /// What `device.json` holds.
    public sealed record Device(
        string DeviceId,
        string SignInKey,
        string HelloKey,
        byte[] Challenge,
        byte[] HelloPublicKey,
        JsonObject AccountSecret,
        // While a change of the Recovery Kit started on this PC waits (0.40.0 and later): the
        // account's new secret, wrapped for Windows Hello as `AccountSecret` is. It takes the
        // old one's place once the change is done.
        JsonObject? NewAccountSecret = null);

    private static readonly JsonSerializerOptions Json = new()
    {
        PropertyNamingPolicy = JsonNamingPolicy.SnakeCaseLower,
        WriteIndented = true,
    };

    public string ProfilePath { get; } = Path.Combine(AppIdentity.Folder, "profile.json");
    private string DevicePath { get; } = Path.Combine(AppIdentity.Folder, "device.json");

    public bool IsEnrolled => File.Exists(ProfilePath) && File.Exists(DevicePath);

    public void Save(Device device)
    {
        Directory.CreateDirectory(AppIdentity.Folder);
        var temporary = DevicePath + ".tmp";
        File.WriteAllText(temporary, JsonSerializer.Serialize(device, Json));
        File.Move(temporary, DevicePath, overwrite: true);
    }

    public Device Load() =>
        JsonSerializer.Deserialize<Device>(File.ReadAllText(DevicePath), Json)
        ?? throw new InvalidDataException("device.json is empty");

    /// Forgets the account on this PC: the profile and the device file. The keys go
    /// separately (see `AppModel.RemoveFromThisPCAsync`).
    public void ForgetAccount()
    {
        if (Directory.Exists(AppIdentity.Folder))
        {
            File.Delete(ProfilePath);
            File.Delete(DevicePath);
        }
    }
}
