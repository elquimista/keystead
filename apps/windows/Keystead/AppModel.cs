using System.ComponentModel;
using System.IO;
using System.Runtime.CompilerServices;
using System.Security.Cryptography;
using System.Text.Json.Nodes;
using Keystead.Core;

namespace Keystead;

/// What the window shows.
internal enum Phase
{
    /// No account on this PC: join a team, set up a new one, add this PC or recover.
    Welcome,
    JoinTeam,
    NewServer,
    /// Adding this PC to an account another device has: pasting the line it shows.
    AddThisPc,
    /// Waiting for the other device to send the account, showing the code to type there.
    AddingThisPc,
    /// Recovering an account with its Recovery Kit's 24 words.
    Recover,
    /// Recovering with the owner's help: pasting the line they sent.
    RecoverWithHelp,
    /// Waiting for the owner to approve this PC's new keys, or to finish once they have.
    WaitingForOwner,
    /// Choosing how this PC will unlock, after a setup form: Windows Hello, a Keystead
    /// password, or both.
    ChooseUnlock,
    Locked,
    /// Something's under way: setting up, joining or unlocking.
    Working,
    Unlocked,
}

/// The app's state and what it does, as the Mac's AppModel: setting up this PC with an
/// account, unlocking with Windows Hello, locking. The logic itself is the core's; this
/// supplies the account secret and the sign-in key, and keeps the window up to date.
internal sealed partial class AppModel : INotifyPropertyChanged
{
    private readonly DeviceStore store = new();
    private Vault? vault;
    private SignInKey? signer;

    /// Whether a newer Keystead is out, apart from any account: it checks while locked too.
    public Updates Updates { get; } = new();

    /// This PC's settings: how long Keystead may go unused before it locks.
    public Settings Settings { get; } = new();

    /// The account page's choices for that, as the Mac's Settings › Security lists them.
    public IReadOnlyList<LockChoice> LockChoices { get; } =
        [.. AutoLock.Choices.Select(minutes => new LockChoice(minutes, AutoLock.Label(minutes)))];

    public AppModel()
    {
        phase = store.IsEnrolled ? Phase.Locked : Phase.Welcome;
        if (store.IsEnrolled)
        {
            ReadLockedAccount();
            ReadUnlockWays();
        }
    }

    public event PropertyChangedEventHandler? PropertyChanged;
    /// Fired once when a batched multi-property update finishes, so the window updates once.
    public event Action? ChangesApplied;

    private int batchDepth;
    private bool batchDirty;

    public bool IsBatchingChanges => batchDepth > 0;

    private BatchScope BatchChanges() => new(this);

    private readonly struct BatchScope : IDisposable
    {
        private readonly AppModel model;

        public BatchScope(AppModel model)
        {
            this.model = model;
            model.batchDepth++;
        }

        public void Dispose()
        {
            if (--model.batchDepth == 0 && model.batchDirty)
            {
                model.batchDirty = false;
                model.ChangesApplied?.Invoke();
            }
        }
    }

    private Phase phase;
    public Phase Phase
    {
        get => phase;
        set
        {
            if (value != phase)
            {
                NoteSetupPage(phase, value);
            }
            Set(ref phase, value);
        }
    }

    /// What's under way, while `Phase` is `Working`.
    private string status = "";
    public string Status
    {
        get => status;
        private set => Set(ref status, value);
    }

    /// Why the last thing failed, or what to know about it.
    private string? message;
    public string? Message
    {
        get => message;
        set
        {
            messageIsNews = false;
            Set(ref message, value);
            Notify(nameof(MessageIsNews));
        }
    }

    private bool messageIsNews;
    /// Whether the message is news rather than a problem, as after joining: information,
    /// not a warning.
    public bool MessageIsNews => messageIsNews && message is not null;

    /// Says something that went well, shown as information rather than a warning.
    public void Tell(string news)
    {
        Message = news;
        messageIsNews = true;
        Notify(nameof(MessageIsNews));
    }

    private Identity? me;
    public Identity? Me
    {
        get => me;
        private set => Set(ref me, value);
    }

    // MARK: Setting up

