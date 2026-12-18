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
                UnlocksWithPassword = device.HasPassword;
                UnlocksWithHello = device.HasHello;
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
        try
        {
            HelloAvailable = await WindowsHello.IsAvailableAsync();
        }
        catch (Exception)
        {
            HelloAvailable = false;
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
    /// the choice is made.
    public async Task ChooseUnlockAsync(string actionName, Func<Task> action)
    {
        Message = null;
        if (!TpmSigner.IsAvailable())
        {
            Message = "This PC has no TPM that Windows can keep keys in, which Keystead needs.";
            return;
        }
        await CheckHelloAsync();
        unlockForm = Phase;
        unlockAction = action;
        UnlockActionName = actionName;
        Phase = Phase.ChooseUnlock;
    }

    /// Sets up as chosen: `password` null for Windows Hello alone. If setting up stops, the
    /// form it came from shows why.
    public async Task FinishChoosingUnlockAsync(string? password)
    {
        if (unlockAction is not { } action)
        {
            return;
        }
        if (password is null && !HelloAvailable)
        {
            return;
        }
        setupPassword = password;
        try
        {
            await action();
        }
        finally
        {
            setupPassword = null;
            if (Phase == Phase.ChooseUnlock)
            {
                Phase = unlockForm;
            }
        }
    }

    /// Back to the setup form, as it was.
    public void LeaveUnlockChoice()
    {
        Message = null;
        Phase = unlockForm;
    }

    // MARK: Making this PC's keys

    /// Makes what unlocks this PC and wraps `secret` for it, and `newSecret`, while a change
    /// of the Recovery Kit waits: Windows Hello's key, which asks twice, where it's set up,
    /// and the Keystead password's, if `password` is given. Returns what `device.json` keeps.
    /// If one can't be made, neither is kept.
    private async Task<DeviceStore.Device> MakeUnlockKeysAsync(
        string deviceId, string signInKey, byte[] secret, string? password)
    {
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
    private Task<(byte[] Secret, byte[]? NewSecret)> OpenWithPasswordAsync(DeviceStore.Device device, string password) =>
        WithPasswordSignatureAsync(device, password, (signature, publicKey) =>
        {
            var secret = KeysteadFfiMethods.UnwrapForWindowsPassword(
                device.PasswordSecret!.ToJsonString(), signature, device.Challenge, publicKey);
            var next = device.NewPasswordSecret is { } waiting
                ? KeysteadFfiMethods.UnwrapForWindowsPassword(waiting.ToJsonString(), signature, device.Challenge, publicKey)
                : null;
            return (secret, next);
        });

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
        var wait = passwordWaitUntil - DateTime.UtcNow;
        if (wait > TimeSpan.Zero)
        {
            throw new TpmPasswordKey.Refused(TooManyMisses(wait, device.HasHello));
        }
        try
        {
            var result = await Task.Run(() =>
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
        if (Phase != Phase.Unlocked || password.Length < MinimumPassword)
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
