using System.Diagnostics;
using System.IO;
using System.Runtime.InteropServices;
using System.Security.Cryptography;
using Keystead.Core;

namespace Keystead;

/// Checks the Windows app's whole chain with a server that's just been set up: a sign-in key
/// in the TPM, the Rust core through its C# bindings, claiming the server, adding a login,
/// then opening the vault again with the same key, syncing and reading the login back; then
/// joining with an invite as the join page does, read from the line the owner sends, and
/// the owner's app approving the new person on its own; then recovering the owner's account
/// on a new device from its Recovery Kit's 24 words; adding another device to it with a
/// line and the code that device shows, after a wrong code is refused; and recovering the
/// new person's account with the owner's help. The account secrets stay in memory; the
/// keys, the profiles and their folder are deleted at the end. It says what each step did,
/// never a password or a word.
internal static class SignInCheck
{
    /// Runs every step, telling `report` about each; true if all of them worked.
    public static bool Run(string server, string setupCode, string name, Action<string> report)
    {
        report($"Keystead core {KeysteadFfiMethods.CoreVersion()}, .NET {Environment.Version}, "
            + $"{RuntimeInformation.ProcessArchitecture} process");
        if (!TpmSigner.IsAvailable())
        {
            report("FAILED: this PC has no TPM that Windows can keep keys in");
            return false;
        }

        // The account secret wrapped as Windows Hello's signature wraps it, with a stand-in
        // for the signature (Windows Hello would ask): only the same one opens it again.
        var standIn = RandomNumberGenerator.GetBytes(256);
        var helloChallenge = RandomNumberGenerator.GetBytes(32);
        var helloKey = RandomNumberGenerator.GetBytes(270);
        var someSecret = RandomNumberGenerator.GetBytes(32);
        var wrappedSecret = KeysteadFfiMethods.WrapForWindowsHello(someSecret, standIn, helloChallenge, helloKey);
        var reopened = KeysteadFfiMethods.UnwrapForWindowsHello(wrappedSecret, standIn, helloChallenge, helloKey);
        var otherFails = false;
        try
        {
            KeysteadFfiMethods.UnwrapForWindowsHello(
                wrappedSecret, RandomNumberGenerator.GetBytes(256), helloChallenge, helloKey);
        }
        catch (CoreException.Failed)
        {
            otherFails = true;
        }
        if (!reopened.AsSpan().SequenceEqual(someSecret) || !otherFails)
        {
            report($"FAILED wrapping for Windows Hello: reopened {reopened.AsSpan().SequenceEqual(someSecret)}, "
                + $"another signature refused {otherFails}");
            return false;
        }
        CryptographicOperations.ZeroMemory(someSecret);
        CryptographicOperations.ZeroMemory(reopened);
        report("Wrapped an account secret for Windows Hello; it opens with the same signature only");

        var deviceId = KeysteadFfiMethods.NewDeviceId();
        var guestDeviceId = KeysteadFfiMethods.NewDeviceId();
        var kitDeviceId = KeysteadFfiMethods.NewDeviceId();
        var helpDeviceId = KeysteadFfiMethods.NewDeviceId();
        var addedDeviceId = KeysteadFfiMethods.NewDeviceId();
        // Their own names, apart from any device's sign-in key (see AppIdentity).
        var keyName = $"Keystead check key {deviceId}";
        var guestKeyName = $"Keystead check key {guestDeviceId}";
        var kitKeyName = $"Keystead check key {kitDeviceId}";
        var helpKeyName = $"Keystead check key {helpDeviceId}";
        var addedKeyName = $"Keystead check key {addedDeviceId}";
        var folder = Path.Combine(Path.GetTempPath(), "KeysteadCheck-" + Guid.NewGuid().ToString("N"));
        var profile = Path.Combine(folder, "profile.json");
        var guestProfile = Path.Combine(folder, "guest", "profile.json");
        var kitProfile = Path.Combine(folder, "kit", "profile.json");
        var helpProfile = Path.Combine(folder, "help", "profile.json");
        var addedProfile = Path.Combine(folder, "added", "profile.json");
        var secret = RandomNumberGenerator.GetBytes(32);
        var guestSecret = RandomNumberGenerator.GetBytes(32);
        var helpSecret = RandomNumberGenerator.GetBytes(32);
        byte[]? fromWords = null;
        byte[]? received = null;
        var password = Convert.ToBase64String(RandomNumberGenerator.GetBytes(18));
        var step = "making the sign-in key";
        try
        {
            var watch = Stopwatch.StartNew();
            string loginId;
            using (var signer = TpmSigner.Create(keyName))
            {
                report($"Made a P-256 sign-in key in the TPM in {Ms(watch)}; "
                    + (signer.IsNotExportable ? "it can't be exported" : "WARNING: it can be exported"));

                step = "claiming the server";
                watch.Restart();
                using var vault = Vault.Setup(
                    profile, server, setupCode, name, secret, deviceId, Environment.MachineName, signer);
                var me = vault.Identity();
                report($"Claimed {me.Server} as {me.Name}{(me.IsOwner ? ", the owner" : "")}, in {Ms(watch)}");

                step = "adding a login";
                watch.Restart();
                loginId = vault.AddLogin(null, TestLogin(password));
                report($"Added a login in {Ms(watch)}");
            }

            step = "opening the vault again";
            watch.Restart();
            using (var signer = TpmSigner.Open(keyName))
            using (var vault = Vault.Open(profile, secret, signer))
            {
                report($"Opened the vault again with the same TPM key in {Ms(watch)}");

                step = "syncing";
                watch.Restart();
                var synced = vault.Sync();
                report($"Signed in again and synced in {Ms(watch)}: {synced.Received} received, "
                    + $"{synced.Rejected} turned away");

                step = "reading the login back";
                var listed = vault.Items().Any(login => login.Id == loginId);
                var same = vault.Password(loginId) == password;
                if (!listed || !same)
                {
                    report($"FAILED {step}: listed {listed}, same password {same}");
                    return false;
                }
                report("The login is listed, and its password reads back as it was saved");

                step = "inviting someone";
                var made = vault.Invite("Windows guest");
                var invite = KeysteadFfiMethods.ParseInvite(made.Command);
                report($"Made an invite {(invite.Key is null ? "without" : "with")} a key, and read it back from its line");

                step = "joining with the invite";
                watch.Restart();
                using var guestSigner = TpmSigner.Create(guestKeyName);
                using var guest = Vault.Join(
                    guestProfile, invite.Server, invite.Token, invite.OwnerFingerprint, invite.Key,
                    guestSecret, guestDeviceId, Environment.MachineName, guestSigner);
                var joined = guest.Identity();
                report($"Joined {joined.Server} as {joined.Name} in {Ms(watch)}");

                step = "the owner's app approving them";
                var approved = vault.Sync().Approved;
                var listed2 = vault.Users().Any(user => user.Name == joined.Name && user.Approved);
                if (invite.Key is not null && (!approved.Contains(joined.Name) || !listed2))
                {
                    report($"FAILED {step}: approved [{string.Join(", ", approved)}], listed as approved {listed2}");
                    return false;
                }
                report(invite.Key is null
                    ? "The server's invites have no key: the owner approves by fingerprint"
                    : $"The owner's sync approved {joined.Name} on its own");

                step = "recovering with the Recovery Kit";
                watch.Restart();
                var me = vault.Identity();
                fromWords = KeysteadFfiMethods.AccountSecretFromRecoveryWords(KeysteadFfiMethods.RecoveryWords(secret));
                using (var kitSigner = TpmSigner.Create(kitKeyName))
                using (var recovered = Vault.Recover(
                    kitProfile, me.Server, me.OwnerFingerprint, fromWords, kitDeviceId, Environment.MachineName, kitSigner))
                {
                    recovered.Sync();
                    var back = recovered.Identity().UserId == me.UserId
                        && recovered.Items().Any(login => login.Id == loginId)
                        && recovered.Password(loginId) == password;
                    var devices = vault.Devices().Length;
                    if (!back || devices < 2)
                    {
                        report($"FAILED {step}: same account and login {back}, devices {devices}");
                        return false;
                    }
                    report($"Recovered the owner's account from its 24 words on a new device in {Ms(watch)}; "
                        + $"its login came back, and the account lists {devices} devices");
                }

                step = "adding a device";
                watch.Restart();
                var setupLine = vault.StartAddingDevice();
                using (var join = DeviceJoin.Start(setupLine, "Keystead check device"))
                {
                    var newName = vault.NewDevice();
                    var wrongRefused = false;
                    try
                    {
                        vault.SendAccountToNewDevice("0000-0000-0000-0000-0000", secret);
                    }
                    catch (CoreException)
                    {
                        wrongRefused = true;
                    }
                    var sentTo = vault.SendAccountToNewDevice(join.Code(), secret);
                    for (var tries = 0; tries < 20 && (received = join.Poll()) is null; tries++)
                    {
                        Thread.Sleep(250);
                    }
                    if (received is null || !wrongRefused || newName != "Keystead check device")
                    {
                        report($"FAILED {step}: joined as {newName ?? "nothing"}, wrong code refused {wrongRefused}, "
                            + $"account arrived {received is not null}");
                        return false;
                    }
                    using var addedSigner = TpmSigner.Create(addedKeyName);
                    using var added = join.Finish(addedProfile, received, addedDeviceId, Environment.MachineName, addedSigner);
                    added.Sync();
                    var back = added.Identity().UserId == me.UserId
                        && added.Items().Any(login => login.Id == loginId)
                        && added.Password(loginId) == password;
                    var devices = vault.Devices().Length;
                    if (!back || devices < 3)
                    {
                        report($"FAILED {step}: same account and login {back}, devices {devices}");
                        return false;
                    }
                    report($"Added a device with a line and its code in {Ms(watch)}: a wrong code was refused, "
                        + $"the account went to {sentTo}, its login came back, and the account lists {devices} devices");
                }

                step = "recovering with the owner's help";
                watch.Restart();
                var line = vault.StartRecovery(joined.UserId, false);
                using var helpSigner = TpmSigner.Create(helpKeyName);
                var claim = KeysteadFfiMethods.ClaimRecovery(line, helpSecret, helpDeviceId, Environment.MachineName, helpSigner);
                var before = KeysteadFfiMethods.RecoveryProgress(line);
                var request = vault.RecoveryRequest(joined.UserId);
                vault.ApproveRecovery(claim.UserId, claim.Fingerprint);
                var after = KeysteadFfiMethods.RecoveryProgress(line);
                using var helped = Vault.FinishRecovery(
                    helpProfile, line, helpSecret, helpDeviceId, Environment.MachineName, helpSigner);
                var helpedName = helped.Identity().Name;
                if (before != RecoveryProgress.Waiting || request is not { Claimed: true }
                    || after != RecoveryProgress.Approved || helpedName != joined.Name)
                {
                    report($"FAILED {step}: before approval {before}, claimed {request?.Claimed}, "
                        + $"after {after}, signed in as {helpedName}");
                    return false;
                }
                report($"Recovered {helpedName}'s account with the owner's help in {Ms(watch)}: "
                    + "claimed with new keys, approved by fingerprint, signed in");
            }

            report("PASSED");
            return true;
        }
        catch (Exception error)
        {
            report($"FAILED {step}: {Describe(error)}");
            return false;
        }
        finally
        {
            CryptographicOperations.ZeroMemory(secret);
            CryptographicOperations.ZeroMemory(guestSecret);
            CryptographicOperations.ZeroMemory(helpSecret);
            if (fromWords is not null)
            {
                CryptographicOperations.ZeroMemory(fromWords);
            }
            if (received is not null)
            {
                CryptographicOperations.ZeroMemory(received);
            }
            TpmSigner.Delete(keyName);
            TpmSigner.Delete(guestKeyName);
            TpmSigner.Delete(kitKeyName);
            TpmSigner.Delete(helpKeyName);
            TpmSigner.Delete(addedKeyName);
            if (Directory.Exists(folder))
            {
                Directory.Delete(folder, recursive: true);
            }
        }
    }

    private static LoginFields TestLogin(string password) => new(
        Name: "Windows check", Username: "check@example.com", Url: "https://example.com",
        Password: password, Notes: "", OneTimeCode: "", Fields: [], Description: "",
        PasswordLabel: "", TileColor: "", TileIcon: "", TileImage: null, SignIn: "",
        SignInLogin: "", Related: []);

    private static string Describe(Exception error) => error switch
    {
        CoreException.Failed failed => failed.message,
        CoreException.InvalidInput invalid => invalid.message,
        _ => error.Message,
    };

    private static string Ms(Stopwatch watch) => $"{watch.Elapsed.TotalMilliseconds:0} ms";
}