    /// Claims a server that's just been set up, with the code it printed: you become its
    /// owner.
    /// The owner's account then exists only on this PC, so the Recovery Kit shows next.
    public Task SetUpAsync(string server, string setupCode, string name) =>
        EnrollAsync("Setting up…", (secret, deviceId, signer) => Vault.Setup(
            store.ProfilePath, server, setupCode, name, secret, deviceId, Environment.MachineName, signer),
            showKit: true);

    /// Joins a team with an invite, after checking the owner's fingerprint it carries.
    public Task JoinAsync(Invitation invite) =>
        EnrollAsync("Joining…", (secret, deviceId, signer) => Vault.Join(
            store.ProfilePath, invite.Server, invite.Token, invite.OwnerFingerprint, invite.Key,
            secret, deviceId, Environment.MachineName, signer));

    /// Checks a Recovery Kit with its server before asking how this PC will unlock: the words
    /// read, the server takes them, and the owner's fingerprint is right. Returns whose it is;
    /// if it brings nothing back, null, saying why, such as that a newer kit replaced it.
    /// Registers nothing.
    public async Task<KitCheck?> CheckRecoveryKitAsync(string server, string ownerFingerprint, string words)
    {
        Message = null;
        byte[] secret;
        try
        {
            secret = KeysteadFfiMethods.AccountSecretFromRecoveryWords(words);
        }
        catch (Exception error)
        {
            Message = $"Check the words: {Describe(error)}.";
            return null;
        }
        try
        {
            var owner = ownerFingerprint.Trim();
            return await Task.Run(() => KeysteadFfiMethods.CheckRecoveryKit(
                server.Trim(), secret, owner.Length == 0 ? null : owner));
        }
        catch (Exception error)
        {
            Message = Updates.Sentence(Describe(error));
            return null;
        }
        finally
        {
            CryptographicOperations.ZeroMemory(secret);
        }
    }

    /// Brings an account back on this PC with the 24 words of its Recovery Kit. The owner's
    /// fingerprint from the kit is checked before anything is registered; the owner can
    /// leave it empty, and their own keys are checked instead. Then your account page shows,
    /// with your devices, to remove the lost one.
    public async Task RecoverAsync(string server, string ownerFingerprint, string words)
    {
        byte[] secret;
        try
        {
            secret = KeysteadFfiMethods.AccountSecretFromRecoveryWords(words);
        }
        catch (Exception error)
        {
            // Such as "word 7 isn't on the recovery kit word list".
            Message = $"Check the words: {Describe(error)}.";
            return;
        }
        var owner = ownerFingerprint.Trim();
        var recovered = await EnrollAsync("Recovering your account…", (key, deviceId, signer) => Vault.Recover(
            store.ProfilePath, server.Trim(), owner.Length == 0 ? null : owner, key, deviceId,
            Environment.MachineName, signer), secret);
        if (recovered)
        {
            ShowAccount();
            Message = "Your account is back. Remove the device you lost under Devices, so it can't sign in any more.";
        }
    }

    /// Why this PC can't hold an account as chosen, or null if it can: Keystead needs a TPM,
    /// and Windows Hello unless a Keystead password was chosen; or, where the team takes PCs
    /// without one, that password alone.
    private async Task<string?> MissingAsync()
    {
        if (settingUpWithoutTpm)
        {
            return setupPassword is null ? "Choose a Keystead password first." : null;
        }
        if (TpmStatus.Now() is not TpmState.Ready and var state)
        {
            return $"{TpmStatus.Title(state)}. {TpmStatus.Help(state)}";
        }
        await CheckHelloAsync();
        if (setupPassword is null && !HelloAvailable)
        {
            return "Set up Windows Hello first, with a PIN at least: Settings › Accounts › Sign-in options. "
                + "Or choose a Keystead password.";
        }
        return null;
    }

