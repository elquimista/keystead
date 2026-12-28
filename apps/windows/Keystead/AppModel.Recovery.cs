using System.Security.Cryptography;
using System.Windows;
using Keystead.Core;

namespace Keystead;

/// The account secret as a Recovery Kit's 24 words, with what else the kit says.
internal sealed record RecoveryKit(string[] Words, string Name, string Server, string Fingerprint, string OwnerFingerprint)
{
    public bool OwnerIsYou => Fingerprint == OwnerFingerprint;
}

/// One of the account's devices, on the account page. `Given` is its name as the server
/// keeps it, empty for one without; `Name` is what shows.
internal sealed record DeviceRow(string Id, string Name, string Detail, bool Current, string Given)
{
    public override string ToString() => Spoken.Join(Name, Detail);

    public Visibility RemoveVisibility => Current ? Visibility.Collapsed : Visibility.Visible;
    /// Sign out…, on this PC's own row.
    public Visibility SignOutVisibility => Current ? Visibility.Visible : Visibility.Collapsed;
}

/// Recovering an account: with the Recovery Kit's words, or with the owner's help; the kit
/// itself; letting the owner keep your key (escrow); and your devices, to remove a lost one.
internal sealed partial class AppModel
{
    // MARK: Recovering with the owner's help

    /// The keys this PC sends the owner, kept while waiting for their approval and, once
    /// they've approved, until finishing works (Windows Hello cancelled, say), so the owner
    /// needn't start over.
    private sealed record NewKeys(
        string Line, byte[] Secret, string DeviceId, string KeyName, SignInKey Signer, string? Password);

    private NewKeys? waitingKeys;
    private bool ownerApproved;
    private CancellationTokenSource? ownerWait;

    private RecoveryClaimInfo? claim;
    /// While waiting for the owner: whose account, and the fingerprint to read to them.
    public RecoveryClaimInfo? Claim
    {
        get => claim;
        private set => Set(ref claim, value);
    }

    private bool ownerUnreachable;
    /// The server couldn't be reached the last time this PC asked; it keeps asking.
    public bool OwnerUnreachable
    {
        get => ownerUnreachable;
        private set => Set(ref ownerUnreachable, value);
    }

    /// The owner approved this PC's new keys, and finishing needs another try.
    public bool RecoveryNeedsFinishing => ownerApproved && (waitingKeys is not null || IsDemo);

    private bool IsDemo
    {
        get
        {
#if DEBUG
            return isDemo;
#else
            return false;
#endif
        }
    }

    /// Recovers an account with the line the owner sent, when every device and the Recovery
    /// Kit are gone: makes new keys, shows their fingerprint to read to the owner, and waits
    /// for their approval. Nothing stays on this PC unless they approve.
    public async Task RecoverWithHelpAsync(string line)
    {
        Message = null;
        line = line.Trim();
        try
        {
            KeysteadFfiMethods.ParseRecoveryLine(line);
        }
        catch (Exception)
        {
            Message = "That doesn't look like a recovery line. Paste the whole line your team's owner "
                + "sent you, starting with “keystead recover-with-help”.";
            return;
        }
        if (await MissingAsync() is { } missing)
        {
            Message = missing;
            return;
        }
        var secret = RandomNumberGenerator.GetBytes(32);
        var deviceId = KeysteadFfiMethods.NewDeviceId();
        var keyName = AppIdentity.SignInKeyName(deviceId);
        SignInKey? signer = null;
        var wait = new CancellationTokenSource();
        ownerWait = wait;
        try
        {
            Show("Sending your new keys…");
            signer = MakeSignInKey(keyName);
            var publicSigner = signer;
            // Claiming takes only the sign-in key's public half: no Windows Hello yet.
            Claim = await Task.Run(() => KeysteadFfiMethods.ClaimRecovery(
                line, secret, deviceId, Environment.MachineName, publicSigner));
            waitingKeys = new(line, secret, deviceId, keyName, signer, setupPassword);
            Phase = Phase.WaitingForOwner;
            await WaitForOwnerAsync(line, wait.Token);
            ownerApproved = true;
            Notify(nameof(RecoveryNeedsFinishing));
        }
        catch (Exception error)
        {
            ForgetNewKeys(secret, keyName, signer);
            if (error is not OperationCanceledException)
            {
                Message = Describe(error);
            }
            Phase = Phase.RecoverWithHelp;
            return;
        }
        await FinishRecoveringWithHelpAsync();
    }

