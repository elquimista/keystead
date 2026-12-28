using System.Diagnostics;
using System.Security.Cryptography;
using System.Text.Json.Nodes;
using Keystead.Core;

namespace Keystead;

/// Unlocking with a Keystead password (0.44.0 and later), as the Mac's Settings › Security ›
/// Use a Keystead Password: for Remote Desktop, where Windows Hello can't be used, and for
/// PCs without Windows Hello. The account secret is wrapped for a TPM key the TPM uses only
/// with that password, beside Windows Hello's wrapping or in its place (docs/format.md). The
/// lock screen asks for it, with Use Windows Hello beside it; what else needs the account
/// secret asks in a dialog. Forgot it? Windows Hello still unlocks, and the Recovery Kit
/// brings the account back.
internal sealed partial class AppModel
{
    /// The shortest Keystead password, as the Mac's.
    public const int MinimumPassword = 8;
    /// Without a TPM to stop guessing, as the core asks (`MIN_PASSWORD`).
    public const int MinimumPasswordAlone = 15;

    /// Why `password` won't do, for under its field, or null if it will. Without a TPM it has
    /// to hold on its own, however long someone with a copy of the disk guesses.
    public static string? PasswordTooWeak(string password, bool withoutTpm) =>
        withoutTpm ? KeysteadFfiMethods.DevicePasswordProblem(password)
        : password.Length < MinimumPassword ? $"Use at least {MinimumPassword} characters."
        : null;

    // MARK: How this PC unlocks

    private bool unlocksWithPassword;
    /// The Keystead password unlocks this PC: the lock screen has its field.
    public bool UnlocksWithPassword
    {
        get => unlocksWithPassword;
        private set => Set(ref unlocksWithPassword, value);
    }

    private bool unlocksWithHello = true;
    /// Windows Hello unlocks this PC: with the Keystead password, Use Windows Hello is offered.
    public bool UnlocksWithHello
    {
        get => unlocksWithHello;
        private set => Set(ref unlocksWithHello, value);
    }

    private bool helloAvailable = true;
    /// Windows Hello is set up for this Windows user here: false over Remote Desktop, and on
    /// PCs without it. Checked as the choice page and the account page show.
    public bool HelloAvailable
    {
        get => helloAvailable;
        private set => Set(ref helloAvailable, value);
    }

    /// What unlocks this PC, as the account page says it.
    public string UnlockWays => (UnlocksWithHello, UnlocksWithPassword) switch
    {
        (true, true) => "Windows Hello or your Keystead password",
        (false, true) => "Your Keystead password",
        _ => "Windows Hello",
    };

    /// What the buttons that need the account secret say they ask for.
    public string ApprovalTip => UnlocksWithPassword ? "Asks for your Keystead password first" : "Windows Hello asks first";

    /// Reads how this PC unlocks from `device.json`.
    private void ReadUnlockWays()
    {
        try
        {
            if (store.IsEnrolled)
            {
                var device = store.Load();
                UnlocksWithPassword = device.HasPassword || device.WithoutTpm;
                UnlocksWithHello = device.HasHello;
                WithoutTpm = device.WithoutTpm;
            }
        }
        catch (Exception)
        {
            // Unlocking says what's wrong with it.
        }
        Notify(nameof(UnlockWays));
        Notify(nameof(ApprovalTip));
    }

    /// Checks whether Windows Hello is set up here now.
    public async Task CheckHelloAsync()
    {
#if DEBUG
        if (pretendsNoHello)
        {
            HelloAvailable = false;
            return;
        }
#endif
        HelloAvailable = await HasHelloAsync();
    }

    private static async Task<bool> HasHelloAsync()
    {
        try
        {
            return await WindowsHello.IsAvailableAsync();
        }
        catch (Exception)
        {
            return false;
        }
    }

#if DEBUG
    /// `--nohello`: as on a PC without Windows Hello, for trying the Keystead password alone.
    internal bool pretendsNoHello;