    /// Sets this PC up with an account secret, a new one unless given (recovering): what
    /// unlocks it first, Windows Hello asking twice, so cancelling there leaves nothing
    /// behind, here or on the server; then a sign-in key in the TPM, and `enroll`, which
    /// saves the profile. True once the account is on this PC.
    private async Task<bool> EnrollAsync(
        string doing, Func<byte[], string, SignInKey, Vault> enroll, byte[]? givenSecret = null, bool showKit = false)
    {
        Message = null;
        if (await MissingAsync() is { } missing)
        {
            Message = missing;
            return false;
        }
        var before = Phase;
        var deviceId = KeysteadFfiMethods.NewDeviceId();
        var signInKey = AppIdentity.SignInKeyName(deviceId);
        var secret = givenSecret ?? RandomNumberGenerator.GetBytes(32);
        SignInKey? newSigner = null;
        DeviceStore.Device? made = null;
        var saved = false;
        try
        {
            var password = setupPassword;
            if (password is not null)
            {
                Show("Making your Keystead password's key…");
            }
            newSigner = MakeSignInKey(signInKey);
            made = await MakeUnlockKeysAsync(deviceId, signInKey, secret, password, newSigner);

            Show(doing);
            var keySigner = newSigner;
            var opened = await Task.Run(() => enroll(secret, deviceId, keySigner));
            store.Save(made);
            saved = true;
            ReadUnlockWays();
            await OpenedAsync(opened, keySigner);
            if (showKit)
            {
                ShowKit(secret, afterSetup: true);
            }
            return true;
        }
        catch (Exception error) when (saved)
        {
            // Set up, but showing it failed: it's this PC's account now, to unlock.
            Message = Describe(error);
            CloseVault();
            Phase = Phase.Locked;
            return true;
        }
        catch (Exception error)
        {
            Message = error is WindowsHello.Refused { Cancelled: true } ? null : Describe(error);
            Phase = before;
            newSigner?.Dispose();
            DeleteSignInKey(signInKey);
            store.ForgetAccount();
            if (made is not null)
            {
                await DeleteUnlockKeysAsync(made);
            }
            return false;
        }
        finally
        {
            CryptographicOperations.ZeroMemory(secret);
        }
    }

    // MARK: Locking

    /// Unlocks with `password`, the Keystead password, or with Windows Hello, which asks;
    /// then opens the vault from this PC's copy and syncs behind it. A password that isn't
    /// the one says so under its field, to try again.
    public async Task UnlockAsync(string? password = null)
    {
        if (Phase != Phase.Locked || CheckingPassword)
        {
            return;
        }
        Message = null;
        PasswordProblem = null;
        byte[]? secret = null;
        byte[]? newSecret = null;
        SignInKey? softwareKey = null;
        unlocking = true;
        awayWhileUnlocking = false;
        try
        {
            var device = store.Load();
            if (password is not null)
            {
                CheckingPassword = true;
                try
                {
                    if (device.WithoutTpm)
                    {
                        (secret, newSecret, softwareKey) = await OpenWithoutTpmAsync(device, password);
                    }
                    else
                    {
                        (secret, newSecret) = await OpenWithPasswordAsync(device, password);
                    }
                }
                catch (TpmPasswordKey.Refused refused)
                {
                    PasswordProblem = refused.Message;
                    return;
                }
                finally
                {
                    CheckingPassword = false;
                }
            }
            else if (await OpenWithHelloAsync(device) is { } secrets)
            {
                (secret, newSecret) = secrets;
            }
            else
            {
                return;
            }
            Show("Unlocking…");
            var keySigner = softwareKey ?? TpmSigner.Open(device.SignInKey);
            var key = secret;
            Vault opened;
            try
            {
                opened = await Task.Run(() => Vault.Open(store.ProfilePath, key, keySigner));
            }
            catch (Exception)
            {
                keySigner.Dispose();
                throw;
            }
            // A change of the Recovery Kit started here waits: the vault holds the new keys
            // too, for a sync to finish it with.
            if (newSecret is { } next)
            {
                opened.ResumeKitChange(next);
            }
            await OpenedAsync(opened, keySigner);
            // Windows locked, or the PC slept, while Windows Hello asked or the vault opened.
            if (awayWhileUnlocking)
            {
                LockBecauseAway();
            }
        }
        catch (Exception error)
        {
            Message = error is WindowsHello.Refused { Cancelled: true } ? null : Describe(error);
            CloseVault();
            Phase = Phase.Locked;
        }
        finally
        {
            unlocking = false;
            if (secret is not null)
            {
                CryptographicOperations.ZeroMemory(secret);
            }
            if (newSecret is not null)
            {
                CryptographicOperations.ZeroMemory(newSecret);
            }
        }
    }

