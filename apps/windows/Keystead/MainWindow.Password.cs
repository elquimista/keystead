using System.ComponentModel;
using System.Windows;
using System.Windows.Input;
using System.Windows.Threading;

namespace Keystead;

/// How this PC unlocks, in the window: choosing it after each setup form, the lock screen's
/// field, the dialog asking for the Keystead password, the one setting it, and the account
/// page's Security row. The logic is `AppModel`'s (AppModel.Password.cs).
public partial class MainWindow
{
    private void StartPasswordPieces()
    {
        LockUnlock.Model = model;
        foreach (var box in new[] { ChoicePassword, ChoiceAgain, AlonePassword, AloneAgain, NewPassword, NewPasswordAgain })
        {
            DependencyPropertyDescriptor.FromProperty(SecretBox.ValueProperty, typeof(SecretBox))
                .AddValueChanged(box, (_, _) => ShowPasswordForms());
        }
        DependencyPropertyDescriptor.FromProperty(SecretBox.ValueProperty, typeof(SecretBox))
            .AddValueChanged(PasswordAsked, (_, _) => PasswordOkButton.IsEnabled = PasswordAsked.Value.Length > 0
                && !model.CheckingPassword);
    }

    /// What `Update` shows of it.
    private void ShowPassword()
    {
        LockUnlock.Refresh();
        UnlockChoiceScroll.Visibility = UnlockChoicePage.Visibility = Visible(model.Phase == Phase.ChooseUnlock);
        UnlockChoiceButton.Content = model.UnlockActionName;

        // The dialog asking for the password, while something waits on it.
        var asking = model.PasswordReason is not null;
        if (asking && PasswordOverlay.Visibility != Visibility.Visible)
        {
            PasswordAsked.Value = "";
            PasswordAsked.Shown = false;
            PasswordOverlay.Visibility = Visibility.Visible;
            Dispatcher.BeginInvoke(DispatcherPriority.Input, () => PasswordAsked.Focus());
        }
        else if (!asking && PasswordOverlay.Visibility == Visibility.Visible)
        {
            PasswordAsked.Value = "";
            PasswordOverlay.Visibility = Visibility.Collapsed;
        }
        if (asking)
        {
            PasswordWhy.Text = $"{AppIdentity.Name} needs it to {model.PasswordReason}.";
            PasswordHelloButton.Visibility = Visible(model.PasswordOffersHello);
            var problem = model.PasswordProblem;
            if (problem is not null && problem != PasswordAskedProblem.Text)
            {
                // A wrong password goes, for the next try, as the Mac's prompt clears it.
                PasswordAsked.Value = "";
                Dispatcher.BeginInvoke(DispatcherPriority.Input, () => PasswordAsked.Focus());
            }
            PasswordAskedProblem.Text = problem ?? "";
            PasswordAskedProblem.Visibility = Visible(problem is not null);
            PasswordAsked.IsEnabled = !model.CheckingPassword;
            PasswordOkButton.IsEnabled = !model.CheckingPassword && PasswordAsked.Value.Length > 0;
        }

        // The account page's row.
        UnlockWaysTitle.Text = $"Unlock with {Lowered(model.UnlockWays)}";
        // Windows Hello's face, or a key for the password alone, as Settings' sign-in options.
        UnlockWaysGlyph.Text = model.UnlocksWithHello ? "" : "";
        UnlockWaysText.Text = model.WithoutTpm
            ? "This PC was set up without a TPM, so only this password protects its keys, and Windows Hello can't unlock "
                + "Keystead. To use a TPM instead, sign out here and add this PC again once it has one."
            : (model.UnlocksWithHello, model.UnlocksWithPassword) switch
        {
            (true, true) => "Windows Hello unlocks Keystead at the PC, and your Keystead password where Windows Hello "
                + "can't be used, as over Remote Desktop. Exporting, showing your Recovery Kit and the other approvals "
                + "ask the same way.",
            (false, true) => "Your Keystead password unlocks Keystead, and exporting, showing your Recovery Kit and "
                + "the other approvals ask for it. Set up Windows Hello, then choose Use Windows Hello too, to use it as well.",
            _ => "Windows Hello can't be used over Remote Desktop. A Keystead password only you know unlocks Keystead "
                + "there, and Windows Hello still does at the PC.",
        };
        UsePasswordButton.Visibility = Visible(!model.UnlocksWithPassword);
        ChangePasswordButton.Visibility = Visible(model.UnlocksWithPassword);
        HelloOnlyButton.Visibility = Visible(model.UnlocksWithPassword && model.UnlocksWithHello);
        AddHelloButton.Visibility = Visible(model.UnlocksWithPassword && !model.UnlocksWithHello && !model.WithoutTpm);
        if (model.Phase != Phase.Unlocked && SetPasswordOverlay.Visibility == Visibility.Visible)
        {
            CloseSetPassword();
        }
    }