    /// For snapshots: the choice page's button, as the form it came from names it.
    public void ShowDemoUnlockAction(string name) => UnlockActionName = name;

    /// For snapshots: how this PC unlocks, what's wrong with a password typed, and the
    /// dialog asking for it, without a TPM.
    public void ShowDemoUnlockWays(bool password, bool hello, string? problem, string? asking)
    {
        UnlocksWithPassword = password;
        UnlocksWithHello = hello;
        HelloAvailable = hello;
        Notify(nameof(UnlockWays));
        Notify(nameof(ApprovalTip));
        PasswordOffersHello = hello;
        PasswordReason = asking;
        PasswordProblem = problem;
    }
#endif

    // MARK: Choosing how to unlock while setting up

    private Phase unlockForm;
    private Func<Task>? unlockAction;
    /// The password chosen on the choice page, until this PC's keys are made with it.
    private string? setupPassword;

    private string unlockActionName = "";
    /// The choice page's button: what the setup form it came from does.
    public string UnlockActionName
    {
        get => unlockActionName;
        private set => Set(ref unlockActionName, value);
    }

    /// Goes on from a setup form to choosing how this PC will unlock, as every page that sets
    /// up a Mac continues to Choose How to Unlock: Windows Hello, or a Keystead password with
    /// it, or alone where Windows Hello isn't set up. `action` does what the form does, once
    /// the choice is made. On a PC without a TPM, the page says so and what to do, and whether
    /// the team on `server` takes such PCs; the owner of a new one decides by going on, and
    /// `ownerRecovering` their account can always. `looking` is what's needed for that, if
    /// the form had something of its own to ask meanwhile.
    public async Task ChooseUnlockAsync(string actionName, Func<Task> action, string? server, bool newTeam = false,
        bool ownerRecovering = false, Task<UnlockFacts>? looking = null)
    {
        Message = null;
        var (form, page) = (Phase, SetupPage);
        var facts = await (looking ?? LookUpUnlockAsync(server));
        // Unless they went back meanwhile, even if they've come to the form again.
        if (page != SetupPage)
        {
            return;
        }
        unlockForm = form;
        unlockAction = action;
        UnlockActionName = actionName;
        unlockServer = server;
        unlockNewTeam = newTeam;
        unlockOwnerRecovering = ownerRecovering;
        Take(facts);
        Phase = Phase.ChooseUnlock;
    }

    /// What choosing how to unlock needs to know first: whether Windows Hello is set up, the
    /// TPM, and without one to use, whether the server's team takes such PCs: `Taken` is null
    /// if it's too old to know them, and `Problem` why it couldn't be asked.
    internal sealed record UnlockFacts(bool Hello, TpmState Tpm, bool Asked = false, bool? Taken = null, string? Problem = null);

    private Task<TpmState>? tpmLooked;

    /// Asks Windows for the TPM and Windows Hello as a setup form opens: the first answers can
    /// take a while, and are there by the time the form is filled in.
    private void LookAhead()
    {
        tpmLooked = Task.Run(TpmStatus.Now);
        _ = HasHelloAsync();
    }

    /// Finds all of it out, at once where it can be.
    public async Task<UnlockFacts> LookUpUnlockAsync(string? server)
    {
#if DEBUG
        var hello = pretendsNoHello ? Task.FromResult(false) : HasHelloAsync();
#else
        var hello = HasHelloAsync();
#endif
        var found = await (tpmLooked ?? Task.Run(TpmStatus.Now));
        if (found == TpmState.Ready || server is not { Length: > 0 })
        {
            return new(await hello, found);
        }
        try
        {
            var taken = await Task.Run(() => KeysteadFfiMethods.TakesSoftwareDevices(server));
            return new(await hello, found, Asked: true, taken);
        }
        catch (Exception error)
        {
            return new(await hello, found, Problem: Describe(error));
        }
    }

