using System.Security.Cryptography;
using System.Text.Json.Nodes;
using Keystead.Core;

namespace Keystead;

/// Changing this account's Recovery Kit (0.40.0 and later), as on the Mac: a new secret,
/// wrapped for Windows Hello and the Keystead password, as the account's is, beside it
/// before the server hears of it, until a
/// sync says the change is done (it takes the old one's place) or ended (it's dropped). A
/// member's change waits for the owner to approve its fingerprint, the owner's for 72 hours.
/// The owner approves members' changes on the Mac or with the CLI.
internal sealed partial class AppModel
{
    private KitChange? kitChange;
    /// A change of this account's kit while it waits, from the last sync.
    public KitChange? KitChange
    {
        get => kitChange;
        private set => Set(ref kitChange, value);
    }

    private bool kitChanged;
    /// The change of the kit started on this PC is done, until dismissed.
    public bool KitChanged
    {
        get => kitChanged;
        private set => Set(ref kitChanged, value);
    }

    private KitChangeEnded? kitChangeEnded;
    /// A change of this account's kit, started on this PC or another device, ended without
    /// being done, until dismissed: the new kit from it opens nothing.
    public KitChangeEnded? KitChangeEnded
    {
        get => kitChangeEnded;
        private set => Set(ref kitChangeEnded, value);
    }

    private OwnerChangeNotice? ownerChange;
    /// The team's owner changed their Recovery Kit, until dismissed.
    public OwnerChangeNotice? OwnerChange
    {
        get => ownerChange;
        private set => Set(ref ownerChange, value);
    }

    private IReadOnlyList<string> revokedInvites = [];
    /// After the owner's change of their kit: invites nobody had used, which stopped working.
    public IReadOnlyList<string> RevokedInvites
    {
        get => revokedInvites;
        private set => Set(ref revokedInvites, value);
    }

    private bool kitIsNew;
    /// The kit that shows is the new one of a change started on this PC.
    public bool KitIsNew
    {
        get => kitIsNew;
        private set => Set(ref kitIsNew, value);
    }

    /// The team owner's name, from the last sync, for saying who approves a change.
    private string? ownerName;
    private string OwnerName => ownerName ?? "your team's owner";
    /// The same, starting a sentence.
    private string OwnerNameFirst => ownerName ?? "Your team's owner";

    /// What the change waiting means here.
    public string KitChangeText
    {
        get
        {
            if (KitChange is not { } change)
            {
                return "";
            }
            if (change.Here)
            {
                return change.Owner
                    ? $"Your new Recovery Kit takes effect {When(change.Until)}. Until then, only this PC makes changes as the owner."
                        + Lapse(change)
                    : $"Your new Recovery Kit waits for {OwnerName} to approve it. Read them its fingerprint: {change.Fingerprint}.";
            }
            var device = change.DeviceName.Length > 0 ? $"“{change.DeviceName}”" : "another device";
            return $"A change of your Recovery Kit was started on {device} {When(change.StartedAt)}. If it wasn't you, "
                + "cancel it: whoever started it has your kit's words. Until it's done, only that device makes changes "
                + "for your account.";
        }
    }

    /// By when the owner's own is to be finished here (a server before 0.56.0 sets no end).
    private static string Lapse(KitChange change) => change.LapsesAt is { } at
        ? $" Unlock {AppIdentity.Name} here after that, before {DateTimeOffset.FromUnixTimeSeconds(at).LocalDateTime:d MMM}, or it lapses."
        : "";

    /// What ended a change without it being done, and what that means for the kits.
    public string KitChangeEndedText
    {
        get
        {
            if (KitChangeEnded is not { } ended)
            {
                return "";
            }
            if (ended.Why == KitChangeEnd.NotStarted)
            {
                return "The change of your Recovery Kit you asked for on this PC didn't start: the server didn't get "
                    + "it. Your kit works as it did.";
            }
            var device = ended.Here ? "this PC" : ended.DeviceName.Length > 0 ? $"“{ended.DeviceName}”" : "another device";
            var how = ended.Why switch
            {
                KitChangeEnd.DeviceGone =>
                    $"ended without being done: {device}, where it was started, was signed out or removed",
                KitChangeEnd.Lapsed when ended.Owner =>
                    $"started on {device} lapsed: it wasn't finished {(ended.Here ? "here" : "there")} in the week after it was due",
                KitChangeEnd.Lapsed => $"started on {device} ended: {OwnerName} didn't approve it in time",
                _ => $"started on {device} was cancelled",
            };
            return $"The change of your Recovery Kit {how}. The new kit from it opens nothing; your kit from before "
                + "works as it did.";
        }
    }

