using System.Diagnostics;
using System.IO;
using System.Runtime.InteropServices;
using System.Security.Cryptography;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using Keystead.Core;

namespace Keystead;

/// Checks the Windows app's whole chain with a server that's just been set up: a sign-in key
/// in the TPM, the Rust core through its C# bindings, claiming the server, adding a login,
/// then opening the vault again with the same key, syncing and reading the login back; then
/// joining with an invite as the join page does, read from the line the owner sends, and
/// the owner's app approving the new person on its own; wrapping the account secret for a
/// Keystead password's TPM key and opening the vault with it, after a wrong password is
/// refused; then recovering the owner's account
/// on a new device from its Recovery Kit's 24 words; adding another device to it with a
/// line and the code that device shows, after a wrong code is refused; and recovering the
/// new person's account with the owner's help; and in between, adding, editing, moving,
/// archiving and deleting logins as the window does, checking their passwords as Password
/// health does, sharing one and listing it on To change once it's taken away, changing
/// several at once, managing folders, exporting to a KeePass file and importing it, and
/// managing invites and groups; and at the end, removing the new person from the team. The account secrets stay in memory; the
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
        var passwordKeyName = $"Keystead check password key {deviceId}";
        var unlockPassword = Convert.ToBase64String(RandomNumberGenerator.GetBytes(12));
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

            // As a PC set up with a Keystead password: the account secret wrapped for a TPM key
            // the TPM uses only with that password; then opened with it, as the lock screen does.
            step = "making the Keystead password's key";
            watch.Restart();
            var passwordChallenge = RandomNumberGenerator.GetBytes(32);
            string wrappedForPassword;
            byte[] passwordPublicKey;
            using (var key = TpmPasswordKey.Create(passwordKeyName, unlockPassword))
            {
                passwordPublicKey = key.PublicKey();
                var signature = key.Sign(passwordChallenge, unlockPassword);
                wrappedForPassword = KeysteadFfiMethods.WrapForWindowsPassword(
                    secret, signature, passwordChallenge, passwordPublicKey);
                CryptographicOperations.ZeroMemory(signature);
            }
            report($"Made a Keystead password's RSA key in the TPM and wrapped the account secret for it, in {Ms(watch)}");
            step = "trying a wrong Keystead password";
            var wrongPasswordRefused = false;
            try
            {
                using var key = TpmPasswordKey.Open(passwordKeyName);
                key.Sign(passwordChallenge, unlockPassword + "x");
            }
            catch (TpmPasswordKey.WrongPassword)
            {
                wrongPasswordRefused = true;
            }
            if (!wrongPasswordRefused)
            {
                report("FAILED: the TPM didn't refuse a wrong Keystead password as one");
                return false;
            }
            step = "unlocking with the Keystead password";
            byte[] passwordSecret;
            using (var key = TpmPasswordKey.Open(passwordKeyName))
            {
                var signature = key.Sign(passwordChallenge, unlockPassword);
                passwordSecret = KeysteadFfiMethods.UnwrapForWindowsPassword(
                    wrappedForPassword, signature, passwordChallenge, passwordPublicKey);
                var asHello = false;
                try
                {
                    KeysteadFfiMethods.UnwrapForWindowsHello(wrappedForPassword, signature, passwordChallenge, passwordPublicKey);
                }
                catch (CoreException)
                {
                    asHello = true;
                }
                CryptographicOperations.ZeroMemory(signature);
                if (!asHello || !passwordSecret.AsSpan().SequenceEqual(secret))
                {
                    report($"FAILED: the password's wrapping opened as Windows Hello's {!asHello}, "
                        + $"gave the account secret {passwordSecret.AsSpan().SequenceEqual(secret)}");
                    return false;
                }
            }
            report("A wrong Keystead password was refused by the TPM; the right one opened the account secret, "
                + "and Windows Hello's unwrapping doesn't take its wrapping");

            step = "opening the vault again";
            watch.Restart();
            using (var signer = TpmSigner.Open(keyName))
            using (var vault = Vault.Open(profile, passwordSecret, signer))
            {
                CryptographicOperations.ZeroMemory(passwordSecret);
                report($"Opened the vault again with the same TPM key and the Keystead password, in {Ms(watch)}");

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

                // The editor's changes, through the same calls the window makes.
                step = "editing a login as the editor does";
                var source = new VaultSource(vault);
                var abilities = source.Abilities();
                var mailbox = source.AddLogin(null, TestLogin(password) with
                {
                    Name = "Windows check mailbox", Username = "mail@example.com", Url = "https://mail.example.com",
                });
                var editedId = source.AddLogin(null, TestLogin(password) with { Name = "Windows check edit" });
                var edited = TestLogin(password + "!") with
                {
                    Name = "Windows check, edited", Username = "edited@example.com", Description = "Edited on Windows",
                    PasswordLabel = "Passcode", TileColor = "teal", TileIcon = "symbol:key", Notes = "A note",
                    Fields = [new LoginField("PIN", "4096", true), new LoginField("Region", "eu-west", false)],
                    Related = [new RelatedLogin(mailbox, "Recovery email")],
                };
                var outcome = source.UpdateLogin(editedId, edited);
                var item = source.Items().First(login => login.Id == editedId);
                var details = source.Details(editedId);
                if (outcome is not SaveOutcome.Saved || item.Name != edited.Name || item.PasswordLabel != "Passcode"
                    || item.TileIcon != "symbol:key" || item.Related.Length != 1 || details.Password != password + "!"
                    || details.Notes != "A note" || details.Fields.Length != 2 || details.Fields[0].Value != "4096"
                    || details.Fields[1] is not { Name: "Region", Value: "eu-west", Hidden: false }
                    || !item.Fields.SequenceEqual(["PIN", "Region"]) || item.ShownFields is not [{ Value: "eu-west" }])
                {
                    report($"FAILED {step}: saved {outcome is SaveOutcome.Saved}, name {item.Name == edited.Name}, "
                        + $"password's name {item.PasswordLabel == "Passcode"}, tile {item.TileIcon == "symbol:key"}, "
                        + $"related {item.Related.Length}, password {details.Password == password + "!"}, "
                        + $"notes {details.Notes == "A note"}, fields {details.Fields.Length}, shown {item.ShownFields.Length}");
                    return false;
                }
                report($"Saved a login's changes: name, password and what it's called, tile, notes, a hidden and a shown "
                    + $"custom field and a related login (the server takes all of them: {abilities == ServerAbilities.All})");

                step = "signing in with an emailed code";
                source.UpdateLogin(editedId, edited with { SignIn = "email", SignInLogin = mailbox });
                item = source.Items().First(login => login.Id == editedId);
                if (item.SignIn != "email" || item.SignInLogin != mailbox)
                {
                    report($"FAILED {step}: signs in with “{item.SignIn}”, linked {item.SignInLogin == mailbox}");
                    return false;
                }
                report($"Made it sign in with a code by email, linked to its mailbox's login ({item.SignInName})");

                step = "moving a login into a folder";
                vault.CreateFolder("Windows check folder");
                source.MoveLogin(editedId, "Windows check folder");
                var moved = source.Items().First(login => login.Id == editedId).Folder;
                var others = source.FolderOthers("Windows check folder").Count;
                source.MoveLogin(editedId, null);
                var movedBack = source.Items().First(login => login.Id == editedId).Folder;
                if (moved != "Windows check folder" || movedBack is not null || others != 0)
                {
                    report($"FAILED {step}: moved to “{moved}”, back to “{movedBack}”, others in the folder {others}");
                    return false;
                }
                report("Moved it into a folder only its owner has, and back out to no folder");

                step = "archiving a login";
                var archived = source.ArchiveLogins([editedId], "Checked");
                var archivedAt = source.Items().First(login => login.Id == editedId).ArchivedAt;
                var unarchived = source.UnarchiveLogins([editedId]);
                var inUse = source.Items().First(login => login.Id == editedId).ArchivedAt is null;
                if (archived != 1 || archivedAt is null || unarchived != 1 || !inUse)
                {
                    report($"FAILED {step}: archived {archived}, then {unarchived} back in use ({inUse})");
                    return false;
                }
                report("Archived it, then brought it back into use");

                step = "restoring a login's first version from its history";
                var history = source.History(editedId);
                var oldest = history.LastOrDefault();
                var first = oldest is null ? null : source.HistoryVersion(editedId, oldest.Version);
                var restored = oldest is null ? null : source.RestoreVersion(editedId, oldest.Version);
                var afterRestore = source.History(editedId);
                var restoredItem = source.Items().First(login => login.Id == editedId);
                var restoredPassword = source.Password(editedId);
                if (history.Length < 3 || !history[0].Current || oldest is not { Version: 1 }
                    || !oldest.Changes.SequenceEqual(["created"]) || first is null || first.Name != "Windows check edit"
                    || first.Password != password || restored is not SaveOutcome.Saved
                    || afterRestore.Length == 0 || afterRestore[0].Version != history[0].Version + 1
                    || restoredItem.Name != "Windows check edit" || restoredPassword != password)
                {
                    report($"FAILED {step}: {history.Length} versions, current first {history.FirstOrDefault()?.Current}, "
                        + $"oldest {oldest?.Version} changed [{string.Join(", ", oldest?.Changes ?? [])}], its name "
                        + $"“{first?.Name}”, password as added {first?.Password == password}, restored "
                        + $"{restored is SaveOutcome.Saved}, now version {afterRestore.FirstOrDefault()?.Version}, "
                        + $"name “{restoredItem.Name}”, password as added {restoredPassword == password}");
                    return false;
                }
                report($"Listed its {history.Length} versions, newest first, opened the first as it was added and "
                    + $"restored it as version {afterRestore[0].Version}: its name and password are back");

                // Three logins have the same password now: the first, the mailbox's and this one.
                step = "checking passwords as Password health does";
                var checkedHealth = source.PasswordHealth();
                var found = checkedHealth.Logins.FirstOrDefault(login => login.ItemId == editedId);
                var sameAs = found?.ReusedIds.ToHashSet() ?? [];
                var ignoredSaved = source.IgnoreHealth(editedId, [HealthProblem.Reused]);
                var ignoredThen = source.PasswordHealth().Logins.FirstOrDefault(login => login.ItemId == editedId)?.Ignored ?? [];
                var stoppedSaved = source.StopIgnoringHealth(editedId);
                var ignoredAfter = source.PasswordHealth().Logins.FirstOrDefault(login => login.ItemId == editedId)?.Ignored;
                if (found is null || found.Weak || found.OldSince is not null || !sameAs.SetEquals([loginId, mailbox])
                    || checkedHealth.Checked != 3 || !checkedHealth.AgesKnown || ignoredSaved != SettingsSaved.Everywhere
                    || !ignoredThen.SequenceEqual([HealthProblem.Reused]) || stoppedSaved != SettingsSaved.Everywhere
                    || ignoredAfter is not { Length: 0 })
                {
                    report($"FAILED {step}: of {checkedHealth.Checked} checked, found {found is not null}, weak {found?.Weak}, "
                        + $"old {found?.OldSince is not null}, same as the other two {sameAs.SetEquals([loginId, mailbox])}, "
                        + $"ages known {checkedHealth.AgesKnown}; ignoring saved {ignoredSaved}, ignored "
                        + $"[{string.Join(", ", ignoredThen)}]; stopping saved {stoppedSaved}, ignored after "
                        + $"[{string.Join(", ", ignoredAfter ?? [])}]");
                    return false;
                }
                report($"Password health checked {checkedHealth.Checked} logins and found the three sharing a password; "
                    + "ignored that for one on each device, then warned about it again");

                step = "deleting a login";
                var deleted = source.DeleteLogin(mailbox);
                var gone = source.Items().All(login => login.Id != mailbox);
                var keeps = source.KeepsDeleted();
                if (deleted is not SaveOutcome.Saved || !gone)
                {
                    report($"FAILED {step}: deleted {deleted is SaveOutcome.Saved}, gone {gone}");
                    return false;
                }
                report($"Deleted the mailbox's login; the server {(keeps ? "keeps it 30 days" : "keeps no deleted logins")}");

                if (keeps)
                {
                    step = "recovering a login as Recently deleted does";
                    var entry = (source.DeletedLogins() ?? []).FirstOrDefault(login => login.ItemId == mailbox);
                    var undeleted = entry is null ? null : source.UndeleteLogin(mailbox);
                    var isBack = source.Items().Any(login => login.Id == mailbox);
                    var stillListed = (source.DeletedLogins() ?? []).Any(login => login.ItemId == mailbox);
                    if (entry is null || entry.DeletedBy != name || entry.KeptUntil - entry.DeletedAt != 30 * 86_400
                        || undeleted is not SaveOutcome.Saved || !isBack || stillListed)
                    {
                        report($"FAILED {step}: listed {entry is not null}, deleted by “{entry?.DeletedBy}”, kept "
                            + $"{(entry is null ? 0 : entry.KeptUntil - entry.DeletedAt)} s, recovered "
                            + $"{undeleted is SaveOutcome.Saved}, back {isBack}, still listed {stillListed}");
                        return false;
                    }
                    report($"Found it in Recently deleted, deleted by {entry.DeletedBy}, kept until "
                        + $"{AppModel.Day(entry.KeptUntil)}; recovered it, and it's back in the list");

                    step = "deleting logins for good";
                    source.DeleteLogin(mailbox);
                    source.DeleteLogin(editedId);
                    source.PurgeLogin(mailbox);
                    var afterOne = (source.DeletedLogins() ?? []).Select(login => login.ItemId).ToList();
                    var heard = 0;
                    var went = source.PurgeLogins([editedId], new JobRelay((_, _) => heard++));
                    var afterAll = (source.DeletedLogins() ?? []).Select(login => login.ItemId).ToList();
                    if (afterOne.Contains(mailbox) || !afterOne.Contains(editedId) || went != 1 || heard == 0
                        || afterAll.Contains(editedId))
                    {
                        report($"FAILED {step}: after one, listed [{string.Join(", ", afterOne)}]; then {went} went "
                            + $"({heard} reports), listed [{string.Join(", ", afterAll)}]");
                        return false;
                    }
                    report("Deleted one for good, then the rest as Delete all… does; Recently deleted lists neither");

                    step = "changing several logins at once as the pane does";
                    string[] pair =
                    [
                        source.AddLogin(null, TestLogin(password) with { Name = "Windows check A", Url = "https://check.example.com" }),
                        source.AddLogin(null, TestLogin(password) with { Name = "Windows check B", Url = "https://check.example.com/b" }),
                    ];
                    var picture = KeysteadFfiMethods.TilePicture(Disc());
                    var pictured = source.SetTileImage(pair[0], picture) is SaveOutcome.Saved
                        && source.Items().First(login => login.Id == pair[0]).TileImageId.Length > 0;
                    var iconJobs = source.WebsiteIconJobs([pair[1]]);
                    var reuses = iconJobs.Length == 1 && iconJobs[0].Saved is { Length: > 0 } && iconJobs[0].ItemIds.SequenceEqual([pair[1]]);
                    source.ResetTile(pair[0]);
                    var reset = source.Items().First(login => login.Id == pair[0]).TileImageId.Length == 0;
                    var deletedHeard = 0;
                    var deletedBoth = source.DeleteLogins(pair, new JobRelay((_, _) => deletedHeard++));
                    var listedBoth = (source.DeletedLogins() ?? []).Count(login => pair.Contains(login.ItemId));
                    var recoveredBoth = source.UndeleteLogins(pair, new JobRelay((_, _) => { }));
                    var backBoth = pair.All(id => source.Items().Any(login => login.Id == id));
                    if (!pictured || !reuses || !reset || deletedBoth.Deleted != 2 || deletedHeard == 0 || listedBoth != 2
                        || recoveredBoth.BroughtBack != 2 || !backBoth)
                    {
                        report($"FAILED {step}: picture saved {pictured}, the other's site reuses it {reuses}, reset {reset}, "
                            + $"deleted {deletedBoth.Deleted} ({deletedHeard} reports), listed {listedBoth}, recovered "
                            + $"{recoveredBoth.BroughtBack}, back {backBoth}");
                        return false;
                    }
                    report("Put a picture on one of two logins, which the other's site then reuses, and reset it; deleted "
                        + "both at once and recovered both at once");
                }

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

                // Sharing, through the same calls the Share dialog makes.
                if (listed2)
                {
                    step = "sharing a login as the Share dialog does";
                    var them = ShareWith.Person(joined.UserId);
                    var offered = source.TeamMembers().People.Any(person => person.UserId == joined.UserId);
                    var sharedWith = source.ShareLogin(loginId, them, Role.View);
                    guest.Sync();
                    var opens = guest.Items().Any(login => login.Id == loginId) && guest.Password(loginId) == password;
                    source.SetLoginRole(loginId, them, Role.Edit);
                    var listedRole = source.LoginSharing(loginId).People.FirstOrDefault(person => person.UserId == joined.UserId)?.Role;
                    guest.Sync();
                    var theirRole = guest.Items().FirstOrDefault(login => login.Id == loginId)?.Role;
                    source.UnshareLogin(loginId, them);
                    guest.Sync();
                    var lost = !guest.Items().Any(login => login.Id == loginId)
                        && !source.LoginSharing(loginId).People.Any(person => person.UserId == joined.UserId);
                    if (!offered || sharedWith != joined.Name || !opens || listedRole != Role.Edit || theirRole != Role.Edit || !lost)
                    {
                        report($"FAILED {step}: offered {offered}, shared with “{sharedWith}”, they open it {opens}, "
                            + $"listed as {listedRole}, their role {theirRole}, taken away {lost}");
                        return false;
                    }
                    report($"Shared a login with {joined.Name}, who opened it; made them an editor, then took it away");

                    step = "sharing a login with a group";
                    const string groupName = "Windows check group";
                    vault.CreateGroup(groupName, [joined.UserId]);
                    var group = ShareWith.GroupNamed(groupName);
                    var groupOffered = source.TeamMembers().Groups.Any(each => each.Name == groupName);
                    source.ShareLogin(loginId, group, Role.View);
                    guest.Sync();
                    var throughGroup = guest.Items().Any(login => login.Id == loginId) && guest.Password(loginId) == password;
                    source.SetLoginRole(loginId, group, Role.Edit);
                    var groupRole = source.LoginSharing(loginId).Groups.FirstOrDefault(each => each.Name == groupName)?.Role;
                    source.UnshareLogin(loginId, group);
                    guest.Sync();
                    var groupLost = !guest.Items().Any(login => login.Id == loginId)
                        && source.LoginSharing(loginId).Groups.Length == 0;
                    if (!groupOffered || !throughGroup || groupRole != Role.Edit || !groupLost)
                    {
                        report($"FAILED {step}: offered {groupOffered}, they open it {throughGroup}, listed as {groupRole}, "
                            + $"taken away {groupLost}");
                        return false;
                    }
                    report($"Shared it with a group {joined.Name} is in, made the group editors, then took it away");

                    step = "listing it on To change";
                    vault.Sync();
                    var exposed = source.ToChange().Where(row => row.ItemId == loginId && row.UserId == joined.UserId).ToList();
                    source.DismissToChange(loginId, joined.UserId);
                    var keptOff = source.ToChange().All(row => row.ItemId != loginId || row.UserId != joined.UserId);
                    vault.Sync();
                    var stillOff = source.ToChange().All(row => row.ItemId != loginId || row.UserId != joined.UserId);
                    if (exposed.Count != 1 || exposed[0].UserName != joined.Name || !keptOff || !stillOff)
                    {
                        report($"FAILED {step}: listed {exposed.Count} time(s) as “{exposed.FirstOrDefault()?.UserName}”, "
                            + $"off after Keep it {keptOff}, and after a sync {stillOff}");
                        return false;
                    }
                    report($"Having lost it, {joined.Name} is on its To change; Keep it takes it off, on the server too");

                    step = "sharing several logins at once";
                    string[] both =
                    [
                        source.AddLogin(null, TestLogin(password) with { Name = "Windows check shared A" }),
                        source.AddLogin(null, TestLogin(password) with { Name = "Windows check shared B" }),
                    ];
                    var sharedHeard = 0;
                    var sharedBoth = source.ShareLogins(both, ShareWith.Person(joined.UserId), Role.View,
                        new JobRelay((_, _) => sharedHeard++));
                    var again = source.ShareLogins(both, ShareWith.Person(joined.UserId), Role.View, new JobRelay((_, _) => { }));
                    guest.Sync();
                    var theyHave = both.All(id => guest.Items().Any(login => login.Id == id));
                    foreach (var id in both)
                    {
                        source.UnshareLogin(id, ShareWith.Person(joined.UserId));
                    }
                    if (sharedBoth.Shared != 2 || sharedHeard == 0 || again.Already != 2 || !theyHave)
                    {
                        report($"FAILED {step}: shared {sharedBoth.Shared} ({sharedHeard} reports), again {again.Already} "
                            + $"already had them, they open both {theyHave}");
                        return false;
                    }
                    report($"Shared two logins with {joined.Name} at once, who opened both; sharing them again left both as they were");

                    step = "managing folders as the window does";
                    const string clients = "Windows check clients";
                    var guestInFolder = ShareWith.Person(joined.UserId);
                    source.CreateFolder(clients);
                    var folderSharedWith = source.ShareFolder(clients, guestInFolder, Role.View);
                    var acme = source.CreateFolderInside(clients, "Acme", shareLikeParent: true);
                    var inAcme = source.AddLogin(acme.Name, TestLogin(password) with { Name = "Windows check in Acme" });
                    var renamedFolder = source.RenameFolder(clients, "Windows check customers");
                    var folderNames = source.FolderSummaries().Select(folder => folder.Name).ToList();
                    // Acme, shared with them, dragged out to the top and back in, as the
                    // navigation pane moves it: asked about first, as they see it move.
                    var acmeIn = $"{renamedFolder.Name} / Acme";
                    var acmePlan = source.FolderMove(acmeIn, null);
                    var acmeOut = source.MoveFolder(acmeIn, null).Name;
                    var acmeBack = source.MoveFolder(acmeOut, renamedFolder.Name).Name;
                    guest.Sync();
                    var theySeeItMoved = guest.Folders().Contains(acmeIn);
                    source.SetFolderRole(renamedFolder.Name, guestInFolder, Role.Edit);
                    var folderRole = source.FolderSharing(renamedFolder.Name).People.FirstOrDefault(person => person.UserId == joined.UserId)?.Role;
                    guest.Sync();
                    var theySee = guest.Folders().Contains(renamedFolder.Name) && guest.Items().Any(login => login.Id == inAcme);
                    guest.RemoveFromFolder(renamedFolder.Name, joined.UserId);
                    var theyLeft = !source.FolderSharing(renamedFolder.Name).People.Any(person => person.UserId == joined.UserId);
                    var plan = source.FolderDeletion([renamedFolder.Name]);
                    var folderHeard = 0;
                    source.DeleteFolders([.. plan.Folders.Concat(plan.Inside).Select(folder => new FolderToDelete(folder.Name, folder.Logins))],
                        new JobRelay((_, _) => folderHeard++));
                    var foldersGone = source.FolderSummaries().All(folder => !folder.Name.StartsWith("Windows check customers", StringComparison.Ordinal));
                    var loginDeleted = (source.DeletedLogins() ?? []).Any(login => login.ItemId == inAcme);
                    if (folderSharedWith != joined.Name || !acme.SharedWith.Contains(joined.Name) || renamedFolder.Name != "Windows check customers"
                        || !folderNames.Contains("Windows check customers / Acme") || folderRole != Role.Edit || !theySee || !theyLeft
                        || acmePlan is not { Name: "Acme", SeenByOthers: true, Inside: 0 } || acmeOut != "Acme" || acmeBack != acmeIn
                        || !theySeeItMoved
                        || plan.Inside.Length != 1 || plan.Inside[0].Logins != 1 || folderHeard == 0 || !foldersGone || !loginDeleted)
                    {
                        report($"FAILED {step}: shared with “{folderSharedWith}”, inside shared alike [{string.Join(", ", acme.SharedWith)}], "
                            + $"renamed “{renamedFolder.Name}”, folders [{string.Join(", ", folderNames)}], moved out to “{acmeOut}” "
                            + $"(asked {acmePlan.SeenByOthers}) and back to “{acmeBack}”, they see it there {theySeeItMoved}, their role {folderRole}, they see it "
                            + $"{theySee}, left {theyLeft}, {plan.Inside.Length} inside with {plan.Inside.FirstOrDefault()?.Logins} logins, "
                            + $"{folderHeard} reports, gone {foldersGone}, its login in Recently deleted {loginDeleted}");
                        return false;
                    }
                    report($"Made a folder and shared it with {joined.Name}, made one inside it shared alike, renamed both at once, "
                        + "moved the one inside out to the top and back, asked first as they see it, and made them an editor; they left "
                        + "it, then both were deleted and the login inside went to Recently deleted");

                    step = "archiving a folder as a whole as its menu does";
                    const string shelf = "Windows check shelf";
                    source.CreateFolder(shelf);
                    source.CreateFolderInside(shelf, "Old", shareLikeParent: false);
                    var onShelf = source.AddLogin($"{shelf} / Old", TestLogin(password) with { Name = "Windows check on the shelf" });
                    FolderLogin[] Places() => [.. source.Items().Select(item => new FolderLogin(item.Folder, item.ArchivedAt is not null, item.ArchivedWith))];
                    var archivedCount = source.ArchiveFolder(shelf, "Windows check");
                    var archivedNow = KeysteadFfiMethods.ArchivedFolders(Places());
                    var withIt = source.Items().FirstOrDefault(item => item.Id == onShelf)?.ArchivedWith;
                    var backCount = source.UnarchiveFolder(shelf);
                    var archivedAfter = KeysteadFfiMethods.ArchivedFolders(Places());
                    var shelfInUse = source.Items().FirstOrDefault(item => item.Id == onShelf)?.ArchivedAt is null;
                    var shelfPlan = source.FolderDeletion([shelf]);
                    source.DeleteFolders([.. shelfPlan.Folders.Concat(shelfPlan.Inside).Select(folder => new FolderToDelete(folder.Name, folder.Logins))],
                        new JobRelay((_, _) => { }));
                    if (archivedCount != 1 || !archivedNow.Contains(shelf) || withIt != shelf || backCount != 1
                        || archivedAfter.Contains(shelf) || !shelfInUse)
                    {
                        report($"FAILED {step}: archived {archivedCount} (folders archived [{string.Join(", ", archivedNow)}], the login with "
                            + $"“{withIt}”), unarchived {backCount} (still archived [{string.Join(", ", archivedAfter)}], in use {shelfInUse})");
                        return false;
                    }
                    report("Archived a folder with the one inside it and its login, which then counted as archived with it, and "
                        + "brought it back; then deleted it");

                    step = "exporting and importing as the account page does";
                    const string exportPassphrase = "a long passphrase for the Windows check";
                    var exportedFile = source.ExportLogins(exportPassphrase);
                    var exportPath = Path.Combine(folder, "check-export.kdbx");
                    File.WriteAllBytes(exportPath, exportedFile.Data);
                    var importRefused = false;
                    try
                    {
                        source.ReadImport(exportPath, "not the passphrase").Dispose();
                    }
                    catch (CoreException.WrongPassphrase)
                    {
                        importRefused = true;
                    }
                    using var exportRead = source.ReadImport(exportPath, exportPassphrase);
                    var ownPlan = source.PlanImport(exportRead, null);
                    var guestSource = new VaultSource(guest);
                    // Up to date first, as importing is: the folder deleted above leaves their list then.
                    guest.Sync();
                    var guestBefore = guest.Items().Length;
                    var guestPlan = guestSource.PlanImport(exportRead, "Windows check import");
                    var importHeard = 0;
                    var guestImport = guestSource.Import(exportRead, "Windows check import", new JobRelay((_, _) => importHeard++));
                    var guestAfter = guest.Items().Length;
                    File.Delete(exportPath);
                    if (exportedFile.Logins == 0 || exportRead.Count != exportedFile.Logins || !importRefused
                        || AppModel.ImportTotal(ownPlan) != 0 || ownPlan.Duplicates != exportedFile.Logins
                        || guestImport.Added == 0 || guestImport.Added != AppModel.ImportTotal(guestPlan) || importHeard == 0
                        || guestAfter - guestBefore != guestImport.Added)
                    {
                        report($"FAILED {step}: exported {exportedFile.Logins}, read {exportRead.Count}, wrong passphrase refused "
                            + $"{importRefused}, the owner's import would add {AppModel.ImportTotal(ownPlan)} with {ownPlan.Duplicates} "
                            + $"already here, {joined.Name} imported {guestImport.Added} of {AppModel.ImportTotal(guestPlan)} "
                            + $"({importHeard} reports) and has {guestAfter - guestBefore} more");
                        return false;
                    }
                    report($"Exported {exportedFile.Logins} logins to a KeePass file and read it back after a wrong passphrase was "
                        + $"refused: the owner's import would add none, as all are here, and {joined.Name} imported all {guestImport.Added}");

                    step = "setting a picture as the account page does";
                    var ownerId = vault.Identity().UserId;
                    var drawn = KeysteadFfiMethods.AvatarPicture(CheckPicture());
                    source.SetAvatar(drawn);
                    guest.Sync();
                    var guestSees = guest.Avatar(ownerId) is { Length: > 0 } seen && seen.AsSpan().SequenceEqual(drawn);
                    var lockedShows = KeysteadFfiMethods.LockedAccount(profile)?.Avatar is { Length: > 0 };
                    source.RemoveAvatar();
                    guest.Sync();
                    var pictureGone = guest.Avatar(ownerId) is null;
                    if (!guestSees || !lockedShows || !pictureGone)
                    {
                        report($"FAILED {step}: {joined.Name} sees it {guestSees}, the lock screen has it {lockedShows}, "
                            + $"gone after removing {pictureGone}");
                        return false;
                    }
                    report($"Set the owner's picture, drawn 128 pixels square by the core: {joined.Name} saw it after a sync, as "
                        + "did the lock screen, and it went when removed");

                    step = "managing invites and groups as People and Groups do";
                    var approvedListed = source.Users().Any(user => user.UserId == joined.UserId && user.Approved && !user.Removed);
                    var newInvite = source.Invite("Windows check invitee");
                    var inviteListed = (source.PendingInvites() ?? []).FirstOrDefault(invite => invite.Name == "Windows check invitee");
                    if (inviteListed is not null)
                    {
                        source.RevokeInvite(inviteListed.Id);
                    }
                    var inviteGone = !(source.PendingInvites() ?? []).Any(invite => invite.Name == "Windows check invitee");
                    source.CreateGroup("Windows check people", [joined.UserId]);
                    var madeGroup = source.Groups().FirstOrDefault(group => group.Name == "Windows check people");
                    source.SetGroupManager("Windows check people", joined.UserId, true);
                    var theyManage = source.Groups().First(group => group.Name == "Windows check people").Members
                        .First(member => member.UserId == joined.UserId).IsManager;
                    source.RenameGroup("Windows check people", "Windows check team");
                    source.RemoveFromGroup("Windows check team", joined.UserId);
                    var takenOut = !source.Groups().First(group => group.Name == "Windows check team").Members
                        .Any(member => member.UserId == joined.UserId);
                    source.DeleteGroup("Windows check team");
                    var groupGone = !source.Groups().Any(group => group.Name == "Windows check team");
                    if (!approvedListed || newInvite.Command.Length == 0 || inviteListed is null || !inviteGone
                        || madeGroup is not { CanManage: true, CanAdd: true } || madeGroup.Members.Length != 2 || !theyManage || !takenOut || !groupGone)
                    {
                        report($"FAILED {step}: {joined.Name} listed {approvedListed}, invite listed {inviteListed is not null} and "
                            + $"revoked {inviteGone}, group made with {madeGroup?.Members.Length} people (manage {madeGroup?.CanManage}, add "
                            + $"{madeGroup?.CanAdd}), they manage it {theyManage}, taken out {takenOut}, deleted {groupGone}");
                        return false;
                    }
                    report($"Listed {joined.Name}, made and revoked an invite, made a group with them, made them its manager, "
                        + "renamed it, took them out and deleted it");
                }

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

                    // The kit's words alone added it: the owner's first device is told.
                    step = "hearing that the kit was used";
                    vault.Sync();
                    var told = vault.KitDevices();
                    var kitListed = vault.Devices().FirstOrDefault(device => device.DeviceId == kitDeviceId)?.AddedWith;
                    if (told.Length != 1 || told[0].DeviceId != kitDeviceId || kitListed != "kit")
                    {
                        report($"FAILED {step}: told of {told.Length} device(s), listed as added with “{kitListed}”");
                        return false;
                    }
                    // Locked, with only its check token, it asks the same.
                    var locked = KeysteadFfiMethods.LockedKitDevices(profile);
                    if (locked is null || locked.Length != 1 || locked[0].DeviceId != kitDeviceId)
                    {
                        report($"FAILED {step}: while locked, told of {locked?.Length.ToString() ?? "nothing"}");
                        return false;
                    }
                    vault.DismissKitDevice(kitDeviceId);
                    var lockedAfter = KeysteadFfiMethods.LockedKitDevices(profile)?.Length;
                    report($"The first device heard that the kit added one, unlocked and while locked with its check token, "
                        + $"and stops saying so once told it was the owner ({vault.KitDevices().Length} and {lockedAfter} left)");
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
                    var addedWith = vault.Devices().FirstOrDefault(device => device.DeviceId == addedDeviceId)?.AddedWith;
                    vault.Sync();
                    if (addedWith != "device" || vault.KitDevices().Length != 0)
                    {
                        report($"FAILED {step}: listed as added with “{addedWith}”, kit devices told {vault.KitDevices().Length}");
                        return false;
                    }
                    report($"Added a device with a line and its code in {Ms(watch)}: a wrong code was refused, "
                        + $"the account went to {sentTo}, its login came back, the account lists {devices} devices, "
                        + "and the new one counts as added from another device, not the kit");
                }

                step = "renaming devices";
                watch.Restart();
                var renamedTo = vault.RenameDevice(addedDeviceId, " Check \u202Elaptop\u202C ");
                var thisDevice = vault.Devices().First(device => device.Current).DeviceId;
                vault.RenameDevice(thisDevice, "Keystead check PC");
                var deviceNames = vault.Devices().ToDictionary(device => device.DeviceId, device => device.Name);
                var blankRefused = false;
                try
                {
                    vault.RenameDevice(addedDeviceId, "\u200B ");
                }
                catch (CoreException)
                {
                    blankRefused = true;
                }
                if (renamedTo != "Check laptop" || deviceNames[addedDeviceId] != "Check laptop"
                    || deviceNames[thisDevice] != "Keystead check PC" || !blankRefused)
                {
                    report($"FAILED {step}: renamed to “{renamedTo}”, listed as “{deviceNames[addedDeviceId]}” and "
                        + $"“{deviceNames[thisDevice]}”, a name of invisible characters refused {blankRefused}");
                    return false;
                }
                report($"Renamed the new device and this one in {Ms(watch)}, the new one without the override that "
                    + "could disguise it, and a name of invisible characters was refused");

                step = "recovering with the owner's help";
                watch.Restart();
                var line = source.StartRecovery(joined.UserId, false);
                using var helpSigner = TpmSigner.Create(helpKeyName);
                var claim = KeysteadFfiMethods.ClaimRecovery(line, helpSecret, helpDeviceId, Environment.MachineName, helpSigner);
                var before = KeysteadFfiMethods.RecoveryProgress(line);
                var request = source.RecoveryRequest(joined.UserId);
                source.ApproveRecovery(claim.UserId, claim.Fingerprint);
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

                step = "changing a Recovery Kit";
                watch.Restart();
                helped.Sync();
                var changeSecret = RandomNumberGenerator.GetBytes(32);
                var changeFingerprint = helped.StartKitChange(changeSecret).Fingerprint;
                CryptographicOperations.ZeroMemory(changeSecret);
                // As the app does: a sync after starting shows it waiting.
                helped.Sync();
                var changing = helped.KitChange();
                var asked = source.Users().Any(user => user.UserId == joined.UserId && user.KitChange);
                source.ApproveRecovery(joined.UserId, changeFingerprint);
                var changed = helped.Sync().KitChanged;
                var changedTo = helped.Identity().Fingerprint;
                if (changing is not { Here: true } || !asked || !changed || changedTo != changeFingerprint)
                {
                    report($"FAILED {step}: waiting here {changing?.Here}, the owner saw it {asked}, "
                        + $"done {changed}, keys now {(changedTo == changeFingerprint ? "new" : "old")}");
                    return false;
                }
                report($"Changed {helpedName}'s Recovery Kit in {Ms(watch)}: asked from their device, approved after "
                    + "the owner checked its fingerprint, and that device moved to the new keys");

                step = "removing someone from the team as People does";
                var removedName = source.RemoveUser(joined.UserId);
                var shownRemoved = source.Users().Any(user => user.UserId == joined.UserId && user.Removed);
                if (removedName != joined.Name || !shownRemoved)
                {
                    report($"FAILED {step}: removed “{removedName}”, listed as removed {shownRemoved}");
                    return false;
                }
                report($"Removed {removedName} from the team: People lists them as removed");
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
            TpmPasswordKey.Delete(passwordKeyName);
            if (Directory.Exists(folder))
            {
                Directory.Delete(folder, recursive: true);
            }
        }
    }

    /// A 64-pixel PNG of a disc, as a picture someone might put on a tile.
    private static byte[] Disc()
    {
        const int side = 64;
        var pixels = new byte[side * side * 4];
        for (var at = 0; at < pixels.Length; at += 4)
        {
            var (x, y) = (at / 4 % side, at / 4 / side);
            var inside = Math.Pow(x - 31.5, 2) + Math.Pow(y - 31.5, 2) <= 900;
            (pixels[at], pixels[at + 1], pixels[at + 2], pixels[at + 3]) = inside ? ((byte)212, (byte)120, (byte)0, (byte)255) : ((byte)0, (byte)0, (byte)0, (byte)0);
        }
        var png = new PngBitmapEncoder();
        png.Frames.Add(BitmapFrame.Create(BitmapSource.Create(side, side, 96, 96, PixelFormats.Bgra32, null, pixels, side * 4)));
        using var stream = new MemoryStream();
        png.Save(stream);
        return stream.ToArray();
    }

    private static LoginFields TestLogin(string password) => new(
        Name: "Windows check", Username: "check@example.com", Url: "https://example.com",
        Password: password, Notes: "", OneTimeCode: "", Fields: [], Description: "",
        PasswordLabel: "", TileColor: "", TileIcon: "", TileImage: null, SignIn: "",
        SignInLogin: "", Related: []);

    private static string Describe(Exception error) => error switch
    {
        CoreException.Failed failed => failed.message,
        CoreException.NoAnswer none => none.message,
        CoreException.InvalidInput invalid => invalid.message,
        _ => error.Message,
    };

    private static string Ms(Stopwatch watch) => $"{watch.Elapsed.TotalMilliseconds:0} ms";

    /// A picture someone might choose, wider than tall, for the core to crop square.
    private static byte[] CheckPicture()
    {
        var visual = new DrawingVisual();
        using (var context = visual.RenderOpen())
        {
            context.DrawRectangle(Brushes.SteelBlue, null, new System.Windows.Rect(0, 0, 300, 200));
            context.DrawEllipse(Brushes.White, null, new System.Windows.Point(150, 100), 50, 50);
        }
        var bitmap = new RenderTargetBitmap(300, 200, 96, 96, PixelFormats.Pbgra32);
        bitmap.Render(visual);
        var encoder = new PngBitmapEncoder();
        encoder.Frames.Add(BitmapFrame.Create(bitmap));
        using var stream = new MemoryStream();
        encoder.Save(stream);
        return stream.ToArray();
    }
}
