using System.ComponentModel;
using System.Media;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Interop;
using System.Windows.Threading;

namespace Keystead;

/// The panel the notification icon opens, as the Mac's menu bar panel: search and copy
/// without opening the window. You head it; before anything is typed, the logins you copied
/// lately come first, then the rest. The arrows or the pointer pick a login, which shows
/// buttons to copy its username, password or one-time code, and the field it came up by;
/// the keys that copy are quick search's and the main window's (`CopyKeys`), a click copies
/// its password, and a right-click has them all, every field and Open in Keystead. Each copy
/// closes it, so the app you were in is in front again; opened again, it starts afresh, and
/// the row of what was just copied says so, with the seconds until the clipboard clears.
internal partial class PanelWindow : Window
{
    private readonly AppModel model;
    private readonly QuickList list;
    private readonly Action openWindow;
    private readonly Action openSettings;
    private readonly Action quit;
    private readonly DispatcherTimer ticking = new() { Interval = TimeSpan.FromSeconds(1) };
    private IntPtr cameFrom;
    private bool stayOpen;

    /// When it last closed by losing the keyboard: a click on the icon closes it that way
    /// first, and mustn't open it again.
    public DateTime ClosedAt { get; private set; }

    public PanelWindow(AppModel model, Action openWindow, Action openSettings, Action quit)
    {
        InitializeComponent();
        LockUnlock.Model = model;
        this.model = model;
        this.openWindow = openWindow;
        this.openSettings = openSettings;
        this.quit = quit;
        list = new QuickList(model, limit: 200);
        DataContext = list;
        Title = AppIdentity.Name;
        OpenButton.Content = $"Open {AppIdentity.Name}";
        QuitButton.ToolTip = $"Quit {AppIdentity.Name}";
        AutomationProperties.SetName(QuitButton, $"Quit {AppIdentity.Name}");
        model.PropertyChanged += ModelChanged;
        model.Updates.PropertyChanged += (_, _) => Dispatcher.Invoke(ShowState);
        list.PropertyChanged += (_, e) =>
        {
            if (e.PropertyName is nameof(QuickList.Rows) or nameof(QuickList.Picked))
            {
                ShowState();
            }
        };
        ticking.Tick += (_, _) => list.ShowCopied();
        PreviewKeyDown += KeyPressed;
        Deactivated += (_, _) =>
        {
            if (!stayOpen && IsVisible)
            {
                ClosedAt = DateTime.Now;
                Close(giveBack: false);
            }
        };
    }

    /// Opens beside the icon, afresh: nothing typed, the first login picked.
    public void Open(ScreenPoint clicked, (int Left, int Top, int Right, int Bottom)? icon, bool forSnapshot = false, string query = "")
    {
        stayOpen = forSnapshot;
        cameFrom = forSnapshot ? IntPtr.Zero : Placement.Foreground();
        list.Reset();
        list.Query = query;
        ShowState();
        Placement.BesideIcon(this, clicked, icon);
        ShowActivated = !forSnapshot;
        Show();
        ticking.Start();
        if (!forSnapshot)
        {
            Activate();
            Tray.SetForegroundWindow(new WindowInteropHelper(this).Handle);
            Dispatcher.BeginInvoke(DispatcherPriority.Input, () =>
            {
                if (model.Phase == Phase.Locked && LockUnlock.AsksPassword)
                {
                    LockUnlock.FocusField();
                }
                else if (SearchBox.IsVisible)
                {
                    SearchBox.Focus();
                    Keyboard.Focus(SearchBox);
                }
            });
        }
    }

    private void Close(bool giveBack)
    {
        ticking.Stop();
        Hide();
        if (giveBack)
        {
            Placement.GiveBack(cameFrom);
        }
    }

    private void ModelChanged(object? sender, PropertyChangedEventArgs e) => Dispatcher.Invoke(() =>
    {
        switch (e.PropertyName)
        {
            case nameof(AppModel.Phase) or nameof(AppModel.ItemsRevision):
                if (IsVisible)
                {
                    list.Refresh();
                }
                ShowState();
                break;
            case nameof(AppModel.Status) or nameof(AppModel.Message) or nameof(AppModel.Me) or nameof(AppModel.MyPicture)
                or nameof(AppModel.LockedName):
                ShowState();
                break;
            case nameof(AppModel.PasswordProblem) or nameof(AppModel.CheckingPassword)
                or nameof(AppModel.UnlocksWithPassword) or nameof(AppModel.UnlocksWithHello):
                LockUnlock.Refresh();
                break;
        }
    });