    /// The account secret, from Windows Hello or the Keystead password, which ask, to check
    /// it's you before showing the Recovery Kit or letting the owner keep your key: `reason`
    /// says what for, as "show your Recovery Kit". Null if cancelled, or with a message if
    /// Windows Hello no longer has Keystead's key; throws if it's refused.
    private async Task<byte[]?> OpenSecretAsync(DeviceStore.Device device, string reason)
    {
        if (await OpenSecretsAsync(device, reason) is not { } secrets)
        {
            return null;
        }
        if (secrets.NewSecret is { } unused)
        {
            CryptographicOperations.ZeroMemory(unused);
        }
        return secrets.Secret;
    }

    /// The account secret, and its new one while a change of the Recovery Kit started on
    /// this PC waits: with a Keystead password, asked for in a dialog, which offers Windows
    /// Hello too where it unlocks; otherwise from Windows Hello. Null if cancelled.
    private async Task<(byte[] Secret, byte[]? NewSecret)?> OpenSecretsAsync(DeviceStore.Device device, string reason)
    {
        if (device.HasPassword || device.WithoutTpm)
        {
            var useHello = false;
            var (typed, secrets) = await AskPasswordAsync(
                reason, device.HasHello, password => OpenWithPasswordAsync(device, password), () => useHello = true);
            if (typed)
            {
                return secrets;
            }
            if (!useHello)
            {
                return null;
            }
        }
        return await OpenWithHelloAsync(device);
    }

    /// The account secret, and its new one, from one Windows Hello signature.
    private async Task<(byte[] Secret, byte[]? NewSecret)?> OpenWithHelloAsync(DeviceStore.Device device)
    {
        var (signed, secrets) = await WithHelloSignatureAsync(device, (signature, publicKey) =>
        {
            var secret = KeysteadFfiMethods.UnwrapForWindowsHello(
                device.AccountSecret!.ToJsonString(), signature, device.Challenge, publicKey);
            var next = device.NewAccountSecret is { } wrapped
                ? KeysteadFfiMethods.UnwrapForWindowsHello(wrapped.ToJsonString(), signature, device.Challenge, publicKey)
                : null;
            return (secret, next);
        });
        return signed ? secrets : null;
    }

    /// Windows Hello's signature over the challenge, which it asks for, given to `use` with
    /// the key's public key, then forgotten. Not done, with a message, if Windows Hello
    /// doesn't unlock Keystead here or no longer has its key.
    private async Task<(bool Done, T Value)> WithHelloSignatureAsync<T>(
        DeviceStore.Device device, Func<byte[], byte[], T> use)
    {
        if (!device.HasHello)
        {
            Message = "Windows Hello doesn't unlock Keystead on this PC: use your Keystead password.";
            return (false, default!);
        }
        var hello = await WindowsHello.OpenAsync(device.HelloKey!);
        var publicKey = hello is null ? null : WindowsHello.PublicKey(hello);
        if (hello is null || publicKey is null || !publicKey.AsSpan().SequenceEqual(device.HelloPublicKey))
        {
            Message = device.HasPassword
                ? "Windows Hello no longer has Keystead's key, as after its PIN was reset. Use your Keystead password."
                : "Windows Hello no longer has Keystead's key, as after its PIN was reset. "
                    + "Sign out of Keystead on this PC, then add this PC again from another device, or with your Recovery Kit.";
            return (false, default!);
        }
        var signature = await WindowsHello.SignAsync(hello, device.Challenge);
        try
        {
            return (true, use(signature, publicKey));
        }
        finally
        {
            CryptographicOperations.ZeroMemory(signature);
        }
    }

    private bool unlocking;
    private bool awayWhileUnlocking;

    /// Locks because you stepped away (AutoLock): Windows locked, the PC slept, or Keystead
    /// went unused. While unlocking, it locks as soon as that's done instead.
    public void LockBecauseAway()
    {
        if (Phase != Phase.Unlocked)
        {
            awayWhileUnlocking |= unlocking;
            return;
        }
        Lock();
    }