    private void Take(UnlockFacts facts)
    {
        HelloAvailable = facts.Hello;
        Tpm = facts.Tpm;
        WithoutTpmProblem = facts.Problem;
        WithoutTpmAnswer = !facts.Asked ? WithoutTpmSay.Unknown : facts.Taken switch
        {
            null => WithoutTpmSay.ServerTooOld,
            false when unlockOwnerRecovering => WithoutTpmSay.OwnerOnly,
            false when !unlockNewTeam => WithoutTpmSay.NotTaken,
            _ => WithoutTpmSay.Taken,
        };
        Notify(nameof(WithoutTpmProblem));
    }

    /// Sets up as chosen: `password` null for Windows Hello alone. If setting up stops, the
    /// form it came from shows why.
    public async Task FinishChoosingUnlockAsync(string? password)
    {
        if (unlockAction is not { } action)
        {
            return;
        }
        var withoutTpm = Tpm != TpmState.Ready;
        if (withoutTpm ? password is null || !CanGoWithoutTpm : password is null && !HelloAvailable)
        {
            return;
        }
        setupPassword = password;
        settingUpWithoutTpm = withoutTpm;
        try
        {
            await action();
        }
        finally
        {
            setupPassword = null;
            // Recovering with help makes this PC's keys later, once the owner approves.
            settingUpWithoutTpm = waitingKeys?.Signer is SoftwareSignInKey;
            if (Phase == Phase.ChooseUnlock)
            {
                Phase = unlockForm;
            }
        }
    }

    // MARK: Making this PC's keys

    /// Makes what unlocks this PC and wraps `secret` for it, and `newSecret`, while a change
    /// of the Recovery Kit waits: Windows Hello's key, which asks twice, where it's set up,
    /// and the Keystead password's, if `password` is given. Returns what `device.json` keeps.
    /// If one can't be made, neither is kept.
    private async Task<DeviceStore.Device> MakeUnlockKeysAsync(
        string deviceId, string signInKey, byte[] secret, string? password, SignInKey signer)
    {
        if (signer is SoftwareSignInKey software)
        {
            var withoutTpm = password ?? throw new InvalidOperationException("Choose a Keystead password first.");
            return new DeviceStore.Device(deviceId, "", null, RandomNumberGenerator.GetBytes(32), null, null,
                SoftwareKeys: await Task.Run(() => Wrapped(
                    KeysteadFfiMethods.SealSoftwareKeys(withoutTpm, software.Signer, secret, null))));
        }
        var device = new DeviceStore.Device(deviceId, signInKey, null, RandomNumberGenerator.GetBytes(32), null, null);
        if (password is null || HelloAvailable)
        {
            device = await WithHelloAsync(device, secret, null);
        }
        if (password is not null)
        {
            try
            {
                device = await WithPasswordAsync(device, secret, null, password);
            }
            catch (Exception)
            {
                if (device.HasHello)
                {
                    await WindowsHello.DeleteAsync(AppIdentity.HelloKeyName);
                }
                throw;
            }
        }
        return device;
    }

    /// Wraps the secrets for a new Windows Hello key, which asks twice: to make the key,
    /// then to sign.
    private static async Task<DeviceStore.Device> WithHelloAsync(DeviceStore.Device device, byte[] secret, byte[]? newSecret)
    {
        var hello = await WindowsHello.CreateAsync(AppIdentity.HelloKeyName);
        var publicKey = WindowsHello.PublicKey(hello);
        var signature = await WindowsHello.SignAsync(hello, device.Challenge);
        try
        {
            return device with
            {
                HelloKey = AppIdentity.HelloKeyName,
                HelloPublicKey = publicKey,
                AccountSecret = Wrapped(KeysteadFfiMethods.WrapForWindowsHello(secret, signature, device.Challenge, publicKey)),
                NewAccountSecret = newSecret is null
                    ? null
                    : Wrapped(KeysteadFfiMethods.WrapForWindowsHello(newSecret, signature, device.Challenge, publicKey)),
            };
        }
        finally
        {
            CryptographicOperations.ZeroMemory(signature);
        }
    }

