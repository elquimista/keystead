using System.ComponentModel;
using System.Media;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Interop;
using System.Windows.Threading;

namespace Keystead;

/// Quick search, as the Mac's: a box the shortcut opens over any app, a third of the way
/// down the screen with the pointer. Type to find a login; Enter copies its password and
/// closes the box, so the app you were in is in front again, ready to paste. Shift+Enter
/// copies the username, Alt+Enter the one-time code, Ctrl+Enter the field it came up by; the
/// main window's Ctrl+C, Ctrl+B, Ctrl+T and Ctrl+Shift+U work here too (`CopyKeys`).
/// Clicking elsewhere closes it.
internal partial class QuickSearchWindow : Window
{
    private readonly AppModel model;
    private readonly QuickList list;
    /// The window that had the keyboard before, given it back after copying.
    private IntPtr cameFrom;
    /// Snapshots draw it without it having the keyboard.
    private bool stayOpen;

    public QuickSearchWindow(AppModel model)
    {
        InitializeComponent();
        LockUnlock.Model = model;
        this.model = model;
        list = new QuickList(model, limit: 50);
        DataContext = list;
        Title = $"{AppIdentity.Name} quick search";
        model.PropertyChanged += ModelChanged;
        list.PropertyChanged += (_, e) =>
        {
            if (e.PropertyName is nameof(QuickList.Rows) or nameof(QuickList.Picked))
            {
                ShowState();
            }
        };
        PreviewKeyDown += KeyPressed;
        // Clicking anywhere else closes it, as Spotlight and PowerToys Run close.
        Deactivated += (_, _) =>
        {
            if (!stayOpen)
            {
                Hide();
            }
        };
    }

    public void Toggle()
    {
        if (IsVisible)
        {
            Dismiss(giveBack: true);
        }
        else
        {
            Open();
        }
    }

    /// Opens it afresh, with nothing typed and the first login picked.
    public void Open(string query = "", bool forSnapshot = false)
    {
        stayOpen = forSnapshot;
        cameFrom = forSnapshot ? IntPtr.Zero : Placement.Foreground();
        list.Reset();
        list.Query = query;
        ShowState();
        Placement.ThirdDown(this, Placement.Pointer());
        ShowActivated = !forSnapshot;
        Show();
        if (!forSnapshot)
        {
            Activate();
            Tray.SetForegroundWindow(new WindowInteropHelper(this).Handle);
            Dispatcher.BeginInvoke(DispatcherPriority.Input, () =>
            {
                if (model.Phase == Phase.Locked && LockUnlock.AsksPassword)
                {
                    LockUnlock.FocusField();
                    return;
                }
                SearchBox.Focus();
                Keyboard.Focus(SearchBox);
            });
        }
    }