    /// Drops the unlocked vault and clears a password copied from it; its keys are freed
    /// with it.
    public void Lock()
    {
        if (Phase != Phase.Unlocked)
        {
            return;
        }
        KeepPlace();
        // Unlocking goes back to that place alone, with nothing searched for: what's selected
        // is what it had, a login a search found in All logins too.
        ForgetSearchStart();
        ForgetSeveralFolders();
        if (listedPlace is not null)
        {
            listedPlace = PlaceKey();
        }
        NoteSelectionLeft();
        CloseVault();
        Message = null;
        // Your picture may have changed since.
        ReadLockedAccount();
        Phase = Phase.Locked;
    }

    /// Where you were when Keystead locked, by folder ID, never a name, so unlocking brings you
    /// back there, as the Mac keeps your place. The login selected there comes back as in any
    /// place returned to (`keptSelections`).
    private (NavKind Kind, string? FolderId)? keptPlace;
    private bool returningToPlace;

    private void KeepPlace() => keptPlace = section is { IsHeader: false } place
        ? (place.Kind, place.Folder is { } name ? folderList.FirstOrDefault(folder => folder.Name == name)?.Id : null)
        : null;

    private void ReturnToPlace()
    {
        if (keptPlace is not { } kept)
        {
            return;
        }
        keptPlace = null;
        // What it had, whatever All logins, listed first, has selected.
        returningToPlace = true;
        if (kept.Kind == NavKind.Folder)
        {
            if (folderList.FirstOrDefault(folder => folder.Id == kept.FolderId)?.Name is { } name)
            {
                ShowFolder(name);
            }
        }
        else if (Sections.FirstOrDefault(entry => entry.Kind == kept.Kind) is { } entry)
        {
            Section = entry;
        }
        returningToPlace = false;
    }

    private void CloseVault()
    {
        StopAutoSync();
        ForgetLogins();
        vault?.Dispose();
        vault = null;
        signer?.Dispose();
        signer = null;
        Me = null;
    }

    private async Task OpenedAsync(Vault opened, SignInKey keySigner)
    {
        vault = opened;
        signer = keySigner;
        StartLogins(new VaultSource(opened));
        // So the first sync takes where the server stands, and the first wait goes on from
        // there rather than answering at once and calling for the same sync again.
        await Task.Run(opened.WillWaitForChanges);
        await ReloadAsync(afterUnlock: true);
        ReturnToPlace();
        Phase = Phase.Unlocked;
        await SyncAsync();
        // Waiting for changes from where that sync left off; not if it locked meanwhile, when
        // the next unlock waits.
        if (vault == opened)
        {
            StartAutoSync(opened);
        }
    }

    // MARK: Unlocked

    private int syncsRunning;
    /// Whether a sync is running, for the pane's Sync to turn while it does.
    public bool IsSyncing => syncsRunning > 0;
    /// The syncs asked for: one at a time, and one asked for during another runs right after
    /// it, as on the Mac, now that waiting for changes, the window coming back to the front
    /// and Sync can each ask at once.
    private Task? syncing;
    private bool syncAgain;
    /// Whether the last sync failed, so waiting for changes tries again less and less often.
    private bool lastSyncFailed;

    /// Fetches what changed on the server, then shows the logins again. Asked for while
    /// another sync runs, it runs right after that one, and this returns once it has.
    public Task SyncAsync()
    {
        if (syncing is { IsCompleted: false } running)
        {
            syncAgain = true;
            return running;
        }
        syncing = SyncWhileAskedAsync();
        return syncing;
    }

    private async Task SyncWhileAskedAsync()
    {
        do
        {
            syncAgain = false;
            await SyncOnceAsync();
        }
        while (syncAgain);
    }