    /// Wraps the secrets for a new TPM key `password` opens, under a name of its own. Making
    /// an RSA key in a TPM can take a few seconds.
    private static async Task<DeviceStore.Device> WithPasswordAsync(
        DeviceStore.Device device, byte[] secret, byte[]? newSecret, string password)
    {
        var name = AppIdentity.PasswordKeyName();
        try
        {
            return await Task.Run(() =>
            {
                using var key = TpmPasswordKey.Create(name, password);
                var publicKey = key.PublicKey();
                var signature = key.Sign(device.Challenge, password);
                try
                {
                    return device with
                    {
                        PasswordKey = name,
                        PasswordPublicKey = publicKey,
                        PasswordSecret = Wrapped(
                            KeysteadFfiMethods.WrapForWindowsPassword(secret, signature, device.Challenge, publicKey)),
                        NewPasswordSecret = newSecret is null
                            ? null
                            : Wrapped(KeysteadFfiMethods.WrapForWindowsPassword(newSecret, signature, device.Challenge, publicKey)),
                    };
                }
                finally
                {
                    CryptographicOperations.ZeroMemory(signature);
                }
            });
        }
        catch (Exception)
        {
            TpmPasswordKey.Delete(name);
            throw;
        }
    }

    // MARK: Without a TPM

    private bool withoutTpm;
    /// This PC was set up without a TPM: the Keystead password alone protects its keys.
    public bool WithoutTpm
    {
        get => withoutTpm;
        private set => Set(ref withoutTpm, value);
    }

    /// What the team says about PCs without a TPM.
    public enum WithoutTpmSay
    {
        /// Not asked, or the server couldn't be: `WithoutTpmProblem` says why.
        Unknown,
        Taken,
        NotTaken,
        /// Not taken, but it's the owner recovering their account, which always is.
        OwnerOnly,
        /// A server older than 0.55.0, which doesn't know them.
        ServerTooOld,
    }

    private TpmState tpm;
    /// The TPM, as the choice page last found it.
    public TpmState Tpm
    {
        get => tpm;
        private set => Set(ref tpm, value);
    }

    private WithoutTpmSay withoutTpmAnswer;
    public WithoutTpmSay WithoutTpmAnswer
    {
        get => withoutTpmAnswer;
        private set => Set(ref withoutTpmAnswer, value);
    }

    public bool CanGoWithoutTpm => WithoutTpmAnswer is WithoutTpmSay.Taken or WithoutTpmSay.OwnerOnly;

    public string? WithoutTpmProblem { get; private set; }

    private string? unlockServer;
    private bool unlockNewTeam;
    private bool unlockOwnerRecovering;
    public bool SettingUpNewTeam => unlockNewTeam;
    /// Setting up now without a TPM, as chosen.
    private bool settingUpWithoutTpm;

    /// Microsoft's page about checking for a TPM and turning it on.
    public void OpenTpmHelp()
    {
        try
        {
            Process.Start(new ProcessStartInfo(TpmStatus.HelpPage) { UseShellExecute = true })?.Dispose();
        }
        catch (Exception error)
        {
            Message = $"Couldn't open the page ({Describe(error)}).";
        }
    }

    /// Looks for the TPM again, and if there's none to use, asks the team's server whether it
    /// takes PCs without one.
    public async Task CheckTpmAsync()
    {
        tpmLooked = null;
        Take(await LookUpUnlockAsync(unlockServer));
    }

#if DEBUG
    /// For snapshots: the choice page as on a PC without a TPM.
    public void ShowDemoTpm(TpmState state, WithoutTpmSay say)
    {
        Tpm = state;
        WithoutTpmAnswer = say;
    }

    /// For snapshots: a PC set up without a TPM.
    public void ShowDemoWithoutTpm()
    {
        ShowDemoUnlockWays(password: true, hello: false, problem: null, asking: null);
        WithoutTpm = true;
    }
#endif

    private bool? takesSoftwareDevices;
    /// Whether the team takes devices without a security chip, for its owner to decide; null
    /// for anyone else, and on a server older than 0.55.0.
    public bool? TakesSoftwareDevices
    {
        get => takesSoftwareDevices;
        private set => Set(ref takesSoftwareDevices, value);
    }