    private static string Lowered(string text) =>
        text.StartsWith("Your ", StringComparison.Ordinal) ? "your " + text[5..] : text;

    // MARK: Choosing how to unlock while setting up

    /// The choice page as it opens: Windows Hello, unless it isn't set up here; or on a PC
    /// without a TPM, what to do about it.
    private void OpenUnlockChoice()
    {
        ShowTpm();
        AlonePassword.Value = AloneAgain.Value = "";
        AlonePassword.Shown = AloneAgain.Shown = false;
        if (model.Tpm != TpmState.Ready)
        {
            ShowPasswordForms();
            return;
        }
        var hello = model.HelloAvailable;
        ChooseHello.Visibility = Visible(hello);
        ChoosePassword.Content = hello ? "Windows Hello or a Keystead password" : "A Keystead password";
        ChooseHello.IsChecked = hello;
        ChoosePassword.IsChecked = !hello;
        ChoicePassword.Value = "";
        ChoiceAgain.Value = "";
        ChoicePassword.Shown = ChoiceAgain.Shown = false;
        UnlockChoiceNote.Text = hello
            ? "Windows Hello asks twice as Keystead sets up: to make its key on this PC, then to use it."
            : "Windows Hello isn't set up for you on this PC, or can't be used here, as over Remote Desktop, so a "
                + "Keystead password unlocks Keystead. Its key stays in this PC's TPM, which checks the password.";
        ShowPasswordForms();
    }

    /// The choice page's pieces for a PC with a TPM, or for one without.
    private void ShowTpm()
    {
        var ready = model.Tpm == TpmState.Ready;
        UnlockChoiceTitle.Text = ready ? "Choose how to unlock Keystead" : TpmStatus.Title(model.Tpm);
        NoTpmPanel.Visibility = CheckTpmButton.Visibility = Visible(!ready);
        UnlockChoiceCard.Visibility = Visible(ready);
        UnlockChoicePage.Width = ready ? 460 : 540;
        if (ready)
        {
            UnlockChoiceButton.Visibility = UnlockChoiceFoot.Visibility = Visibility.Visible;
            return;
        }
        UnlockChoiceNote.Text = TpmStatus.Help(model.Tpm);
        var taken = model.CanGoWithoutTpm;
        WithoutTpmTitle.Text = taken ? "Or go on without it" : "Without a TPM";
        WithoutTpmText.Text = model.WithoutTpmAnswer switch
        {
            AppModel.WithoutTpmSay.Taken => "A Keystead password alone then protects this PC's keys, without Windows "
                + "Hello. Someone who copies this PC's disk could try passwords for as long as they like, so choose a "
                + "long one."
                + (model.SettingUpNewTeam ? " Your team can then use other PCs without a TPM too, until you say "
                    + "otherwise on your account page." : ""),
            AppModel.WithoutTpmSay.OwnerOnly => "Your team doesn't take PCs without a TPM, but as its owner, you can "
                + "recover here with a Keystead password alone. Someone who copies this PC's disk could try passwords "
                + "for as long as they like, so choose a long one.",
            AppModel.WithoutTpmSay.NotTaken => "Your team doesn't take PCs without a TPM. Its owner can allow them: "
                + "on a PC on their account page, under Devices, and on a Mac on their own page in People. Then choose "
                + "Check again.",
            AppModel.WithoutTpmSay.ServerTooOld => "Your team's server doesn't know PCs without a TPM yet. Whoever runs "
                + "it can update it to Keystead 0.55.0 or later. Then choose Check again.",
            _ => "Keystead couldn't ask the server whether your team takes PCs without one"
                + (model.WithoutTpmProblem is { } problem ? $" ({problem})" : "") + ". Choose Check again to try once more.",
        };
        WithoutTpmFields.Visibility = Visible(taken);
        UnlockChoiceButton.Visibility = UnlockChoiceFoot.Visibility = Visible(taken);
    }

    private async void CheckTpmClicked(object sender, RoutedEventArgs e)
    {
        CheckTpmButton.IsEnabled = false;
        CheckTpmRing.Visibility = Visibility.Visible;
        await model.CheckTpmAsync();
        CheckTpmRing.Visibility = Visibility.Collapsed;
        CheckTpmButton.IsEnabled = true;
        if (model.Phase != Phase.ChooseUnlock)
        {
            return;
        }
        if (model.Tpm == TpmState.Ready)
        {
            OpenUnlockChoice();
        }
        else
        {
            ShowTpm();
            ShowPasswordForms();
        }
        // The button lost the keyboard while it checked; unless they've gone on to type.
        if (!NoTpmPanel.IsKeyboardFocusWithin)
        {
            FocusFirstField();
        }
    }

