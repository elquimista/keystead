using System.ComponentModel;
using System.Windows;
using System.Windows.Controls;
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
        DataContext = model;
        Title = AppIdentity.Name;
        RemoveTitle.Text = $"Remove {AppIdentity.Name} from this PC";
        model.PropertyChanged += ModelChanged;
        Update();
        // Syncs when you come back to the window, if it's been a minute.
        Activated += async (_, _) => await model.SyncIfStaleAsync();
        SizeChanged += WindowResized;
        Closing += (_, _) => model.ClearClipboardBeforeQuitting();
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

        // The unlocked window.
        LoginsPane.Visibility = Visible(!model.IsAccountPage);
        AccountPage.Visibility = Visible(model.IsAccountPage);
        // One place is selected in the pane: a section, or your account at its foot.
        showingPlace = true;
        SectionList.SelectedItem = model.IsAccountPage ? null : model.Section;
        FooterList.SelectedItem = model.IsAccountPage ? AccountEntry : null;
        showingPlace = false;
        NavColumn.Width = new GridLength(model.NavExpanded ? 220 : 48);
        EmptyList.Visibility = Visible(model.Rows.Count == 0);
        NoSelection.Visibility = Visible(model.Selected is null && model.Rows.Count > 0);
        DetailsPanel.Visibility = Visible(model.Selected is not null);
        ArchivedBar.Visibility = Visible(model.ArchivedNote.Length > 0);
        SharingTitle.Visibility = Visible(model.Sharing.Count > 0);
        SharingCard.Visibility = Visible(model.Sharing.Count > 0);
        OwnerRow.Visibility = Visible(model.Me?.IsOwner == true);
    }

    private static Visibility Visible(bool shown) => shown ? Visibility.Visible : Visibility.Collapsed;

    private Visibility Shown(Phase page) => model.Phase == page ? Visibility.Visible : Visibility.Collapsed;

    /// The window's shortcuts. Copying and opening follow KeePass's, which Windows users of
    /// password managers know: Ctrl+C the password, Ctrl+B the username, Ctrl+T the
    /// one-time code, Ctrl+U the website.
    private void KeyPressed(object sender, KeyEventArgs e)
    {
        var control = Keyboard.Modifiers == ModifierKeys.Control;
        if (control && e.Key == Key.L)
        {
            model.Lock();
            e.Handled = true;
            return;
        }
        if (model.Phase != Phase.Unlocked)
        {
            return;
        }
        if (control && e.Key == Key.F)
        {
            if (model.IsAccountPage)
            {
                model.Section = model.Sections.FirstOrDefault();
            }
            SearchBox.Focus();
            SearchBox.SelectAll();
            e.Handled = true;
        }
        else if (e.Key == Key.F5 && Keyboard.Modifiers == ModifierKeys.None)
        {
            _ = model.SyncAsync();
            e.Handled = true;
        }
        else if (control && !model.IsAccountPage && model.Selected is not null)
        {
            // Text selected in a box copies as text does.
            if (e.Key == Key.C && Keyboard.FocusedElement is TextBox { SelectionLength: > 0 })
            {
                return;
            }
            e.Handled = true;
            switch (e.Key)
            {
                case Key.C:
                    _ = model.CopyPasswordAsync();
                    break;
                case Key.B:
                    _ = model.CopyAsync(DetailKind.Username);
                    break;
                case Key.T:
                    _ = model.CopyAsync(DetailKind.OneTimeCode);
                    break;
                case Key.U:
                    model.OpenWebsite();
                    break;
                default:
                    e.Handled = false;
                    break;
            }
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

    // MARK: The navigation pane

    private void NavToggleClicked(object sender, RoutedEventArgs e) => model.NavExpanded = !model.NavExpanded;

    /// Collapses the navigation pane to its icons when the window gets narrower than
    /// Windows' own apps keep it open at, and opens it again when it gets wider.
    private void WindowResized(object sender, SizeChangedEventArgs e)
    {
        const double wide = 1008;
        if ((e.PreviousSize.Width >= wide) != (e.NewSize.Width >= wide) || e.PreviousSize.Width == 0)
        {
            model.NavExpanded = e.NewSize.Width >= wide;
        }
    }

    /// Set while the window shows the model's place, so that isn't taken as a choice.
    private bool showingPlace;

    private void SectionChanged(object sender, SelectionChangedEventArgs e)
    {
        if (!showingPlace && SectionList.SelectedItem is NavEntry entry)
        {
            model.Section = entry;
        }
    }

    private void FooterChanged(object sender, SelectionChangedEventArgs e)
    {
        if (showingPlace)
        {
            return;
        }
        if (FooterList.SelectedItem == LockEntry)
        {
            FooterList.SelectedItem = null;
            model.Lock();
        }
        else if (FooterList.SelectedItem == AccountEntry)
        {
            model.ShowAccount();
        }
    }

    // MARK: The list

    private void SearchChanged(object sender, TextChangedEventArgs e) =>
        SearchHint.Visibility = Visible(SearchBox.Text.Length == 0);

    /// Escape clears the search, then goes to the list; the down arrow goes to the list;
    /// Enter copies the selected login's password, so Ctrl+F, a few letters and Enter copy
    /// one.
    private void SearchKeyDown(object sender, KeyEventArgs e)
    {
        switch (e.Key)
        {
            case Key.Escape when SearchBox.Text.Length > 0:
                model.Search = "";
                e.Handled = true;
                break;
            case Key.Escape:
            case Key.Down:
                FocusSelectedLogin();
                e.Handled = true;
                break;
            case Key.Enter:
                _ = model.CopyPasswordAsync();
                e.Handled = true;
                break;
        }
    }

    private void FocusSelectedLogin()
    {
        if (model.Selected is not { } row)
        {
            LoginList.Focus();
            return;
        }
        LoginList.ScrollIntoView(row);
        LoginList.UpdateLayout();
        (LoginList.ItemContainerGenerator.ContainerFromItem(row) as ListBoxItem)?.Focus();
    }

    private void LoginListKeyDown(object sender, KeyEventArgs e)
    {
        if (e.Key == Key.Enter)
        {
            _ = model.CopyPasswordAsync();
            e.Handled = true;
        }
    }

    private void LoginDoubleClicked(object sender, MouseButtonEventArgs e) => _ = model.CopyPasswordAsync();

    // MARK: The login

    private void CopyPasswordClicked(object sender, RoutedEventArgs e) => _ = model.CopyPasswordAsync();

    private void CopyUsernameClicked(object sender, RoutedEventArgs e) => _ = model.CopyAsync(DetailKind.Username);

    private void CopyCodeClicked(object sender, RoutedEventArgs e) => _ = model.CopyAsync(DetailKind.OneTimeCode);

    private void CopyWebsiteClicked(object sender, RoutedEventArgs e) => _ = model.CopyAsync(DetailKind.Website);

    private void OpenWebsiteClicked(object sender, RoutedEventArgs e) => model.OpenWebsite();

    private void RevealClicked(object sender, RoutedEventArgs e)
    {
        if ((sender as FrameworkElement)?.DataContext is DetailRow row)
        {
            _ = model.RevealAsync(row);
        }
    }

    private void CopyRowClicked(object sender, RoutedEventArgs e)
    {
        if ((sender as FrameworkElement)?.DataContext is DetailRow row)
        {
            _ = model.CopyAsync(row);
        }
    }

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