    /// Everyone with such a device, by id, for the owner.
    private HashSet<long> peopleWithSoftwareDevices = [];
    public bool HasSoftwareDevice(long userId) => peopleWithSoftwareDevices.Contains(userId);

    /// What the owner's account page and People show of it, as the server last said.
    private void ShowSoftwareDevices(SoftwareDevices? devices)
    {
        peopleWithSoftwareDevices = [.. devices?.People ?? []];
        TakesSoftwareDevices = devices?.Allowed;
    }

    /// Lets the team use devices without a security chip from now on, or no longer (owner
    /// only). Those added already stay.
    public async Task TakeSoftwareDevicesAsync(bool allowed)
    {
        if (source is not { } from)
        {
            return;
        }
        Message = null;
        try
        {
            await Task.Run(() => from.TakeSoftwareDevices(allowed));
            TakesSoftwareDevices = allowed;
        }
        catch (Exception error)
        {
            Message = Describe(error);
            Notify(nameof(TakesSoftwareDevices));
        }
    }

    /// This PC's sign-in key: in the TPM under `name`, or in software without one.
    private SignInKey MakeSignInKey(string name) =>
        settingUpWithoutTpm ? SoftwareSignInKey.Create() : TpmSigner.Create(name);

    /// Deletes a sign-in key from the TPM, if one's there: a PC without one has none.
    private static void DeleteSignInKey(string name)
    {
        if (name.Length > 0 && TpmStatus.Now() == TpmState.Ready)
        {
            TpmSigner.Delete(name);
        }
    }

    /// This PC's keys, opened with the Keystead password alone. Each try takes about a
    /// second, as every guess would, and waits longer after too many wrong ones, as with a
    /// TPM. Throws `TpmPasswordKey.Refused`, with what to say under the field.
    private Task<(byte[] Secret, byte[]? NewSecret, SignInKey Signer)> OpenWithoutTpmAsync(
        DeviceStore.Device device, string password) =>
        TryPasswordAsync(device, () =>
        {
            try
            {
                var opened = KeysteadFfiMethods.OpenSoftwareKeys(device.SoftwareKeys!.ToJsonString(), password);
                return (opened.AccountSecret, opened.NewAccountSecret, (SignInKey)new SoftwareSignInKey(opened.Signer));
            }
            catch (CoreException.WrongPassphrase)
            {
                throw new TpmPasswordKey.WrongPassword();
            }
        });

    /// This PC's keys, opened with `password` and sealed again for `newPassword`, with
    /// `newSecret` in place of any new account secret there.
    private async Task<JsonObject> SealAgainAsync(
        DeviceStore.Device device, string password, string newPassword, byte[]? newSecret)
    {
        var (secret, waiting, key) = await OpenWithoutTpmAsync(device, password);
        try
        {
            using (key)
            {
                var signer = ((SoftwareSignInKey)key).Signer;
                return await Task.Run(() => Wrapped(
                    KeysteadFfiMethods.SealSoftwareKeys(newPassword, signer, secret, newSecret ?? waiting)));
            }
        }
        finally
        {
            Zero(secret);
            Zero(waiting);
        }
    }

    private static JsonObject AfterKitChange(JsonObject keys, bool done) =>
        Wrapped(KeysteadFfiMethods.SoftwareKeysAfterKitChange(keys.ToJsonString(), done));

    private static JsonObject Wrapped(string json) => JsonNode.Parse(json)!.AsObject();

    /// Deletes this PC's unlocking keys: Windows Hello's and the Keystead password's.
    private static async Task DeleteUnlockKeysAsync(DeviceStore.Device device)
    {
        if (device.HelloKey is { } hello)
        {
            await WindowsHello.DeleteAsync(hello);
        }
        if (device.PasswordKey is { } password)
        {
            TpmPasswordKey.Delete(password);
        }
    }