    /// Said before signing out of this PC while a change started on it waits; null otherwise.
    public string? SignOutEndsKitChange => KitChange is { Here: true }
        ? "Your new Recovery Kit hasn't taken effect yet, and only this PC can finish the change. Signing out cancels "
            + "it: the new kit won't work, and your current one keeps working."
        : null;

    /// Said before removing `deviceId` while a change started on it waits; null otherwise.
    public string? RemovingEndsKitChange(string deviceId) => KitChange is { } change && change.DeviceId == deviceId
        ? "A change of your Recovery Kit was started on it and isn't done. Removing it cancels the change: the new kit "
            + "from it won't work, and your current one keeps working. If it wasn't you who started it, remove the "
            + "device, then change your kit yourself."
        : null;

    /// What starting a change means, for the question before it.
    public string ChangeKitText => Me?.IsOwner == true
        ? "Your account gets new keys and a new kit of 24 words. From now on your current kit adds no device; once "
            + "the change is done it opens nothing.\n\nIt takes effect after 72 hours, so a change you didn't start can "
            + "be cancelled from any of your devices. Until then only this PC makes changes as the owner. Then your other "
            + "devices are signed out, invites nobody has used stop working, and your team's apps follow your new keys. "
            + "Every device on the team must have Keystead 0.40.0 or later."
        : "Your account gets new keys and a new kit of 24 words. From now on your current kit adds no device; once "
            + $"the change is done it opens nothing.\n\n{OwnerNameFirst} approves the change after you read them its "
            + "fingerprint. Until then only this PC makes changes for your account. Then your other devices are signed "
            + "out: add them again from this PC.";

    public string OwnerChangeText => OwnerChange is { } notice
        ? $"{OwnerNameFirst} changed their Recovery Kit. Their fingerprint is now {notice.Fingerprint}. Your Recovery Kit "
            + "still works; print it again to have the new fingerprint on it."
        : "";

    public string RevokedInvitesText =>
        $"These invites stopped working with your old kit: {string.Join(", ", RevokedInvites)}. Invite "
        + (RevokedInvites.Count == 1 ? "them" : "each of them") + " again.";

    /// Starts changing this account's Recovery Kit, after Windows Hello or the Keystead
    /// password; with both, after each, as the new secret is wrapped for each: it's kept
    /// so before the server hears of it. Then shows the new kit to save.
    public async Task StartKitChangeAsync()
    {
        if (vault is not { } open || Me is null)
        {
            return;
        }
        Message = null;
#if DEBUG
        if (isDemo)
        {
            Message = "The demo can't change its Recovery Kit.";
            return;
        }
#endif
        byte[]? secret = null;
        var kept = false;
        try
        {
            if (KeepsNewSecret(store.Load()))
            {
                // From a start that went unanswered. Never replaced until it's known not to count.
                await SyncAsync();
                if (KitChange is { Here: true })
                {
                    // It did start: its kit is the one to save.
                    await ShowNewKitAsync();
                    return;
                }
                if (KeepsNewSecret(store.Load()))
                {
                    Message = "It isn't known yet whether the change you started before went through, as the server "
                        + "can't be reached. Try again once it can.";
                    return;
                }
            }
            var device = store.Load();
            secret = RandomNumberGenerator.GetBytes(32);
            var next = secret;
            var updated = device;
            if (device.WithoutTpm)
            {
                // The password opens this PC's keys, so it's you; then they're sealed again
                // with the new secret beside the account's.
                var (typed, sealedAgain) = await AskPasswordAsync("change your Recovery Kit", offerHello: false,
                    password => SealAgainAsync(device, password, password, next));
                if (!typed)
                {
                    return;
                }
                updated = updated with { SoftwareKeys = sealedAgain };
            }
            if (device.HasPassword)
            {
                // The password's key opens the account's secret, so it's you; then wraps the new one.
                var (typed, wrapped) = await AskPasswordAsync("change your Recovery Kit", offerHello: false,
                    password => WithPasswordSignatureAsync(device, password, (signature, publicKey) =>
                    {
                        CryptographicOperations.ZeroMemory(KeysteadFfiMethods.UnwrapForWindowsPassword(
                            device.PasswordSecret!.ToJsonString(), signature, device.Challenge, publicKey));
                        return Wrapped(KeysteadFfiMethods.WrapForWindowsPassword(next, signature, device.Challenge, publicKey));
                    }));
                if (!typed)
                {
                    return;
                }
                updated = updated with { NewPasswordSecret = wrapped };
            }
            if (device.HasHello)
            {
                // The same Windows Hello key as the account's: it opens it, so it's yours.
                var (signed, wrapped) = await WithHelloSignatureAsync(device, (signature, publicKey) =>
                {
                    CryptographicOperations.ZeroMemory(KeysteadFfiMethods.UnwrapForWindowsHello(
                        device.AccountSecret!.ToJsonString(), signature, device.Challenge, publicKey));
                    return Wrapped(KeysteadFfiMethods.WrapForWindowsHello(next, signature, device.Challenge, publicKey));
                });
                if (!signed)
                {
                    return;
                }
                updated = updated with { NewAccountSecret = wrapped };
            }
            store.Save(updated);
            kept = true;
            var bytes = secret;
            var started = await Task.Run(() => open.StartKitChange(bytes));
            // From now on only a sync says whether the new secret goes.
            kept = false;
            await SyncAsync();
            if (started.Unanswered is { } why)
            {
                if (KitChangeEnded is { Why: KitChangeEnd.NotStarted })
                {
                    await DismissKitChangeEndedAsync();
                    Message = $"The change of your Recovery Kit didn't start ({why}). Your kit works as before. Try again.";
                    return;
                }
                // Waiting here now, or done already.
                if (KitChange is not { Here: true } && !KitChanged)
                {
                    Message = $"The server didn't answer ({why}), so the change of your Recovery Kit may have started or "
                        + $"not. {AppIdentity.Name} finds out at its next sync, and if it did, offers you the new kit to save.";
                    return;
                }
            }
            ShowKit(secret, afterSetup: false, newKit: true);
        }
        catch (Exception error)
        {
            if (kept)
            {
                DropNewSecret();
            }
            Message = error is WindowsHello.Refused { Cancelled: true } ? null : Describe(error);
        }
        finally
        {
            if (secret is not null)
            {
                CryptographicOperations.ZeroMemory(secret);
            }
        }
    }