    private async Task SyncOnceAsync()
    {
        if (vault is not { } open)
        {
            return;
        }
        SyncStatus = "Syncing…";
        syncsRunning++;
        Notify(nameof(IsSyncing));
        try
        {
            var result = await Task.Run(open.Sync);
            // First, even if Keystead locked meanwhile: the vault moved to the new keys, and
            // opens only with the new secret from now on.
            KeepOrDropNewSecret(result);
            if (vault == open)
            {
                var anythingChanged = result.Changed || result.KitChanged || result.KitChangeEnded
                    || result.Approved.Length > 0 || result.RevokedInvites.Length > 0;
                if (anythingChanged)
                {
                    ApplySyncKitEvents(result);
                    await ReloadAsync();
                    if (IsDeletedPage)
                    {
                        await ReloadDeletedAsync();
                    }
                    else if (IsPeoplePage || IsGroupsPage)
                    {
                        await ReloadPeopleAsync();
                    }
                }
                else if (health is null)
                {
                    _ = CheckHealthAsync(quietly: !IsHealthPage);
                }
                if (!abilitiesVerified && source is { } from)
                {
                    _ = VerifyAbilitiesAsync(from);
                }
                lastSynced = DateTime.Now;
                lastSyncFailed = false;
                SyncStatus = $"Synced at {lastSynced:t}";
            }
        }
        catch (Exception error)
        {
            if (vault == open)
            {
                // Tried, so not again as soon as the window comes back to the front.
                lastSynced = DateTime.Now;
                lastSyncFailed = true;
                SyncStatus = "Not synced";
                Message = $"Couldn't sync ({Reason(error)}). Showing the copy on this PC.";
            }
        }
        finally
        {
            syncsRunning--;
            Notify(nameof(IsSyncing));
        }
    }

    /// Signs out of this PC, as the Mac's Sign Out: tells the server to forget this device,
    /// then deletes the profile, the device file and both keys. Coming back means adding
    /// this PC again, or the Recovery Kit.
    public async Task SignOutAsync()
    {
        if (vault is not { } open)
        {
            return;
        }
        // No syncing while the server forgets this PC.
        StopAutoSync();
        Show("Signing out…");
        string? notTold;
        try
        {
            notTold = await Task.Run(open.SignOut);
        }
        catch (Exception error)
        {
            notTold = Reason(error);
        }
        var device = store.Load();
        ForgetLogins();
        vault = null;
        open.Dispose();
        signer?.Dispose();
        signer = null;
        DeleteSignInKey(device.SignInKey);
        await DeleteUnlockKeysAsync(device);
        store.ForgetAccount();
        ForgetSelections();
        Me = null;
        Message = notTold is null
            ? null
            : $"Signed out, but the server couldn't be told ({notTold}). This PC stays in your device list until you remove it from another device.";
        Phase = Phase.Welcome;
    }

    // MARK: -

    /// Shows a page for snapshots, without doing anything.
    public void ShowForSnapshot(Phase page, string? note = null)
    {
        Message = note;
        Phase = page;
    }

    private void Show(string doing)
    {
        Status = doing;
        Phase = Phase.Working;
    }

    /// Why something failed, to say on its own; `Reason` is for the middle of a sentence.
    public static string Describe(Exception error) =>
        error is CoreException.NoAnswer none ? Updates.Sentence(none.message) : Reason(error);

    /// Why something failed, to put in a sentence: "Couldn't sync (…)."
    public static string Reason(Exception error) => error switch
    {
        CoreException.Failed failed => failed.message,
        CoreException.NoAnswer none => none.message,
        CoreException.InvalidInput invalid => invalid.message,
        CoreException.WrongPassphrase wrong => wrong.message,
        // CLIPBRD_E_CANT_OPEN to CLIPBRD_E_CANT_CLOSE, after every retry: in words.
        System.Runtime.InteropServices.COMException { HResult: >= unchecked((int)0x800401D0) and <= unchecked((int)0x800401D4) } =>
            "Another app is using the clipboard. Try again in a moment.",
        _ => error.Message,
    };

    private void Set<T>(ref T field, T value, [CallerMemberName] string name = "")
    {
        if (EqualityComparer<T>.Default.Equals(field, value))
        {
            return;
        }
        field = value;
        Notify(name);
    }

    private void Notify(string name)
    {
        if (batchDepth > 0)
        {
            batchDirty = true;
        }
        PropertyChanged?.Invoke(this, new PropertyChangedEventArgs(name));
    }
}

/// One of the account page's choices for how long Keystead may go unused before it locks,
/// read out by screen readers as its words.
internal sealed record LockChoice(int Minutes, string Text)
{
    public override string ToString() => Text;
}