    /// Stops waiting for the owner; this PC forgets the keys it sent.
    public void CancelRecoveringWithHelp()
    {
        if (ownerApproved)
        {
            // Approved, but not finished: giving up, with the Windows Hello key a try may
            // have made.
            if (waitingKeys is { } keys)
            {
                ForgetNewKeys(keys.Secret, keys.KeyName, keys.Signer);
            }
            if (!store.IsEnrolled)
            {
                _ = WindowsHello.DeleteAsync(AppIdentity.HelloKeyName);
            }
            setupPassword = null;
            Message = null;
            Phase = Phase.RecoverWithHelp;
            return;
        }
        ownerWait?.Cancel();
    }

    private void ForgetNewKeys(byte[] secret, string keyName, SignInKey? signer)
    {
        CryptographicOperations.ZeroMemory(secret);
        signer?.Dispose();
        DeleteSignInKey(keyName);
        waitingKeys = null;
        ownerApproved = false;
        Claim = null;
        OwnerUnreachable = false;
        Notify(nameof(RecoveryNeedsFinishing));
    }

    /// Asks every few seconds whether the owner approved. A server it can't reach doesn't
    /// end the wait; a cancelled or expired recovery does.
    private async Task WaitForOwnerAsync(string line, CancellationToken cancel)
    {
        while (true)
        {
            cancel.ThrowIfCancellationRequested();
            RecoveryProgress? progress = null;
            try
            {
                progress = await Task.Run(() => KeysteadFfiMethods.RecoveryProgress(line), cancel);
                OwnerUnreachable = false;
            }
            catch (Exception error) when (error is not OperationCanceledException)
            {
                OwnerUnreachable = true;
            }
            switch (progress)
            {
                case RecoveryProgress.Approved:
                    cancel.ThrowIfCancellationRequested();
                    return;
                case RecoveryProgress.Ended:
                    throw new InvalidOperationException(
                        "Your team's owner cancelled this recovery, or it expired. Ask them to start it again.");
            }
            await Task.Delay(TimeSpan.FromSeconds(3), cancel);
        }
    }

    /// The owner approved this PC's new keys: wraps the new account secret as chosen, with
    /// Windows Hello, which asks twice, or the Keystead password, keeps the keys and signs in; then shows the new Recovery
    /// Kit, as the old one no longer works. If that doesn't work out, the approval stays
    /// here to try again.
    public async Task FinishRecoveringWithHelpAsync()
    {
        if (!ownerApproved || waitingKeys is not { } keys)
        {
            return;
        }
        Message = null;
        var saved = false;
        try
        {
            await CheckHelloAsync();
            if (keys.Password is not null)
            {
                Show("Making your Keystead password's key…");
            }
            var made = await MakeUnlockKeysAsync(keys.DeviceId, keys.KeyName, keys.Secret, keys.Password, keys.Signer);
            Show("Recovering your account…");
            store.Save(made);
            Vault opened;
            try
            {
                opened = await Task.Run(() => Vault.FinishRecovery(
                    store.ProfilePath, keys.Line, keys.Secret, keys.DeviceId, Environment.MachineName, keys.Signer));
            }
            catch (Exception)
            {
                store.ForgetAccount();
                await DeleteUnlockKeysAsync(made);
                throw;
            }
            saved = true;
            ReadUnlockWays();
            waitingKeys = null;
            ownerApproved = false;
            Claim = null;
            Notify(nameof(RecoveryNeedsFinishing));
            try
            {
                await OpenedAsync(opened, keys.Signer);
                ShowKit(keys.Secret, afterSetup: false);
            }
            finally
            {
                CryptographicOperations.ZeroMemory(keys.Secret);
            }
        }
        catch (Exception error) when (saved)
        {
            Message = Describe(error);
            CloseVault();
            Phase = Phase.Locked;
        }
        catch (Exception error)
        {
            Message = error is WindowsHello.Refused { Cancelled: true }
                ? "Your team's owner approved your new keys. Choose Finish recovering when you're ready for Windows Hello."
                : $"Your team's owner approved your new keys, but this PC couldn't finish ({Describe(error)}). "
                    + "Choose Finish recovering to try again.";
            Phase = Phase.WaitingForOwner;
        }
    }

    // MARK: The Recovery Kit

    private RecoveryKit? kit;
    /// The Recovery Kit while it shows; nothing keeps it after.
    public RecoveryKit? Kit
    {
        get => kit;
        private set => Set(ref kit, value);
    }