    /// Shows the new kit of the change started on this PC again, after Windows Hello.
    public async Task ShowNewKitAsync()
    {
        if (Phase != Phase.Unlocked)
        {
            return;
        }
        Message = null;
        try
        {
            var opened = await OpenSecretsAsync(store.Load(), "show your new Recovery Kit");
            if (opened is not { } secrets)
            {
                return;
            }
            CryptographicOperations.ZeroMemory(secrets.Secret);
            if (secrets.NewSecret is not { } secret)
            {
                Message = "No change of your Recovery Kit was started on this PC.";
                return;
            }
            ShowKit(secret, afterSetup: false, newKit: true);
            CryptographicOperations.ZeroMemory(secret);
        }
        catch (Exception error)
        {
            Message = error is WindowsHello.Refused { Cancelled: true } ? null : Describe(error);
        }
    }

    /// Stops a change of this account's kit before it's done, from any of its devices.
    public async Task CancelKitChangeAsync()
    {
        if (vault is not { } open)
        {
            return;
        }
        try
        {
            await Task.Run(open.CancelKitChange);
            DropNewSecret();
            KitChange = null;
        }
        catch (Exception error)
        {
            Message = Describe(error);
        }
    }

    public void DismissKitChanged() => KitChanged = false;

    public void DismissRevokedInvites() => RevokedInvites = [];

    public async Task DismissKitChangeEndedAsync()
    {
        KitChangeEnded = null;
        if (vault is { } open)
        {
            try
            {
                await Task.Run(open.DismissKitChangeEnded);
            }
            catch (Exception)
            {
                // Said again after the next sync.
            }
        }
    }

    public async Task DismissOwnerChangeAsync()
    {
        OwnerChange = null;
        if (vault is { } open)
        {
            try
            {
                await Task.Run(open.DismissOwnerChangeNotice);
            }
            catch (Exception)
            {
                // Said again after the next sync.
            }
        }
    }

    /// Keeps the new secret as the account's once a sync says the change is done, or drops
    /// it once one says it ended: at once, whether or not Keystead is still unlocked.
    private void KeepOrDropNewSecret(SyncResult result)
    {
        if (result.KitChanged)
        {
            KeepNewSecret();
        }
        if (result.KitChangeEnded)
        {
            DropNewSecret();
        }
    }

