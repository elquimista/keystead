using System.ComponentModel;
using System.Windows;
using System.Windows.Input;
using Keystead.Core;
using Microsoft.Win32;

namespace Keystead;

public partial class MainWindow : Window
{
    private readonly AppModel model;
    /// The invite pasted on the join page, once it reads as one.
    private Invitation? invite;

    /// `autoUnlock` off keeps Windows Hello from asking as the window opens, for snapshots.
    internal MainWindow(AppModel model, bool autoUnlock = true)
    {
        this.model = model;
        InitializeComponent();
        Title = AppIdentity.Name;
        model.PropertyChanged += ModelChanged;
        Update();
        if (autoUnlock)
        {
            // Asks as soon as the window shows, as the Mac app does on opening.
            Loaded += async (_, _) => await model.UnlockAsync();
            // Locks when you step away: the screen locks or the PC sleeps.
            SystemEvents.SessionSwitch += SessionSwitched;
            SystemEvents.PowerModeChanged += PowerModeChanged;
            Closed += (_, _) =>
            {
                SystemEvents.SessionSwitch -= SessionSwitched;
                SystemEvents.PowerModeChanged -= PowerModeChanged;
            };
        }
    }

    private void SessionSwitched(object? sender, SessionSwitchEventArgs e)
    {
        if (e.Reason == SessionSwitchReason.SessionLock)
        {
            Dispatcher.Invoke(model.Lock);
        }
    }

    private void PowerModeChanged(object? sender, PowerModeChangedEventArgs e)
    {
        if (e.Mode == PowerModes.Suspend)
        {
            Dispatcher.Invoke(model.Lock);
        }
    }

    private void ModelChanged(object? sender, PropertyChangedEventArgs e) => Dispatcher.Invoke(Update);

    /// Shows the page for the model's phase, and what it has to say.
    private void Update()
    {
        WelcomePage.Visibility = Shown(Phase.Welcome);
        JoinPage.Visibility = Shown(Phase.JoinTeam);
        NewServerPage.Visibility = Shown(Phase.NewServer);
        LockedPage.Visibility = Shown(Phase.Locked);
        WorkingPage.Visibility = Shown(Phase.Working);
        UnlockedPage.Visibility = Shown(Phase.Unlocked);
        WorkingStatus.Text = model.Status;
        LockedTitle.Text = $"{AppIdentity.Name} is locked";
        MessageBar.Visibility = string.IsNullOrEmpty(model.Message) ? Visibility.Collapsed : Visibility.Visible;
        MessageText.Text = model.Message ?? "";
        MeName.Text = model.Me?.Name ?? "";
        MeServer.Text = model.Me is { } me
            ? $"{me.Server}{(me.IsOwner ? ", the owner" : "")}. Your fingerprint: {me.Fingerprint}"
            : "";
        LoginList.ItemsSource = model.Logins;
        NoLogins.Visibility = model.Logins.Count == 0 ? Visibility.Visible : Visibility.Collapsed;
    }

    private Visibility Shown(Phase page) => model.Phase == page ? Visibility.Visible : Visibility.Collapsed;

    private void KeyPressed(object sender, KeyEventArgs e)
    {
        if (e.Key == Key.L && Keyboard.Modifiers == ModifierKeys.Control)
        {
            model.Lock();
            e.Handled = true;
        }
    }

    // MARK: Setting up

    private void JoinChoiceClicked(object sender, RoutedEventArgs e)
    {
        model.Message = null;
        model.Phase = Phase.JoinTeam;
        InviteText.Focus();
    }

    private void NewServerChoiceClicked(object sender, RoutedEventArgs e)
    {
        model.Message = null;
        model.Phase = Phase.NewServer;
        ServerAddress.Focus();
    }

    private void BackClicked(object sender, RoutedEventArgs e)
    {
        model.Message = null;
        model.Phase = Phase.Welcome;
    }

    /// Reads the invite as it's pasted, showing whom it's from before joining.
    private void InviteChanged(object sender, System.Windows.Controls.TextChangedEventArgs e)
    {
        var text = InviteText.Text.Trim();
        invite = null;
        if (text.Length == 0)
        {
            InviteDetails.Text = "";
        }
        else
        {
            try
            {
                invite = KeysteadFfiMethods.ParseInvite(text);
                InviteDetails.Text = $"Server: {invite.Server}\nOwner's fingerprint: {invite.OwnerFingerprint}";
            }
            catch (Exception error)
            {
                InviteDetails.Text = AppModel.Describe(error);
            }
        }
        JoinButton.IsEnabled = invite is not null;
    }

    private async void JoinClicked(object sender, RoutedEventArgs e)
    {
        if (invite is not { } chosen)
        {
            return;
        }
        await model.JoinAsync(chosen);
        if (model.Phase == Phase.Unlocked && model.Me is { } me)
        {
            model.Message = chosen.Key is null
                ? $"Joined. Read your fingerprint to the team's owner, who approves you: {me.Fingerprint}"
                : "Joined. Your team owner's Keystead approves you on its own.";
        }
    }

    private async void SetUpClicked(object sender, RoutedEventArgs e) =>
        await model.SetUpAsync(ServerAddress.Text.Trim(), SetupCode.Text.Trim(), OwnerName.Text.Trim());

    // MARK: Locked and unlocked

    private async void UnlockClicked(object sender, RoutedEventArgs e) => await model.UnlockAsync();

    private void LockClicked(object sender, RoutedEventArgs e) => model.Lock();

    private async void SyncClicked(object sender, RoutedEventArgs e) => await model.SyncAsync();

    private async void RemoveClicked(object sender, RoutedEventArgs e)
    {
        var answer = MessageBox.Show(
            this,
            "The server forgets this PC, and Keystead deletes its copy of your logins and its keys here. "
                + "To use Keystead on this PC again, add it to your account again, or use your Recovery Kit.",
            $"Remove {AppIdentity.Name} from this PC?",
            MessageBoxButton.OKCancel, MessageBoxImage.Warning, MessageBoxResult.Cancel);
        if (answer == MessageBoxResult.OK)
        {
            await model.RemoveFromThisPCAsync();
        }
    }
}