    private bool kitAfterSetup;
    /// The kit shows right after setting up a server, which says why it matters.
    public bool KitAfterSetup
    {
        get => kitAfterSetup;
        private set => Set(ref kitAfterSetup, value);
    }

    private bool kitWordsShown;
    /// The kit's words show; hidden until asked for, in case someone is looking over your
    /// shoulder.
    public bool KitWordsShown
    {
        get => kitWordsShown;
        set => Set(ref kitWordsShown, value);
    }

    private bool kitCopied;
    /// The kit's words were just copied, and the clipboard still holds them.
    public bool KitCopied
    {
        get => kitCopied;
        private set => Set(ref kitCopied, value);
    }

    private string? kitCopyProblem;
    /// Why the kit's words couldn't be copied, for beside the button.
    public string? KitCopyProblem
    {
        get => kitCopyProblem;
        private set => Set(ref kitCopyProblem, value);
    }

    /// Shows the kit of the account with `secret`, which it doesn't keep: the words, and the
    /// fingerprint of the keys they give, which for a new kit differs from the account's until
    /// its change is done. The owner's own kit names the owner by the same keys.
    private void ShowKit(byte[] secret, bool afterSetup, bool newKit = false)
    {
        if (Me is not { } me)
        {
            return;
        }
        KitAfterSetup = afterSetup;
        KitIsNew = newKit;
        KitWordsShown = false;
        KitCopied = false;
        KitCopyProblem = null;
        var words = KeysteadFfiMethods.RecoveryWords(secret);
        var fingerprint = KeysteadFfiMethods.AccountFingerprint(secret);
        Kit = new(words.Split(' ', StringSplitOptions.RemoveEmptyEntries), me.Name, me.Server, fingerprint,
            me.IsOwner ? fingerprint : me.OwnerFingerprint);
    }

    /// Shows the Recovery Kit, after Windows Hello.
    public async Task ShowRecoveryKitAsync()
    {
        Message = null;
#if DEBUG
        if (isDemo)
        {
            ShowKit(new byte[32], afterSetup: false);
            return;
        }
#endif
        var secret = await VerifiedSecretAsync("show your Recovery Kit");
        if (secret is null)
        {
            return;
        }
        try
        {
            ShowKit(secret, afterSetup: false);
        }
        finally
        {
            CryptographicOperations.ZeroMemory(secret);
        }
    }

    public void CloseKit()
    {
        Kit = null;
        KitCopied = false;
        KitCopyProblem = null;
    }

    /// Copies the kit's 24 words, and nothing else, the way passwords are copied.
    public async Task CopyKitWordsAsync()
    {
        if (Kit is not { } shown)
        {
            return;
        }
        var problem = await clipboard.CopyAsync(string.Join(' ', shown.Words));
        if (Kit != shown)
        {
            return;
        }
        KitCopyProblem = problem;
        KitCopied = problem is null;
        if (problem is null)
        {
            Noted("Copied your Recovery Kit's 24 words.", secret: true);
        }
    }

    /// The account secret after Windows Hello or the Keystead password asks, to check it's
    /// you, for `reason` (as "show your Recovery Kit"); null if it didn't work out, with a
    /// message unless you cancelled.
    private async Task<byte[]?> VerifiedSecretAsync(string reason)
    {
        if (Phase != Phase.Unlocked)
        {
            return null;
        }
        try
        {
            return await OpenSecretAsync(store.Load(), reason);
        }
        catch (Exception error)
        {
            Message = error is WindowsHello.Refused { Cancelled: true } ? null : Describe(error);
            return null;
        }
    }

    // MARK: Escrow and your own recovery

    /// Lets the owner recover your own logins and the folders only you are in, if you lose
    /// every device and your Recovery Kit, or stops it. Turning it on takes Windows Hello.
    public async Task SetEscrowAsync(bool on)
    {
        if (vault is not { } open)
        {
            return;
        }
        Message = null;
        if (on)
        {
            var secret = await VerifiedSecretAsync("let the owner recover your own logins and folders");
            if (secret is null)
            {
                Notify(nameof(Me));
                return;
            }
            CryptographicOperations.ZeroMemory(secret);
        }
        try
        {
            await Task.Run(() => open.SetEscrow(on));
            Me = await Task.Run(open.Identity);
        }
        catch (Exception error)
        {
            Message = Describe(error);
            Notify(nameof(Me));
        }
    }