    private void ShowState()
    {
        var phase = model.Phase;
        var unlocked = phase == Phase.Unlocked;
        HeaderName.Text = model.HeaderName;
        HeaderServer.Text = unlocked ? model.HeaderServer : phase == Phase.Locked ? "Locked" : "";
        HeaderServer.Visibility = HeaderServer.Text.Length > 0 ? Visibility.Visible : Visibility.Collapsed;
        // You, while unlocked; while locked, whose account it is, from the profile.
        var name = model.Me?.Name ?? model.LockedName;
        MeCircle.PersonName = name ?? "";
        MeCircle.Picture = model.Me is not null ? model.MyPicture : model.LockedPicture;
        MeCircle.Visibility = name is null ? Visibility.Collapsed : Visibility.Visible;
        AppIcon.Source ??= Tray.AppIcon();
        AppIcon.Visibility = name is null ? Visibility.Visible : Visibility.Collapsed;

        UnlockedPanel.Visibility = unlocked ? Visibility.Visible : Visibility.Collapsed;
        EmptyText.Visibility = unlocked && list.Rows.Count == 0 ? Visibility.Visible : Visibility.Collapsed;
        LockedPanel.Visibility = phase == Phase.Locked ? Visibility.Visible : Visibility.Collapsed;
        LockUnlock.Refresh();
        LockedTitle.Text = $"{AppIdentity.Name} is locked";
        OtherPanel.Visibility = !unlocked && phase != Phase.Locked ? Visibility.Visible : Visibility.Collapsed;
        OtherText.Text = phase == Phase.Working ? model.Status
            : $"Set up {AppIdentity.Name} on this PC to get started: join your team with an invite, or set up a new server.";
        OtherBar.Visibility = phase == Phase.Working ? Visibility.Visible : Visibility.Collapsed;
        SyncButton.Visibility = LockButton.Visibility = unlocked ? Visibility.Visible : Visibility.Collapsed;
        KeyHints.Show(HintPanel, Hint(), gap: 9);

        UpdateNotice.Visibility = model.Updates.ShowsNotice ? Visibility.Visible : Visibility.Collapsed;
        UpdateText.Text = model.Updates.NoticeText.TrimEnd('.');
        UpdateButton.Content = model.Updates.InstallLabel;
        MessagePanel.Visibility = model.Message is { Length: > 0 } ? Visibility.Visible : Visibility.Collapsed;
        MessageText.Text = model.Message ?? "";
        ScrollToPicked();
    }

    /// The keys, as quick search has them, shorter for room.
    /// The keys, as quick search has them, three at most for room: the field a login came up
    /// by takes the one-time code's place, as it's the one asked for.
    private List<(string[] Keys, string Label)> Hint()
    {
        var picked = list.PickedRow;
        var hints = new List<(string[] Keys, string Label)>();
        if (picked?.Item.SignIn.Length > 0)
        {
            hints.Add((["Enter"], "username"));
        }
        else
        {
            hints.Add((["Enter"], picked is null ? "password" : QuickRow.PasswordWord(picked.Item)));
            hints.Add((["Shift", "Enter"], "username"));
        }
        hints.Add(picked?.Found.Field is not null ? (["Ctrl", "Enter"], "field") : (["Alt", "Enter"], "code"));
        return hints;
    }

    private void ScrollToPicked()
    {
        if (list.Picked >= list.Rows.Count)
        {
            return;
        }
        if (Results.ItemContainerGenerator.ContainerFromIndex(list.Picked) is FrameworkElement row)
        {
            row.BringIntoView();
        }
        else if (FindVirtualizingPanel(Results) is { } panel)
        {
            panel.BringIndexIntoViewPublic(list.Picked);
        }
    }

    private static VirtualizingPanel? FindVirtualizingPanel(DependencyObject parent)
    {
        for (var i = 0; i < System.Windows.Media.VisualTreeHelper.GetChildrenCount(parent); i++)
        {
            var child = System.Windows.Media.VisualTreeHelper.GetChild(parent, i);
            if (child is VirtualizingPanel panel)
            {
                return panel;
            }
            if (FindVirtualizingPanel(child) is { } found)
            {
                return found;
            }
        }
        return null;
    }

    private async void KeyPressed(object sender, KeyEventArgs e)
    {
        var key = e.Key == Key.System ? e.SystemKey : e.Key;
        switch (key)
        {
            case Key.Down when model.Phase == Phase.Unlocked:
                list.Move(1);
                break;
            case Key.Up when model.Phase == Phase.Unlocked:
                list.Move(-1);
                break;
            case Key.Escape:
                // As search boxes do: what's typed goes first, then the panel.
                if (list.Query.Length > 0)
                {
                    list.Query = "";
                }
                else
                {
                    Close(giveBack: true);
                }
                break;
            case Key.L when model.Phase == Phase.Unlocked && Keyboard.Modifiers == ModifierKeys.Control:
                // As the Lock button says.
                model.Lock();
                break;
            case Key.Enter when model.Phase == Phase.Locked:
                e.Handled = true;
                await LockUnlock.UnlockAsync();
                return;
            default:
                if (model.Phase == Phase.Unlocked && CopyKeys.Asked(e) is { } what && !CopyKeys.CopiesText(e))
                {
                    e.Handled = true;
                    if (!e.IsRepeat && list.PickedRow is { } row)
                    {
                        await CopyAsync(row, what);
                    }
                }
                return;
        }
        e.Handled = true;
    }