    /// Applies one-shot Recovery Kit events reported by `SyncResult`; steady-state kit fields
    /// (`KitChange`, `KitChangeEnded`, `OwnerChange`, `ownerName`) are hydrated directly by `ReloadAsync`'s
    /// `LocalSnapshot()`.
    private void ApplySyncKitEvents(SyncResult result)
    {
        if (result.KitChanged)
        {
            KitChanged = true;
            if (IsAccountPage)
            {
                // The other devices were signed out: gone from the list that shows.
                _ = LoadDevicesAsync();
            }
        }
        if (result.RevokedInvites.Length > 0)
        {
            RevokedInvites = result.RevokedInvites;
        }
    }

    /// Whether this PC keeps the secret of a new kit: of a change started here that waits, or
    /// that may, as the server's answer to starting it never came. Sealed for a password
    /// alone, one that took the account's place stays where it was, with no other beside it.
    private static bool KeepsNewSecret(DeviceStore.Device device) =>
        device.NewAccountSecret is not null || device.NewPasswordSecret is not null
            || (device.SoftwareKeys?["account_secret"] is not null && device.SoftwareKeys["new_account_secret"] is not null);

    /// The change is done: the new secret is the account's from now on, the old forgotten.
    private void KeepNewSecret()
    {
        try
        {
            var device = store.Load();
            if (device.SoftwareKeys is { } keys)
            {
                store.Save(device with { SoftwareKeys = AfterKitChange(keys, done: true) });
            }
            else if (device.NewAccountSecret is not null || device.NewPasswordSecret is not null)
            {
                store.Save(device with
                {
                    AccountSecret = device.NewAccountSecret ?? device.AccountSecret,
                    NewAccountSecret = null,
                    PasswordSecret = device.NewPasswordSecret ?? device.PasswordSecret,
                    NewPasswordSecret = null,
                });
            }
        }
        catch (Exception error)
        {
            Message = $"Couldn't keep your new Recovery Kit's secret on this PC ({Describe(error)}). "
                + "Keep Keystead open and try again.";
        }
    }

    /// The change ended without being done: the new secret is forgotten.
    private void DropNewSecret()
    {
        try
        {
            var device = store.Load();
            if (device.SoftwareKeys is { } keys)
            {
                store.Save(device with { SoftwareKeys = AfterKitChange(keys, done: false) });
            }
            else if (device.NewAccountSecret is not null || device.NewPasswordSecret is not null)
            {
                store.Save(device with { NewAccountSecret = null, NewPasswordSecret = null });
            }
        }
        catch (Exception)
        {
            // Nothing opens it but Windows Hello, and the next change replaces it.
        }
    }

    /// "today at 2:02 PM", "on 14 Dec at 2:02 PM".
    private static string When(long seconds)
    {
        var at = DateTimeOffset.FromUnixTimeSeconds(seconds).LocalDateTime;
        return at.Date == DateTime.Today ? $"today at {at:t}"
            : at.Date == DateTime.Today.AddDays(1) ? $"tomorrow at {at:t}"
            : $"on {at:d MMM} at {at:t}";
    }

#if DEBUG
    /// A change of the demo account's kit while it waits, for snapshots.
    public void ShowDemoKitChange(bool here, bool owner)
    {
        var started = new DateTimeOffset(DateTime.Today.AddHours(14).AddMinutes(2)).ToUnixTimeSeconds();
        var until = started + (owner ? 72 : 7 * 24) * 3600;
        KitChange = new KitChange(
            here, "d2", "MacBook Pro", started, until, owner ? until + 7 * 24 * 3600 : until,
            "3f2a-9c41-07be-d58e-1a6c-44f0-92d7-e31b", owner);
    }

    /// The change ended without being done, as the device it was started on went, or, the
    /// owner's, wasn't there to finish it.
    public void ShowDemoKitChangeEnded(KitChangeEnd why = KitChangeEnd.DeviceGone)
    {
        KitChange = null;
        KitChangeEnded = new KitChangeEnded("MacBook Pro", false, true, why);
    }

    public void ShowDemoKitChanged()
    {
        KitChange = null;
        KitChanged = true;
    }

    public void ShowDemoOwnerChange()
    {
        KitChanged = false;
        OwnerChange = new OwnerChangeNotice(
            DateTimeOffset.Now.ToUnixTimeSeconds(), "3f2a-9c41-07be-d58e-1a6c-44f0-92d7-e31b");
        RevokedInvites = ["Riley"];
    }
#endif
}