    /// Cancels a recovery the owner started for your account, if you didn't ask for it.
    public async Task CancelOwnRecoveryAsync()
    {
        if (vault is not { } open || Me is not { } me)
        {
            return;
        }
        try
        {
            await Task.Run(() => open.CancelRecovery(me.UserId));
            Me = await Task.Run(open.Identity);
        }
        catch (Exception error)
        {
            Message = Describe(error);
        }
    }

    // MARK: Devices

    private IReadOnlyList<DeviceRow> devices = [];
    /// The account's devices, from the server, while the account page shows.
    public IReadOnlyList<DeviceRow> Devices
    {
        get => devices;
        private set => Set(ref devices, value);
    }

    public async Task LoadDevicesAsync()
    {
#if DEBUG
        if (isDemo)
        {
            Devices =
            [
                new("d1", Environment.MachineName, "This PC", true, Environment.MachineName),
                new("d2", "Sam's MacBook Air", "Added 3/14/2025", false, "Sam's MacBook Air"),
            ];
            if (WithoutTpm)
            {
                Devices = [Devices[0] with { Detail = "This PC · No TPM" }, .. Devices.Skip(1)];
            }
            ShowSoftwareDevices(IsOwner ? source?.SoftwareDevices() : null);
            return;
        }
#endif
        if (vault is not { } open)
        {
            return;
        }
        try
        {
            var list = await Task.Run(open.Devices);
            Devices = list
                .OrderByDescending(device => device.Current)
                .ThenBy(device => device.AddedAt ?? long.MaxValue)
                .Select(device => new DeviceRow(
                    device.DeviceId,
                    device.Name.Length > 0 ? device.Name : "A device without a name",
                    device.Current ? device.PasswordOnly ? "This PC · No TPM" : "This PC"
                        : device.AddedAt is { } at
                            ? $"Added {DateTimeOffset.FromUnixTimeSeconds(at).LocalDateTime:d}"
                                + (device.AddedWith == "kit" ? " with the Recovery Kit" : "")
                                + (device.PasswordOnly ? " · No TPM" : "")
                        : device.PasswordOnly ? "No TPM" : "",
                    device.Current,
                    device.Name))
                .ToList();
            if (IsOwner && source is { } from)
            {
                ShowSoftwareDevices(await Task.Run(from.SoftwareDevices));
            }
        }
        catch (Exception error)
        {
            Message = $"Couldn't get your devices ({Describe(error)}).";
        }
    }

    /// Renames one of the account's devices, this PC or another: how it shows in Keystead.
    /// Says what went wrong, if anything did.
    public async Task<string?> RenameDeviceAsync(DeviceRow device, string name)
    {
#if DEBUG
        if (isDemo)
        {
            var cleaned = KeysteadFfiMethods.CleanDeviceName(name);
            Devices = Devices
                .Select(row => row.Id == device.Id ? row with { Name = cleaned, Given = cleaned } : row)
                .ToList();
            return null;
        }
#endif
        if (vault is not { } open)
        {
            return null;
        }
        try
        {
            await Task.Run(() => open.RenameDevice(device.Id, name));
            await LoadKitDevicesAsync();
            await LoadDevicesAsync();
            return null;
        }
        catch (Exception error)
        {
            return Describe(error);
        }
    }

    /// Signs a device out for good: it can't sign in again, and has to be added again.
    public async Task RemoveDeviceAsync(DeviceRow device)
    {
        if (vault is not { } open || device.Current)
        {
            return;
        }
        try
        {
            await Task.Run(() => open.RemoveDevice(device.Id));
            // A change of the kit started on it ended with it.
            KitChange = await Task.Run(open.KitChange);
            await LoadKitDevicesAsync();
            await LoadDevicesAsync();
        }
        catch (Exception error)
        {
            Message = Describe(error);
        }
    }

    // MARK: Devices added with the Recovery Kit

    private IReadOnlyList<AccountDevice> kitDevices = [];
    /// The account's other devices added with its Recovery Kit since this PC was added, that
    /// the person hasn't said were theirs, from the last sync: the kit's words alone add a
    /// device, so whoever has them may have. The notice shows the first.
    public IReadOnlyList<AccountDevice> KitDevices
    {
        get => kitDevices;
        private set
        {
            Set(ref kitDevices, value);
            Notify(nameof(KitNoticeText));
            KitDevicesChanged?.Invoke(value);
        }
    }

