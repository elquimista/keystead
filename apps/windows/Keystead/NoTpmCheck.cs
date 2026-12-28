#if DEBUG
using System.Diagnostics;
using System.IO;
using System.Text;
using Keystead.Core;

namespace Keystead;

/// With `--notpmcheck <server> <setup code>`, against a throwaway server whose owner's change
/// of the Recovery Kit waits a few seconds: goes through setting up, unlocking, changing the
/// password and the kit, joining and signing out with the app's own model, as the window
/// does, on PCs that act as if they had no TPM. Nothing of it touches the TPM or this build's
/// account: each PC has a folder of its own, deleted at the end. Says what each step did,
/// never a password.
internal static class NoTpmCheck
{
    public static async Task<bool> RunAsync(string server, string setupCode, Action<string> report)
    {
        var failed = false;
        void Check(bool passed, string what)
        {
            failed |= !passed;
            report($"{(passed ? "ok     " : "FAILED ")}{what}");
        }

        var root = Path.Combine(Path.GetTempPath(), "KeysteadNoTpm-" + Guid.NewGuid().ToString("N"));
        var usual = AppIdentity.Folder;
        AppModel On(string pc)
        {
            AppIdentity.Folder = Path.Combine(root, pc);
            var model = new AppModel();
            model.Settings.Saves = false;
            return model;
        }

        var first = KeysteadFfiMethods.SuggestDevicePassword();
        var second = KeysteadFfiMethods.SuggestDevicePassword();
        try
        {
            TpmStatus.Pretended = TpmState.TooOld;
            var alice = On("alice");
            alice.ShowForSnapshot(Phase.NewServer);
            await alice.ChooseUnlockAsync("Set up", () => alice.SetUpAsync(server, setupCode, "Alice"), server, newTeam: true);
            Check(alice is { Phase: Phase.ChooseUnlock, Tpm: TpmState.TooOld, WithoutTpmAnswer: AppModel.WithoutTpmSay.Taken },
                "a new team's owner can go on without a TPM");
            await alice.FinishChoosingUnlockAsync(null);
            Check(alice.Phase == Phase.ChooseUnlock, "Windows Hello alone doesn't set up such a PC");
            await alice.FinishChoosingUnlockAsync("short pass");
            Check(alice.Phase != Phase.Unlocked && alice.Message is not null, "neither does a short password");
            await alice.ChooseUnlockAsync("Set up", () => alice.SetUpAsync(server, setupCode, "Alice"), server, newTeam: true);
            await alice.FinishChoosingUnlockAsync(first);
            Check(alice is { Phase: Phase.Unlocked, WithoutTpm: true, UnlocksWithPassword: true, UnlocksWithHello: false },
                $"a long one sets it up{(alice.Message is { } said ? $" ({said})" : "")}");
            alice.CloseKit();
            await alice.LoadDevicesAsync();
            Check(alice.Devices is [{ Detail: "This PC · No TPM" }], "its device row says there's no TPM");
            Check(alice.TakesSoftwareDevices == true, "the team takes such PCs from then on");

            var kept = await File.ReadAllTextAsync(Path.Combine(root, "alice", "device.json"));
            Check(kept.Contains("software_keys") && !kept.Contains(first) && !kept.Contains("Keystead Dev sign-in key"),
                "device.json holds only the sealed keys");

            alice.Lock();
            await alice.UnlockAsync(second);
            Check(alice.Phase == Phase.Locked && alice.PasswordProblem is not null, $"a wrong password: “{alice.PasswordProblem}”");
            var watch = Stopwatch.StartNew();
            await alice.UnlockAsync(first);
            Check(alice.Phase == Phase.Unlocked, $"the right one unlocks, in {watch.ElapsedMilliseconds} ms");
            await alice.SyncAsync();
            Check(alice.Message is null, $"and syncs{(alice.Message is { } problem ? $" ({problem})" : "")}");

            Check(!await alice.SetPasswordAsync("password password"), "a password easy to guess can't take its place");
            var changing = alice.SetPasswordAsync(second);
            await AnswerAsync(alice, "not the password at all");
            await WaitAsync(() => alice.PasswordProblem is not null);
            Check(!changing.IsCompleted && alice.PasswordProblem is not null, "changing it takes the current one");
            await AnswerAsync(alice, first);
            Check(await changing, "then a new one takes its place");
            alice.Lock();
            await alice.UnlockAsync(first);
            Check(alice.Phase == Phase.Locked, "the old one no longer unlocks");
            await alice.UnlockAsync(second);
            Check(alice.Phase == Phase.Unlocked, "the new one does");

            var oldWords = await KitWordsAsync(alice, second);
            var before = alice.Me?.Fingerprint;
            var starting = alice.StartKitChangeAsync();
            await AnswerAsync(alice, second);
            await starting;
            var newWords = string.Join(' ', alice.Kit?.Words ?? []);
            Check(alice.KitChange is { } change && change.Fingerprint != before && alice.Kit?.Fingerprint == change.Fingerprint
                    && alice.Kit.OwnerFingerprint == change.Fingerprint,
                $"a change of the Recovery Kit starts, its kit with the new fingerprint{(alice.Message is { } why ? $" ({why})" : "")}");
            alice.CloseKit();
            Check(alice.SignOutEndsKitChange is not null, "signing out would say it ends the change");
            // Kits checked as the recover page checks them, before asking how to unlock.
            var lost = On("alice-lost");
            lost.ShowForSnapshot(Phase.Recover);
            async Task RefusedAsync(string kitWords, string because, string what)
            {
                var kit = await lost.CheckRecoveryKitAsync(server, "", kitWords);
                Check(kit is null && lost.Phase == Phase.Recover && lost.Message?.Contains(because) == true,
                    $"{what} is refused at once: “{lost.Message}”");
            }
            await RefusedAsync(newWords, "hasn't taken effect yet", "the new kit, while the change waits,");
            await RefusedAsync(oldWords, "being replaced", "the old kit then");
            // Locked and unlocked while it waits, as anyone would over three days.
            alice.Lock();
            await alice.UnlockAsync(second);
            Check(alice.Phase == Phase.Unlocked, "unlocks while it waits");
            for (var tries = 0; tries < 20 && alice.Me?.Fingerprint == before; tries++)
            {
                await Task.Delay(1000);
                await alice.SyncAsync();
            }
            Check(alice.Me?.Fingerprint != before, "and it's done after the wait, without the password");
            await RefusedAsync(oldWords, "replaced by a newer one", "the old kit from then on");
            alice.Lock();
            await alice.UnlockAsync(second);
            await alice.SyncAsync();
            Check(alice.Phase == Phase.Unlocked && alice.Message is null, "unlocks and syncs with the new keys");
            await alice.LoadDevicesAsync();
            Check(alice.Devices is [{ Detail: "This PC · No TPM" }], "and its device still says there's no TPM");

            // Someone joining, first while the owner doesn't take such PCs.
            await alice.TakeSoftwareDevicesAsync(false);
            Check(alice.TakesSoftwareDevices == false && alice.Message is null, "the owner stops taking such PCs");
            var invite = await alice.InviteAsync("Bob") ?? throw new InvalidOperationException(alice.Message);
            TpmStatus.Pretended = TpmState.Missing;
            var bob = On("bob");
            bob.ShowForSnapshot(Phase.JoinTeam);
            await bob.ChooseUnlockAsync("Join", () => bob.JoinAsync(invite), KeysteadFfiMethods.ServerInLine(invite.Command));
            Check(bob.WithoutTpmAnswer == AppModel.WithoutTpmSay.NotTaken, "someone joining hears the team doesn't take them");
            await bob.FinishChoosingUnlockAsync(first);
            Check(bob.Phase == Phase.ChooseUnlock, "and can't go on");
            await alice.TakeSoftwareDevicesAsync(true);
            await bob.CheckTpmAsync();
            Check(bob.WithoutTpmAnswer == AppModel.WithoutTpmSay.Taken, "until the owner allows it: Check again says so");
            await bob.FinishChoosingUnlockAsync(first);
            Check(bob is { Phase: Phase.Unlocked, WithoutTpm: true },
                $"then they join{(bob.Message is { } joined ? $" ({joined})" : "")}");
            await alice.SyncAsync();
            await alice.ReloadPeopleAsync();
            Check(alice.PeopleRows.FirstOrDefault(row => row.Name == "Bob")?.User is { } user && alice.HasSoftwareDevice(user.UserId),
                "the owner sees they have such a PC");
            Check(bob.TakesSoftwareDevices is null, "the setting is the owner's alone");
            var bobsWords = await KitWordsAsync(bob, first);
            await bob.SignOutAsync();
            Check(bob.Phase == Phase.Welcome && !File.Exists(Path.Combine(root, "bob", "device.json")),
                "signing out forgets the keys");

            // With only the kit's words left, the owner gets back in on such a PC, allowed or not.
            await alice.TakeSoftwareDevicesAsync(false);
            var bobsKit = await lost.CheckRecoveryKitAsync(server, alice.Me?.Fingerprint ?? "", bobsWords);
            await lost.ChooseUnlockAsync("Recover", () => Task.CompletedTask, server, ownerRecovering: bobsKit?.Owner == true);
            Check(bobsKit is { Owner: false } && lost.WithoutTpmAnswer == AppModel.WithoutTpmSay.NotTaken,
                $"a member recovering hears the team doesn't take them{(lost.Message is { } not ? $" ({not})" : "")}");
            var words = await KitWordsAsync(alice, second);
            var again = On("alice-again");
            again.ShowForSnapshot(Phase.Recover);
            var kitIs = await again.CheckRecoveryKitAsync(server, "", words);
            await again.ChooseUnlockAsync("Recover", () => again.RecoverAsync(server, "", words), server,
                ownerRecovering: kitIs?.Owner == true);
            Check(again.WithoutTpmAnswer == AppModel.WithoutTpmSay.OwnerOnly, "the owner recovering hears they can");
            await again.FinishChoosingUnlockAsync(first);
            Check(again is { Phase: Phase.Unlocked, WithoutTpm: true, Me.IsOwner: true },
                $"the owner recovers with their kit{(again.Phase == Phase.Unlocked ? "" : $" ({again.Message})")}");
            await again.LoadDevicesAsync();
            Check(again.TakesSoftwareDevices == false && again.Devices.Count == 2, "and the team's setting stays off");

            // Another such PC, added from this one: its line pasted there, and the code typed here.
            await again.TakeSoftwareDevicesAsync(true);
            var joins = again.StartAddingDeviceAsync();
            await WaitAsync(() => again.AddDeviceLine is not null);
            var line = again.AddDeviceLine ?? throw new InvalidOperationException(again.AddDeviceError);
            var third = On("alice-third");
            third.ShowForSnapshot(Phase.AddThisPc);
            await third.ChooseUnlockAsync("Continue", () => third.AddThisPcAsync(line), KeysteadFfiMethods.ServerInLine(line));
            var adding = third.FinishChoosingUnlockAsync(second);
            await WaitAsync(() => third.JoiningCode is not null);
            var code = third.JoiningCode ?? throw new InvalidOperationException(third.Message);
            Check(third.Phase == Phase.AddingThisPc, "a PC being added shows its code and waits");
            await joins;
            var sending = again.SendAccountAsync(code);
            await AnswerAsync(again, first);
            await sending;
            await adding;
            Check(third is { Phase: Phase.Unlocked, WithoutTpm: true, Me.IsOwner: true },
                $"and has the account once it's typed{(third.Message is { } unadded ? $" ({unadded})" : "")}");
            third.Lock();
            await third.UnlockAsync(second);
            Check(third.Phase == Phase.Unlocked, "unlocking with its own password");

            // Signing out of the device a change was started on ends it, and the others say so.
            var startingThere = third.StartKitChangeAsync();
            await AnswerAsync(third, second);
            await startingThere;
            third.CloseKit();
            await again.SyncAsync();
            Check(again.KitChange is { Here: false } there && again.SignOutEndsKitChange is null
                    && again.RemovingEndsKitChange(there.DeviceId) is not null,
                "a change started on another PC: removing that one would say it ends");
            await third.SignOutAsync();
            await again.SyncAsync();
            Check(again is { KitChange: null, KitChangeEnded: { Why: KitChangeEnd.DeviceGone, Here: false } },
                $"signed out there, this one says so: “{again.KitChangeEndedText}”");
            await again.DismissKitChangeEndedAsync();
            await again.SyncAsync();
            Check(again.KitChangeEnded is null, "until it's dismissed");
            third.Lock();
            again.Lock();
            alice.Lock();
        }
        catch (Exception error)
        {
            Check(false, $"stopped: {error.GetType().Name}: {AppModel.Describe(error)}");
        }
        finally
        {
            AppIdentity.Folder = usual;
            try
            {
                Directory.Delete(root, recursive: true);
            }
            catch (IOException error)
            {
                report($"left {root}: {error.Message}");
            }
        }
        report(failed ? "Some steps FAILED" : "All steps passed");
        return !failed;
    }

    /// The words of `model`'s Recovery Kit, shown with its password and closed again.
    private static async Task<string> KitWordsAsync(AppModel model, string password)
    {
        var showing = model.ShowRecoveryKitAsync();
        await AnswerAsync(model, password);
        await showing;
        var words = string.Join(' ', model.Kit?.Words ?? []);
        model.CloseKit();
        return words;
    }

    /// Types `password` in the dialog, once it asks and nothing is being checked.
    private static async Task AnswerAsync(AppModel model, string password)
    {
        await WaitAsync(() => model.PasswordReason is not null && !model.CheckingPassword);
        model.AnswerPassword(password);
    }

    private static async Task WaitAsync(Func<bool> until)
    {
        for (var tries = 0; tries < 200 && !until(); tries++)
        {
            await Task.Delay(50);
        }
    }
}
#endif