    private void Dismiss(bool giveBack)
    {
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
                // Unlocked from here, the logins come after it opened.
                if (IsVisible)
                {
                    list.Refresh();
                }
                ShowState();
                break;
            case nameof(AppModel.Status):
                ShowState();
                break;
            case nameof(AppModel.PasswordProblem) or nameof(AppModel.CheckingPassword)
                or nameof(AppModel.UnlocksWithPassword) or nameof(AppModel.UnlocksWithHello):
                LockUnlock.Refresh();
                break;
        }
    });

    /// The logins, or why there are none: locked, not set up yet, or busy.
    private void ShowState()
    {
        var phase = model.Phase;
        var unlocked = phase == Phase.Unlocked;
        Results.Visibility = unlocked ? Visibility.Visible : Visibility.Collapsed;
        EmptyText.Visibility = unlocked && list.Rows.Count == 0 ? Visibility.Visible : Visibility.Collapsed;
        LockedPanel.Visibility = phase == Phase.Locked ? Visibility.Visible : Visibility.Collapsed;
        LockUnlock.Refresh();
        LockedTitle.Text = $"{AppIdentity.Name} is locked";
        OtherText.Visibility = !unlocked && phase != Phase.Locked ? Visibility.Visible : Visibility.Collapsed;
        OtherText.Text = phase == Phase.Working ? model.Status : $"Set up {AppIdentity.Name} in its window first.";
        SearchBox.IsEnabled = unlocked;
        KeyHints.Show(HintPanel, Hint());
        ScrollToPicked();
    }

    /// What the keys do, for the login picked: as the Mac's line under quick search.
    private List<(string[] Keys, string Label)> Hint()
    {
        switch (model.Phase)
        {
            case Phase.Unlocked:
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
                if (picked?.Found.Field is { } field)
                {
                    // The field takes the arrows' place, as on the Mac, for room; Ctrl+Shift+Enter
                    // still copies the website, with no room left to say so.
                    hints.Add((["Alt", "Enter"], "code"));
                    hints.Add((["Ctrl", "Enter"], field));
                }
                else if (picked?.Item.Url.Length > 0)
                {
                    // The website takes the arrows' place, as the field does.
                    hints.Add((["Alt", "Enter"], "code"));
                    hints.Add((["Ctrl", "Shift", "Enter"], "website"));
                }
                else
                {
                    hints.Add((["Alt", "Enter"], "one-time code"));
                    hints.Add((["↑", "↓"], "choose"));
                }
                hints.Add((["Esc"], "close"));
                return hints;
            case Phase.Locked:
                return [(["Enter"], "unlock"), (["Esc"], "close")];
            default:
                return [(["Esc"], "close")];
        }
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
            case Key.Down:
                list.Move(1);
                break;
            case Key.Up:
                list.Move(-1);
                break;
            case Key.Escape:
                Dismiss(giveBack: true);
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

    private async void RowClicked(object sender, MouseButtonEventArgs e)
    {
        if (sender is FrameworkElement { DataContext: QuickRow row })
        {
            await CopyAsync(row, QuickCopy.Password);
        }
    }


    /// Copies and closes, as the Mac's does: the app you were in is in front again, with what
    /// was copied there to paste. If nothing was, it stays, with the alert sound.
    private async Task CopyAsync(QuickRow row, QuickCopy what)
    {
        if (QuickCopies.Refused(row, what))
        {
            SystemSounds.Beep.Play();
            return;
        }
        switch (await QuickCopies.CopyAsync(model, row, what))
        {
            case null when IsVisible:
                Dismiss(giveBack: true);
                break;
            case { Length: > 0 }:
                // The window says why, but it may not be showing.
                SystemSounds.Beep.Play();
                break;
        }
    }
}

/// What quick search and the panel do when asked to copy.
internal static class QuickCopies
{
    /// What can't be copied, with the alert sound instead, as the Mac does: a username a
    /// login hasn't got, a one-time code or website it hasn't, or a field when it didn't come
    /// up by one.
    public static bool Refused(QuickRow row, QuickCopy what) => what switch
    {
        QuickCopy.Username => !row.HasUsername,
        QuickCopy.OneTimeCode => !row.Item.HasOneTimeCode,
        QuickCopy.Field => row.Found.Field is null,
        QuickCopy.Website => row.Item.Url.Length == 0,
        _ => row.Item.SignIn.Length > 0 && !row.HasUsername,
    };

    public static Task<string?> CopyAsync(AppModel model, QuickRow row, QuickCopy what, string? field = null) =>
        model.CopyAsync(row.Item, Kind(what), what == QuickCopy.Field ? field ?? row.Found.Field : null);

    public static DetailKind Kind(QuickCopy what) => what switch
    {
        QuickCopy.Username => DetailKind.Username,
        QuickCopy.OneTimeCode => DetailKind.OneTimeCode,
        QuickCopy.Field => DetailKind.Field,
        QuickCopy.Website => DetailKind.Website,
        _ => DetailKind.Password,
    };
}