    private void TpmHelpClicked(object sender, RoutedEventArgs e) => model.OpenTpmHelp();

    private void SuggestAloneClicked(object sender, RoutedEventArgs e) => Suggest(AlonePassword, AloneAgain);

    private void SuggestPasswordClicked(object sender, RoutedEventArgs e) => Suggest(NewPassword, NewPasswordAgain);

    /// Fills in five random words, shown, since they have to be remembered.
    private static void Suggest(SecretBox password, SecretBox again)
    {
        password.Value = again.Value = Core.KeysteadFfiMethods.SuggestDevicePassword();
        password.Shown = again.Shown = true;
    }

    private void UnlockChoiceChanged(object sender, RoutedEventArgs e)
    {
        ShowPasswordForms();
        if (ReferenceEquals(sender, ChoosePassword) && IsLoaded)
        {
            // Typing comes next: once the fields are there.
            Dispatcher.BeginInvoke(DispatcherPriority.Input, () => ChoicePassword.Focus());
        }
    }

    /// The password forms' fields, what's said under them, and whether their button goes.
    private void ShowPasswordForms()
    {
        if (ChoosePassword is null || SetPasswordFoot is null)
        {
            return;
        }
        var alone = model.Tpm != TpmState.Ready;
        var password = alone || ChoosePassword.IsChecked == true;
        ChoicePasswordFields.Visibility = Visible(password);
        var (choiceOk, choiceFoot, choiceWarns) = alone
            ? PasswordCheck(AlonePassword.Value, AloneAgain.Value, hello: false, alone: true)
            : PasswordCheck(ChoicePassword.Value, ChoiceAgain.Value, model.HelloAvailable, alone: false);
        UnlockChoiceButton.IsEnabled = !password || choiceOk;
        UnlockChoiceFoot.Text = password
            ? choiceFoot
            : "Windows Hello can't be used over Remote Desktop. A Keystead password only you know unlocks Keystead "
                + "there; you can also choose one later on your account page.";
        UnlockChoiceFoot.SetResourceReference(ForegroundProperty,
            choiceWarns ? "SystemFillColorCautionBrush" : "TextFillColorSecondaryBrush");

        var (setOk, setFoot, setWarns) = PasswordCheck(
            NewPassword.Value, NewPasswordAgain.Value, model.UnlocksWithHello, model.WithoutTpm);
        SetPasswordButton.IsEnabled = setOk && SetPasswordBar.Visibility != Visibility.Visible;
        SetPasswordFoot.Text = setFoot;
        SetPasswordFoot.SetResourceReference(ForegroundProperty,
            setWarns ? "SystemFillColorCautionBrush" : "TextFillColorSecondaryBrush");
    }

    /// Whether a new password and its repeat will do, and what to say under them.
    private static (bool Ok, string Foot, bool Warns) PasswordCheck(string password, string again, bool hello, bool alone)
    {
        // Without a TPM the password has to be a strong one: why it isn't, once it's typed.
        var weak = AppModel.PasswordTooWeak(password, alone);
        if (alone && weak is not null && (password.Length >= AppModel.MinimumPasswordAlone || again.Length > 0))
        {
            return (false, weak, true);
        }
        if (again.Length > 0 && password != again)
        {
            return (false, "The passwords don't match.", true);
        }
        var ok = weak is null && password == again;
        return (ok, hello
            ? "Windows Hello unlocks Keystead at the PC, and this password where Windows Hello can't be used, as over "
                + "Remote Desktop. Forgot it? Windows Hello still unlocks Keystead, and your Recovery Kit brings your "
                + "account back."
            : "Only this password will unlock Keystead on this PC. Forgot it? Your Recovery Kit brings your account back.",
            false);
    }

    private async void UnlockChoiceClicked(object sender, RoutedEventArgs e)
    {
        if (!UnlockChoiceButton.IsEnabled)
        {
            return;
        }
        var password = model.Tpm != TpmState.Ready ? AlonePassword.Value
            : ChoosePassword.IsChecked == true ? ChoicePassword.Value : null;
        ForgetChoicePasswords();
        await model.FinishChoosingUnlockAsync(password);
    }

    private void ForgetChoicePasswords() =>
        ChoicePassword.Value = ChoiceAgain.Value = AlonePassword.Value = AloneAgain.Value = "";

    // MARK: The dialog asking for the password