    /// Hears each new list of them, for a notification while the window isn't in front
    /// (see `KitAlerts`).
    public event Action<IReadOnlyList<AccountDevice>>? KitDevicesChanged;

    /// This PC's profile, for asking while locked which devices the kit added; null before
    /// it's set up.
    public string? ProfilePath
    {
        get
        {
#if DEBUG
            if (isDemo)
            {
                return null;
            }
#endif
            return store.IsEnrolled ? store.ProfilePath : null;
        }
    }

    /// "“MacBook Pro” was added to your account with your Recovery Kit today at 14:02. …"
    public string KitNoticeText
    {
        get
        {
            if (kitDevices.FirstOrDefault() is not { } device)
            {
                return "";
            }
            var name = device.Name.Length > 0 ? $"“{device.Name}”" : "A device without a name";
            var when = "";
            if (device.AddedAt is { } at)
            {
                var added = DateTimeOffset.FromUnixTimeSeconds(at).LocalDateTime;
                when = added.Date == DateTime.Today ? $" today at {added:t}"
                    : added.Date == DateTime.Today.AddDays(-1) ? $" yesterday at {added:t}"
                    : $" on {added:d} at {added:t}";
            }
            return $"{name} was added to your account with your Recovery Kit{when}. If it wasn't you, "
                + "remove it: whoever added it has your kit's words.";
        }
    }

    private async Task LoadKitDevicesAsync()
    {
        if (vault is not { } open)
        {
            return;
        }
        try
        {
            KitDevices = await Task.Run(open.KitDevices);
        }
        catch (Exception)
        {
            // Said again after the next sync.
        }
    }

    /// Removes the device the notice is about.
    public async Task RemoveKitDeviceAsync()
    {
        if (kitDevices.FirstOrDefault() is not { } device)
        {
            return;
        }
#if DEBUG
        if (isDemo)
        {
            KitDevices = kitDevices.Skip(1).ToList();
            return;
        }
#endif
        await RemoveDeviceAsync(new DeviceRow(device.DeviceId, device.Name, "", false, device.Name));
    }

    /// The person added the device the notice is about themselves: this PC stops saying so.
    public async Task KitDeviceWasMeAsync()
    {
        if (kitDevices.FirstOrDefault() is not { } device)
        {
            return;
        }
        KitDevices = kitDevices.Skip(1).ToList();
        if (vault is not { } open)
        {
            return;
        }
        try
        {
            await Task.Run(() => open.DismissKitDevice(device.DeviceId));
        }
        catch (Exception error)
        {
            Message = Describe(error);
        }
    }

    /// Who loses what if the device the notice is about is removed, and what to do next.
    public string RemoveKitDeviceText =>
        "It won't be able to sign in any more. Whoever added it has your Recovery Kit's words and could add "
        + "another device with them: change your kit on your account page, and the old one stops working."
        + (KitDevices.FirstOrDefault() is { } device && RemovingEndsKitChange(device.DeviceId) is { } ends
            ? $"\n\n{ends}" : "");

#if DEBUG
    /// Someone added a device to the demo account with its Recovery Kit, today at 14:02.
    public void ShowDemoKitDevice()
    {
        var at = DateTime.Today.AddHours(14).AddMinutes(2);
        KitDevices = [new AccountDevice("d3", "MacBook Pro", new DateTimeOffset(at).ToUnixTimeSeconds(), false, "kit", false)];
    }
#endif

#if DEBUG
    /// The account page as a member's, or with a recovery started, for snapshots.
    public void ShowDemoAccount(bool member, bool recovering) => Me = DemoLogins.Me with
    {
        IsOwner = !member,
        Escrow = member,
        Recovering = recovering,
        Name = member ? "Mo Chen" : DemoLogins.Me.Name,
        Fingerprint = member ? "9f8e-7d6c-5b4a-3928-1706-f5e4-d3c2-b1a0" : DemoLogins.Me.Fingerprint,
    };

    public void ShowDemoKitAfterSetup() => KitAfterSetup = true;

    /// Waiting for the owner, or approved and finishing, for snapshots.
    public void ShowDemoClaim(bool approved)
    {
        isDemo = true;
        Claim = new RecoveryClaimInfo(2, "Mo Chen", "9f8e-7d6c-5b4a-3928-1706-f5e4-d3c2-b1a0");
        ownerApproved = approved;
        Notify(nameof(RecoveryNeedsFinishing));
    }
#endif
}