    // MARK: Opening with the password

    /// Wrong passwords in a row, here and in the dialog. From the fifth, each try waits
    /// longer than the last, so the TPM, which counts them for Windows Hello's PIN too, never
    /// gets near refusing.
    private int passwordMisses;
    private DateTime passwordWaitUntil;

    /// The account secret, and its new one while a change of the Recovery Kit waits, from
    /// the Keystead password, which the TPM checks. Throws `TpmPasswordKey.Refused`, with what
    /// to say under the field, if it isn't the one or tries must wait.
    private async Task<(byte[] Secret, byte[]? NewSecret)> OpenWithPasswordAsync(DeviceStore.Device device, string password)
    {
        if (device.WithoutTpm)
        {
            var (opened, waitingSecret, signInKey) = await OpenWithoutTpmAsync(device, password);
            signInKey.Dispose();
            return (opened, waitingSecret);
        }
        return await WithPasswordSignatureAsync(device, password, (signature, publicKey) =>
        {
            var secret = KeysteadFfiMethods.UnwrapForWindowsPassword(
                device.PasswordSecret!.ToJsonString(), signature, device.Challenge, publicKey);
            var next = device.NewPasswordSecret is { } waiting
                ? KeysteadFfiMethods.UnwrapForWindowsPassword(waiting.ToJsonString(), signature, device.Challenge, publicKey)
                : null;
            return (secret, next);
        });
    }

    /// The Keystead password key's signature over the challenge, which the TPM gives only for
    /// `password`, given to `use` with the key's public key, then forgotten. Throws
    /// `TpmPasswordKey.Refused`, with what to say under the field, if it isn't the one or
    /// tries must wait.
    private async Task<T> WithPasswordSignatureAsync<T>(
        DeviceStore.Device device, string password, Func<byte[], byte[], T> use)
    {
        if (device.PasswordKey is not { } name || device.PasswordPublicKey is not { } publicKey)
        {
            throw new InvalidOperationException("This PC doesn't unlock with a Keystead password.");
        }
        return await TryPasswordAsync(device, () =>
            {
                if (!TpmPasswordKey.Exists(name))
                {
                    throw new InvalidOperationException(device.HasHello
                        ? "This PC's TPM no longer has your Keystead password's key, as after the TPM was cleared. "
                            + "Unlock with Windows Hello, then set the password again on your account page."
                        : "This PC's TPM no longer has your Keystead password's key, as after the TPM was cleared. "
                            + "Sign out of Keystead on this PC, then add this PC again from another device, or with your Recovery Kit.");
                }
                using var key = TpmPasswordKey.Open(name);
                if (!key.PublicKey().AsSpan().SequenceEqual(publicKey))
                {
                    throw new InvalidOperationException("The TPM's Keystead password key isn't the one this PC set up.");
                }
                var signature = key.Sign(device.Challenge, password);
                try
                {
                    return use(signature, publicKey);
                }
                finally
                {
                    CryptographicOperations.ZeroMemory(signature);
                }
            });
    }

    /// Tries a password with `attempt`, unless tries must wait: from the fifth wrong one in a
    /// row, each waits longer than the last.
    private async Task<T> TryPasswordAsync<T>(DeviceStore.Device device, Func<T> attempt)
    {
        var wait = passwordWaitUntil - DateTime.UtcNow;
        if (wait > TimeSpan.Zero)
        {
            throw new TpmPasswordKey.Refused(TooManyMisses(wait, device.HasHello));
        }
        try
        {
            var result = await Task.Run(attempt);
            passwordMisses = 0;
            passwordWaitUntil = default;
            return result;
        }
        catch (TpmPasswordKey.WrongPassword)
        {
            passwordMisses++;
            if (passwordMisses >= 5)
            {
                var seconds = Math.Min(30 << Math.Min(passwordMisses - 5, 5), 15 * 60);
                passwordWaitUntil = DateTime.UtcNow + TimeSpan.FromSeconds(seconds);
                throw new TpmPasswordKey.Refused(TooManyMisses(TimeSpan.FromSeconds(seconds), device.HasHello));
            }
            throw;
        }
    }

