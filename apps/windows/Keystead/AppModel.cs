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
    /// No account on this PC: join a team, or set up a new server.
    Welcome,
    JoinTeam,
    NewServer,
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
    private TpmSigner? signer;

    public AppModel()
    {
        phase = store.IsEnrolled ? Phase.Locked : Phase.Welcome;
    }

    public event PropertyChangedEventHandler? PropertyChanged;

    private Phase phase;
    public Phase Phase
    {
        get => phase;
        set => Set(ref phase, value);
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
        set => Set(ref message, value);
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
    public Task SetUpAsync(string server, string setupCode, string name) =>
        EnrollAsync("Setting up…", (secret, deviceId, signer) => Vault.Setup(
            store.ProfilePath, server, setupCode, name, secret, deviceId, Environment.MachineName, signer));

    /// Joins a team with an invite, after checking the owner's fingerprint it carries.
    public Task JoinAsync(Invitation invite) =>
        EnrollAsync("Joining…", (secret, deviceId, signer) => Vault.Join(
            store.ProfilePath, invite.Server, invite.Token, invite.OwnerFingerprint, invite.Key,
            secret, deviceId, Environment.MachineName, signer));

    /// Sets this PC up with a new account secret: Windows Hello first, which asks twice (to
    /// make its key, then to sign), so cancelling there leaves nothing behind, here or on
    /// the server; then a sign-in key in the TPM, and `enroll`, which saves the profile.
    private async Task EnrollAsync(string doing, Func<byte[], string, TpmSigner, Vault> enroll)
    {
        Message = null;
        if (!TpmSigner.IsAvailable())
        {
            Message = "This PC has no TPM that Windows can keep keys in, which Keystead needs.";
            return;
        }
        if (!await WindowsHello.IsAvailableAsync())
        {
            Message = "Set up Windows Hello first, with a PIN at least: Settings › Accounts › Sign-in options.";
            return;
        }
        var before = Phase;
        var deviceId = KeysteadFfiMethods.NewDeviceId();
        var signInKey = AppIdentity.SignInKeyName(deviceId);
        var secret = RandomNumberGenerator.GetBytes(32);
        TpmSigner? newSigner = null;
        var saved = false;
        try
        {
            var hello = await WindowsHello.CreateAsync(AppIdentity.HelloKeyName);
            var publicKey = WindowsHello.PublicKey(hello);
            var challenge = RandomNumberGenerator.GetBytes(32);
            var signature = await WindowsHello.SignAsync(hello, challenge);
            var wrapped = KeysteadFfiMethods.WrapForWindowsHello(secret, signature, challenge, publicKey);
            CryptographicOperations.ZeroMemory(signature);

            Show(doing);
            newSigner = TpmSigner.Create(signInKey);
            var keySigner = newSigner;
            var opened = await Task.Run(() => enroll(secret, deviceId, keySigner));
            store.Save(new DeviceStore.Device(
                deviceId, signInKey, AppIdentity.HelloKeyName, challenge, publicKey,
                JsonNode.Parse(wrapped)!.AsObject()));
            saved = true;
            await OpenedAsync(opened, keySigner);
        }
        catch (Exception error) when (saved)
        {
            // Set up, but showing it failed: it's this PC's account now, to unlock.
            Message = Describe(error);
            CloseVault();
            Phase = Phase.Locked;
        }
        catch (Exception error)
        {
            Message = error is WindowsHello.Refused { Cancelled: true } ? null : Describe(error);
            Phase = before;
            newSigner?.Dispose();
            TpmSigner.Delete(signInKey);
            store.ForgetAccount();
            await WindowsHello.DeleteAsync(AppIdentity.HelloKeyName);
        }
        finally
        {
            CryptographicOperations.ZeroMemory(secret);
        }
    }

    // MARK: Locking

    /// Unlocks with Windows Hello, which asks, then opens the vault from this PC's copy and
    /// syncs behind it.
    public async Task UnlockAsync()
    {
        if (Phase != Phase.Locked)
        {
            return;
        }
        Message = null;
        byte[]? secret = null;
        try
        {
            var device = store.Load();
            var hello = await WindowsHello.OpenAsync(device.HelloKey);
            var publicKey = hello is null ? null : WindowsHello.PublicKey(hello);
            if (hello is null || publicKey is null || !publicKey.AsSpan().SequenceEqual(device.HelloPublicKey))
            {
                Message = "Windows Hello no longer has Keystead's key, as after its PIN was reset. "
                    + "Remove Keystead from this PC, then add this PC to your account again.";
                return;
            }
            var signature = await WindowsHello.SignAsync(hello, device.Challenge);
            Show("Unlocking…");
            secret = KeysteadFfiMethods.UnwrapForWindowsHello(
                device.AccountSecret.ToJsonString(), signature, device.Challenge, publicKey);
            CryptographicOperations.ZeroMemory(signature);
            var keySigner = TpmSigner.Open(device.SignInKey);
            var key = secret;
            var opened = await Task.Run(() => Vault.Open(store.ProfilePath, key, keySigner));
            await OpenedAsync(opened, keySigner);
        }
        catch (Exception error)
        {
            Message = error is WindowsHello.Refused { Cancelled: true } ? null : Describe(error);
            CloseVault();
            Phase = Phase.Locked;
        }
        finally
        {
            if (secret is not null)
            {
                CryptographicOperations.ZeroMemory(secret);
            }
        }
    }

    /// Drops the unlocked vault; its keys are freed with it.
    public void Lock()
    {
        if (Phase != Phase.Unlocked)
        {
            return;
        }
        CloseVault();
        Message = null;
        Phase = Phase.Locked;
    }

    private void CloseVault()
    {
        ForgetLogins();
        vault?.Dispose();
        vault = null;
        signer?.Dispose();
        signer = null;
        Me = null;
    }

    private async Task OpenedAsync(Vault opened, TpmSigner keySigner)
    {
        vault = opened;
        signer = keySigner;
        StartLogins(new VaultSource(opened));
        Me = await Task.Run(opened.Identity);
        await ReloadAsync();
        Phase = Phase.Unlocked;
        await SyncAsync();
    }

    // MARK: Unlocked

    /// Fetches what changed on the server, then shows the logins again.
    public async Task SyncAsync()
    {
        if (vault is not { } open)
        {
            return;
        }
        SyncStatus = "Syncing…";
        try
        {
            await Task.Run(open.Sync);
            if (vault == open)
            {
                Me = await Task.Run(open.Identity);
                await ReloadAsync();
                lastSynced = DateTime.Now;
                SyncStatus = $"Synced at {lastSynced:t}";
            }
        }
        catch (Exception error)
        {
            if (vault == open)
            {
                // Tried, so not again as soon as the window comes back to the front.
                lastSynced = DateTime.Now;
                SyncStatus = "Not synced";
                Message = $"Couldn't sync ({Describe(error)}). Showing the copy on this PC.";
            }
        }
    }

    /// Removes Keystead's account from this PC: tells the server to forget this device,
    /// then deletes the profile, the device file and both keys. Coming back means adding
    /// this PC again, or the Recovery Kit.
    public async Task RemoveFromThisPCAsync()
    {
        if (vault is not { } open)
        {
            return;
        }
        Show("Removing…");
        string? notTold;
        try
        {
            notTold = await Task.Run(open.SignOut);
        }
        catch (Exception error)
        {
            notTold = Describe(error);
        }
        var device = store.Load();
        ForgetLogins();
        vault = null;
        open.Dispose();
        signer?.Dispose();
        signer = null;
        TpmSigner.Delete(device.SignInKey);
        await WindowsHello.DeleteAsync(device.HelloKey);
        store.ForgetAccount();
        Me = null;
        Message = notTold is null
            ? null
            : $"Removed, but the server couldn't be told ({notTold}). This PC stays in your device list until you remove it from another device.";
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

    public static string Describe(Exception error) => error switch
    {
        CoreException.Failed failed => failed.message,
        CoreException.InvalidInput invalid => invalid.message,
        CoreException.WrongPassphrase wrong => wrong.message,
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

    private void Notify(string name) => PropertyChanged?.Invoke(this, new PropertyChangedEventArgs(name));
}
