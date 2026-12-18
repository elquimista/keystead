using System.Threading;
using System.Windows;

namespace Keystead;

/// What runs beside the window, as the Mac's menu bar icon and quick search do: Keystead's
/// icon in the notification area with its panel and menu, quick search with its shortcut,
/// and, when closing the window keeps Keystead running, getting it back.
internal sealed class NotificationArea : IDisposable
{
    private readonly AppModel model;
    private readonly MainWindow window;
    private readonly Tray tray;
    private readonly QuickSearchWindow quickSearch;
    private readonly PanelWindow panel;

    public NotificationArea(AppModel model, MainWindow window)
    {
        this.model = model;
        this.window = window;
        tray = new Tray(AppIdentity.Name);
        quickSearch = new QuickSearchWindow(model);
        panel = new PanelWindow(model, ShowWindow, ShowSettings, Quit);
        tray.Clicked += TogglePanel;
        tray.MenuAsked += ShowMenu;
        tray.ShortcutPressed += quickSearch.Toggle;
        model.Settings.PropertyChanged += (_, e) =>
        {
            if (e.PropertyName == nameof(Settings.QuickSearch))
            {
                ApplyShortcut();
            }
        };
        ApplyShortcut();
        window.Hidden += TellStillRunning;
    }

    /// Takes the shortcut chosen; if another app has it, the account page says so.
    private void ApplyShortcut()
    {
        var shortcut = model.Settings.QuickSearch;
        model.ShortcutProblem = tray.SetShortcut(shortcut) ? null
            : $"Another app already uses {shortcut.Label()}. Choose another, or quit the app that has it and choose it again.";
    }

    private void TogglePanel(ScreenPoint clicked)
    {
        // A click on the icon while the panel is open closes it before this comes.
        if (panel.IsVisible || DateTime.Now - panel.ClosedAt < TimeSpan.FromMilliseconds(400))
        {
            return;
        }
        panel.Open(clicked, tray.IconBounds());
    }

    /// Windows' own menu on the icon, as notification icons have.
    private void ShowMenu(ScreenPoint at)
    {
        var shortcut = model.Settings.QuickSearch;
        var unlocked = model.Phase == Phase.Unlocked;
        (string, bool)?[] items =
        [
            ($"Open {AppIdentity.Name}", true),
            (shortcut == QuickSearchShortcut.Off ? "Quick search" : $"Quick search\t{shortcut.Label()}", true),
            ("Lock", unlocked),
            null,
            ($"Quit {AppIdentity.Name}", true),
        ];
        switch (tray.ShowMenu(at, items))
        {
            case 0:
                ShowWindow();
                break;
            case 1:
                quickSearch.Open();
                break;
            case 2:
                model.Lock();
                break;
            case 4:
                Quit();
                break;
        }
    }

    /// Brings the window back, as it was.
    public void ShowWindow()
    {
        window.Show();
        if (window.WindowState == WindowState.Minimized)
        {
            window.WindowState = WindowState.Normal;
        }
        window.Activate();
    }

    private void ShowSettings()
    {
        ShowWindow();
        model.ShowAccount();
    }

    private void Quit() => window.Quit();

    /// The first time the window closes with Keystead still running, Windows says so.
    private void TellStillRunning()
    {
        if (model.Settings.ToldStillRunning)
        {
            return;
        }
        var shortcut = model.Settings.QuickSearch;
        tray.Notify($"{AppIdentity.Name} is still running",
            (shortcut == QuickSearchShortcut.Off ? "Its icon by the clock searches your logins"
                : $"Press {shortcut.Label()}, or click its icon by the clock, to search your logins")
            + $". Quit it from the icon's right-click menu.");
        model.Settings.ToldStillRunning = true;
    }

#if DEBUG
    /// For snapshots: quick search or the panel, drawn as they open.
    internal static Window ShowForSnapshot(AppModel model, string which, string query)
    {
        if (which == "panel")
        {
            var shown = new PanelWindow(model, () => { }, () => { }, () => { });
            var pointer = Placement.Pointer();
            shown.Open(pointer, null, forSnapshot: true, query: query);
            return shown;
        }
        var search = new QuickSearchWindow(model);
        search.Open(query, forSnapshot: true);
        return search;
    }
#endif

    public void Dispose()
    {
        tray.Dispose();
        quickSearch.Close();
        panel.Close();
    }
}

/// One Keystead per Windows user and build: starting it again while it runs, as from the
/// Start menu with its window closed, shows that one's window instead. Its installer, to
/// update or uninstall it, asks it to quit, as the icon's Quit does (installer\Keystead.iss).
internal static class SingleInstance
{
    private static Mutex? running;
    private static EventWaitHandle? show;
    private static EventWaitHandle? quit;

    private static string RunningName => $@"Local\{AppIdentity.Name} running";
    private static string ShowName => $@"Local\{AppIdentity.Name} show";
    private static string QuitName => $@"Local\{AppIdentity.Name} quit";

    /// True for the first; the others ask it to show its window and quit.
    public static bool Claim()
    {
        running = new Mutex(true, RunningName, out var first);
        if (first)
        {
            return true;
        }
        running.Dispose();
        running = null;
        if (EventWaitHandle.TryOpenExisting(ShowName, out var other))
        {
            other.Set();
            other.Dispose();
        }
        return false;
    }

    /// Shows the window when another start asks, and quits when the installer does.
    public static void Listen(Action showWindow, Action quitApp)
    {
        show = new EventWaitHandle(false, EventResetMode.AutoReset, ShowName);
        ThreadPool.RegisterWaitForSingleObject(show, (_, _) => Application.Current?.Dispatcher.BeginInvoke(showWindow),
            null, Timeout.Infinite, executeOnlyOnce: false);
        quit = new EventWaitHandle(false, EventResetMode.AutoReset, QuitName);
        ThreadPool.RegisterWaitForSingleObject(quit, (_, _) => Application.Current?.Dispatcher.BeginInvoke(quitApp),
            null, Timeout.Infinite, executeOnlyOnce: false);
    }
}