    private void PasswordOkClicked(object sender, RoutedEventArgs e) => model.AnswerPassword(PasswordAsked.Value);

    private void PasswordHelloClicked(object sender, RoutedEventArgs e) => model.AnswerWithHello();

    private void PasswordCancelClicked(object sender, RoutedEventArgs e) => model.CancelPassword();

    private void PasswordFieldKeyDown(object sender, KeyEventArgs e)
    {
        if (e.Key == Key.Enter)
        {
            model.AnswerPassword(PasswordAsked.Value);
            e.Handled = true;
        }
    }

    // MARK: Setting it

    private void UsePasswordClicked(object sender, RoutedEventArgs e) => OpenSetPassword();

#if DEBUG
    /// The choice page with the password chosen and typed, for snapshots.
    internal void ChoosePasswordForSnapshot()
    {
        if (model.Tpm != TpmState.Ready)
        {
            AlonePassword.Value = AloneAgain.Value = "a made-up password that is long";
            return;
        }
        ChoosePassword.IsChecked = true;
        ChoicePassword.Value = ChoiceAgain.Value = "a made-up password";
    }
#endif

    internal void OpenSetPassword()
    {
        var changing = model.UnlocksWithPassword;
        SetPasswordTitle.Text = changing ? "Change your Keystead password" : "Unlock with a Keystead password";
        SetPasswordText.Text = changing
            ? model.UnlocksWithHello
                ? "Keystead asks for this one where Windows Hello can't be used, as over Remote Desktop."
                : "Keystead asks for this one to unlock, and for approvals."
            : "Keystead asks for it where Windows Hello can't be used, as over Remote Desktop. Windows Hello still "
                + "unlocks it at the PC.";
        SetPasswordButton.Content = changing ? "Change password" : "Use password";
        NewPassword.Placeholder = $"Password, at least {(model.WithoutTpm ? AppModel.MinimumPasswordAlone : AppModel.MinimumPassword)} characters";
        SuggestPasswordButton.Visibility = Visible(model.WithoutTpm);
        NewPassword.Value = NewPasswordAgain.Value = "";
        NewPassword.Shown = NewPasswordAgain.Shown = false;
        SetPasswordBar.Visibility = Visibility.Collapsed;
        SetPasswordOverlay.Visibility = Visibility.Visible;
        ShowPasswordForms();
        Dispatcher.BeginInvoke(DispatcherPriority.Input, () => NewPassword.Focus());
    }

    private async void SetPasswordClicked(object sender, RoutedEventArgs e)
    {
        if (!SetPasswordButton.IsEnabled)
        {
            return;
        }
        SetPasswordBar.Visibility = Visibility.Visible;
        ShowPasswordForms();
        var done = await model.SetPasswordAsync(NewPassword.Value);
        SetPasswordBar.Visibility = Visibility.Collapsed;
        if (done)
        {
            CloseSetPassword();
        }
        else
        {
            ShowPasswordForms();
        }
    }

    private void SetPasswordCancelClicked(object sender, RoutedEventArgs e) => CloseSetPassword();

    private void CloseSetPassword()
    {
        NewPassword.Value = NewPasswordAgain.Value = "";
        SetPasswordOverlay.Visibility = Visibility.Collapsed;
    }

    private void SetPasswordFieldKeyDown(object sender, KeyEventArgs e)
    {
        if (e.Key == Key.Enter)
        {
            SetPasswordClicked(sender, e);
            e.Handled = true;
        }
    }

    private async void HelloOnlyClicked(object sender, RoutedEventArgs e)
    {
        var answer = await AskAsync("Unlock with Windows Hello only?",
            "Your Keystead password stops unlocking Keystead on this PC, and its key is deleted from the TPM. Over "
                + "Remote Desktop, Keystead can't be unlocked then.",
            ["Use Windows Hello only", "Cancel"]);
        if (answer == 0)
        {
            await model.StopPasswordAsync();
        }
    }

    private async void AddHelloClicked(object sender, RoutedEventArgs e) => await model.AddHelloAsync();

    /// The password dialogs' keys, in front of any other dialog: Escape cancels. False when
    /// neither shows.
    private bool PasswordKeyPressed(KeyEventArgs e)
    {
        if (PasswordOverlay.Visibility == Visibility.Visible)
        {
            if (e.Key == Key.Escape)
            {
                model.CancelPassword();
                e.Handled = true;
            }
            return true;
        }
        if (SetPasswordOverlay.Visibility == Visibility.Visible)
        {
            if (e.Key == Key.Escape && SetPasswordBar.Visibility != Visibility.Visible)
            {
                CloseSetPassword();
                e.Handled = true;
            }
            return true;
        }
        return false;
    }
}