    private static string TooManyMisses(TimeSpan wait, bool hello)
    {
        var seconds = (int)Math.Ceiling(wait.TotalSeconds);
        var when = seconds <= 90 ? $"{seconds} seconds" : $"{(int)Math.Ceiling(seconds / 60.0)} minutes";
        return $"Too many wrong passwords. Try again in {when}{(hello ? ", or use Windows Hello" : "")}.";
    }

    // MARK: Asking in a dialog

    private string? passwordReason;
    /// Why the password dialog asks, as "show your Recovery Kit"; null while it's closed.
    public string? PasswordReason
    {
        get => passwordReason;
        private set => Set(ref passwordReason, value);
    }

    private bool passwordOffersHello;
    /// The dialog offers Use Windows Hello instead.
    public bool PasswordOffersHello
    {
        get => passwordOffersHello;
        private set => Set(ref passwordOffersHello, value);
    }

    private string? passwordProblem;
    /// What's wrong with the password typed, under its field: on the lock screen, or in the
    /// dialog while it shows.
    public string? PasswordProblem
    {
        get => passwordProblem;
        set => Set(ref passwordProblem, value);
    }

    private bool checkingPassword;
    /// The TPM is checking a password typed.
    public bool CheckingPassword
    {
        get => checkingPassword;
        private set => Set(ref checkingPassword, value);
    }

    private TaskCompletionSource<string?>? passwordAnswer;
    /// What the dialog's Use Windows Hello answers.
    private const string UseHelloAnswer = "\0hello";

    /// The password typed in the dialog, to check.
    public void AnswerPassword(string password)
    {
        if (password.Length > 0)
        {
            passwordAnswer?.TrySetResult(password);
        }
    }

    /// Windows Hello instead, from the dialog.
    public void AnswerWithHello() => passwordAnswer?.TrySetResult(UseHelloAnswer);

    /// The dialog's Cancel.
    public void CancelPassword() => passwordAnswer?.TrySetResult(null);

    /// Asks for the Keystead password in a dialog, as the Mac's PasswordPrompt does, until
    /// `attempt` takes it or it's cancelled: done, with what `attempt` gave, or not done if
    /// cancelled. With `offerHello`, the dialog's Use Windows Hello calls `useHello`.
    private async Task<(bool Done, T Value)> AskPasswordAsync<T>(
        string reason, bool offerHello, Func<string, Task<T>> attempt, Action? useHello = null)
    {
        if (passwordAnswer is not null)
        {
            // Already asking, for something else.
            return (false, default!);
        }
        PasswordProblem = null;
        PasswordOffersHello = offerHello;
        PasswordReason = reason;
        try
        {
            while (true)
            {
                passwordAnswer = new TaskCompletionSource<string?>();
                var typed = await passwordAnswer.Task;
                if (typed is null)
                {
                    return (false, default!);
                }
                if (typed == UseHelloAnswer)
                {
                    useHello?.Invoke();
                    return (false, default!);
                }
                CheckingPassword = true;
                try
                {
                    return (true, await attempt(typed));
                }
                catch (TpmPasswordKey.Refused refused)
                {
                    PasswordProblem = refused.Message;
                }
                finally
                {
                    CheckingPassword = false;
                }
            }
        }
        finally
        {
            passwordAnswer = null;
            PasswordReason = null;
            PasswordProblem = null;
        }
    }

    // MARK: The account page's Security section

