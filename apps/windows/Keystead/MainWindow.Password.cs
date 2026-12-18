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
        foreach (var box in new[] { ChoicePassword, ChoiceAgain, NewPassword, NewPasswordAgain })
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
        UnlockChoicePage.Visibility = Visible(model.Phase == Phase.ChooseUnlock);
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
        UnlockWaysText.Text = (model.UnlocksWithHello, model.UnlocksWithPassword) switch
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
        AddHelloButton.Visibility = Visible(model.UnlocksWithPassword && !model.UnlocksWithHello);
        if (model.Phase != Phase.Unlocked && SetPasswordOverlay.Visibility == Visibility.Visible)
        {
            CloseSetPassword();
        }
    }

    private static string Lowered(string text) =>
        text.StartsWith("Your ", StringComparison.Ordinal) ? "your " + text[5..] : text;

    // MARK: Choosing how to unlock while setting up

    /// The choice page as it opens: Windows Hello, unless it isn't set up here.
    private void OpenUnlockChoice()
    {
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
        var password = ChoosePassword.IsChecked == true;
        ChoicePasswordFields.Visibility = Visible(password);
        var (choiceOk, choiceFoot, choiceWarns) = PasswordCheck(
            ChoicePassword.Value, ChoiceAgain.Value, model.HelloAvailable);
        UnlockChoiceButton.IsEnabled = !password || choiceOk;
        UnlockChoiceFoot.Text = password
            ? choiceFoot
            : "Windows Hello can't be used over Remote Desktop. A Keystead password only you know unlocks Keystead "
                + "there; you can also choose one later on your account page.";
        UnlockChoiceFoot.SetResourceReference(ForegroundProperty,
            choiceWarns ? "SystemFillColorCautionBrush" : "TextFillColorSecondaryBrush");

        var (setOk, setFoot, setWarns) = PasswordCheck(NewPassword.Value, NewPasswordAgain.Value, model.UnlocksWithHello);
        SetPasswordButton.IsEnabled = setOk && SetPasswordBar.Visibility != Visibility.Visible;
        SetPasswordFoot.Text = setFoot;
        SetPasswordFoot.SetResourceReference(ForegroundProperty,
            setWarns ? "SystemFillColorCautionBrush" : "TextFillColorSecondaryBrush");
    }

    /// Whether a new password and its repeat will do, and what to say under them.
    private static (bool Ok, string Foot, bool Warns) PasswordCheck(string password, string again, bool hello)
    {
        if (again.Length > 0 && password != again)
        {
            return (false, "The passwords don't match.", true);
        }
        var ok = password.Length >= AppModel.MinimumPassword && password == again;
        return (ok, hello
            ? "Windows Hello unlocks Keystead at the PC, and this password where Windows Hello can't be used, as over "
                + "Remote Desktop. Forgot it? Windows Hello still unlocks Keystead, and your Recovery Kit brings your "
                + "account back."
            : "Only this password will unlock Keystead on this PC. Forgot it? Your Recovery Kit brings your account back.",
            false);
    }

    private void UnlockChoiceBackClicked(object sender, RoutedEventArgs e)
    {
        ChoicePassword.Value = ChoiceAgain.Value = "";
        model.LeaveUnlockChoice();
    }

    private async void UnlockChoiceClicked(object sender, RoutedEventArgs e)
    {
        if (!UnlockChoiceButton.IsEnabled)
        {
            return;
        }
        var password = ChoosePassword.IsChecked == true ? ChoicePassword.Value : null;
        ChoicePassword.Value = ChoiceAgain.Value = "";
        await model.FinishChoosingUnlockAsync(password);
    }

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