    /// The pointer picks a login, as the arrows do.
    private void RowEntered(object sender, MouseEventArgs e)
    {
        if (sender is FrameworkElement { DataContext: QuickRow row })
        {
            list.Picked = row.Index;
        }
    }

    private async void RowClicked(object sender, MouseButtonEventArgs e)
    {
        // A click on one of its buttons is the button's.
        if (e.OriginalSource is DependencyObject source && FindButton(source) is not null)
        {
            return;
        }
        if (sender is FrameworkElement { DataContext: QuickRow row })
        {
            await CopyAsync(row, QuickCopy.Password);
        }
    }

    private static Button? FindButton(DependencyObject? element)
    {
        while (element is not null and not Grid { Name: "Row" })
        {
            if (element is Button button)
            {
                return button;
            }
            element = System.Windows.Media.VisualTreeHelper.GetParent(element);
        }
        return null;
    }

    private async void CopyUsernameClicked(object sender, RoutedEventArgs e) => await CopyFromAsync(sender, QuickCopy.Username);

    private async void CopyPasswordClicked(object sender, RoutedEventArgs e) => await CopyFromAsync(sender, QuickCopy.Password);

    private async void CopyCodeClicked(object sender, RoutedEventArgs e) => await CopyFromAsync(sender, QuickCopy.OneTimeCode);

    private async void CopyFieldClicked(object sender, RoutedEventArgs e) => await CopyFromAsync(sender, QuickCopy.Field);

    private async Task CopyFromAsync(object sender, QuickCopy what)
    {
        if (sender is FrameworkElement { DataContext: QuickRow row })
        {
            await CopyAsync(row, what);
        }
    }

    /// Every copy for the login, every field in its order however it came up, and Open in
    /// Keystead.
    private void RowMenuOpening(object sender, ContextMenuEventArgs e)
    {
        if (sender is not FrameworkElement { DataContext: QuickRow row, ContextMenu: { } menu })
        {
            return;
        }
        list.Picked = row.Index;
        menu.Items.Clear();
        // With the main window's menus' icons.
        void Add(string header, string glyph, Func<Task> action, bool enabled = true)
        {
            var item = new MenuItem { Header = header, Icon = MenuIcons.Of(glyph), IsEnabled = enabled };
            item.Click += async (_, _) => await action();
            menu.Items.Add(item);
        }
        Add("Copy username", MenuIcons.Username, () => CopyAsync(row, QuickCopy.Username), row.HasUsername);
        if (row.Item.SignIn.Length == 0)
        {
            Add($"Copy {QuickRow.PasswordWord(row.Item)}", MenuIcons.Copy, () => CopyAsync(row, QuickCopy.Password));
        }
        Add("Copy one-time code", MenuIcons.Code, () => CopyAsync(row, QuickCopy.OneTimeCode), row.Item.HasOneTimeCode);
        Add("Copy website address", MenuIcons.Link, () => CopyAsync(row, QuickCopy.Website), row.Item.Url.Length > 0);
        if (row.Item.Fields.Length > 0)
        {
            menu.Items.Add(new Separator());
            foreach (var field in row.Item.Fields)
            {
                Add($"Copy {field}", MenuIcons.Copy, () => CopyAsync(row, QuickCopy.Field, field));
            }
        }
        menu.Items.Add(new Separator());
        Add($"Open in {AppIdentity.Name}", MenuIcons.OpenWebsite, () =>
        {
            Close(giveBack: false);
            openWindow();
            model.ShowLogin(row.Item);
            return Task.CompletedTask;
        });
    }

    /// Copies and closes, as quick search does: the app you were in is in front again.
    private async Task CopyAsync(QuickRow row, QuickCopy what, string? field = null)
    {
        if (field is null && QuickCopies.Refused(row, what))
        {
            SystemSounds.Beep.Play();
            return;
        }
        switch (await QuickCopies.CopyAsync(model, row, what, field))
        {
            case null when IsVisible:
                Close(giveBack: true);
                break;
            case { Length: > 0 }:
                // The window says why, but it may not be showing.
                SystemSounds.Beep.Play();
                break;
        }
    }


    /// Install and restart, Stop or Restart now, as the window's notice; the window shows
    /// how the download's going.
    private async void InstallClicked(object sender, RoutedEventArgs e)
    {
        Close(giveBack: false);
        if (!model.Updates.IsDownloading)
        {
            openWindow();
        }
        await model.Updates.InstallAsync();
    }

    private void OpenClicked(object sender, RoutedEventArgs e)
    {
        Close(giveBack: false);
        openWindow();
    }

    private async void SyncClicked(object sender, RoutedEventArgs e) => await model.SyncAsync();

    private void LockClicked(object sender, RoutedEventArgs e) => model.Lock();

    private void SettingsClicked(object sender, RoutedEventArgs e)
    {
        Close(giveBack: false);
        openSettings();
    }

    private void QuitClicked(object sender, RoutedEventArgs e)
    {
        Close(giveBack: false);
        quit();
    }
}