    /// Sets the Keystead password this PC unlocks with, or changes it: a new TPM key for it,
    /// wrapping the account secret, after Windows Hello or the current password asks. The
    /// old key goes once the new one is saved. True once done; a message says why not.
    public async Task<bool> SetPasswordAsync(string password)
    {
        if (Phase != Phase.Unlocked || PasswordTooWeak(password, WithoutTpm) is not null)
        {
            return false;
        }
        Message = null;
#if DEBUG
        if (isDemo)
        {
            UnlocksWithPassword = true;
            Notify(nameof(UnlockWays));
            Notify(nameof(ApprovalTip));
            return true;
        }
#endif
        byte[]? secret = null;
        byte[]? newSecret = null;
        try
        {
            var device = store.Load();
            if (device.WithoutTpm)
            {
                var (typed, sealedAgain) = await AskPasswordAsync("change it", offerHello: false,
                    current => SealAgainAsync(device, current, password, null));
                if (typed)
                {
                    store.Save(device with { SoftwareKeys = sealedAgain });
                    Noted("Changed your Keystead password.", secret: false);
                }
                return typed;
            }
            var changing = device.HasPassword;
            if (await OpenSecretsAsync(device, changing ? "change your Keystead password" : "unlock with a Keystead password")
                is not { } secrets)
            {
                return false;
            }
            (secret, newSecret) = secrets;
            var updated = await WithPasswordAsync(device.WithoutPassword(), secret, newSecret, password);
            store.Save(updated);
            if (device.PasswordKey is { } old)
            {
                TpmPasswordKey.Delete(old);
            }
            ReadUnlockWays();
            Noted(changing
                ? "Changed your Keystead password."
                : "Keystead unlocks with your Keystead password now, and Windows Hello still does.", secret: false);
            return true;
        }
        catch (Exception error)
        {
            Message = error is WindowsHello.Refused { Cancelled: true } ? null : Describe(error);
            return false;
        }
        finally
        {
            Zero(secret);
            Zero(newSecret);
        }
    }

    /// Stops unlocking with the Keystead password: Windows Hello alone, as before. Needs no
    /// approval, as it opens nothing.
    public async Task StopPasswordAsync()
    {
        if (Phase != Phase.Unlocked)
        {
            return;
        }
        Message = null;
#if DEBUG
        if (isDemo)
        {
            UnlocksWithPassword = false;
            Notify(nameof(UnlockWays));
            Notify(nameof(ApprovalTip));
            return;
        }
#endif
        try
        {
            var device = store.Load();
            if (!device.HasHello)
            {
                Message = "Windows Hello doesn't unlock Keystead on this PC yet: choose Use Windows Hello too first.";
                return;
            }
            store.Save(device.WithoutPassword());
            if (device.PasswordKey is { } old)
            {
                await Task.Run(() => TpmPasswordKey.Delete(old));
            }
            ReadUnlockWays();
            Noted("Keystead unlocks with Windows Hello alone now.", secret: false);
        }
        catch (Exception error)
        {
            Message = Describe(error);
        }
    }

    /// On a PC set up without Windows Hello: lets Windows Hello unlock too, now that it's
    /// set up. The password asks first, then Windows Hello, twice.
    public async Task AddHelloAsync()
    {
        if (Phase != Phase.Unlocked)
        {
            return;
        }
        Message = null;
        byte[]? secret = null;
        byte[]? newSecret = null;
        try
        {
            await CheckHelloAsync();
            if (!HelloAvailable)
            {
                Message = "Set up Windows Hello first, with a PIN at least: Settings › Accounts › Sign-in options. "
                    + "It can't be used over Remote Desktop.";
                return;
            }
            var device = store.Load();
            if (device.HasHello)
            {
                return;
            }
            if (await OpenSecretsAsync(device, "unlock with Windows Hello too") is not { } secrets)
            {
                return;
            }
            (secret, newSecret) = secrets;
            store.Save(await WithHelloAsync(device, secret, newSecret));
            ReadUnlockWays();
            Noted("Windows Hello unlocks Keystead too now.", secret: false);
        }
        catch (Exception error)
        {
            Message = error is WindowsHello.Refused { Cancelled: true } ? null : Describe(error);
        }
        finally
        {
            Zero(secret);
            Zero(newSecret);
        }
    }

    private static void Zero(byte[]? bytes)
    {
        if (bytes is not null)
        {
            CryptographicOperations.ZeroMemory(bytes);
        }
    }
}
