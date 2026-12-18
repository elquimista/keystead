using System.ComponentModel;
using System.IO;
using System.Runtime.CompilerServices;
using System.Text.Json;

namespace Keystead;

/// Keystead's settings on this PC, in settings.json beside its other files, as the Mac keeps
/// them in its preferences: how long it may go unused before it locks, quick search's
/// shortcut, and whether closing the window keeps it running by the clock.
internal sealed class Settings : INotifyPropertyChanged
{
    private sealed record Saved(int AutoLockMinutes, string? QuickSearch = null, bool? KeepRunning = null,
        bool? ToldStillRunning = null, string[]? ExpandedFolders = null, bool? ShowsArchivedFolders = null,
        string? WindowPlace = null, double? PaneWidth = null, double? ListWidth = null);

    private static readonly JsonSerializerOptions Json = new() { WriteIndented = true };
    private static string SavedPath => Path.Combine(AppIdentity.Folder, "settings.json");

    private int autoLockMinutes = AutoLock.DefaultMinutes;
    private QuickSearchShortcut quickSearch = QuickSearchShortcuts.Standard;
    private bool keepRunning = true;
    private bool toldStillRunning;
    private string[] expandedFolders = [];
    private bool showsArchivedFolders = true;
    private string windowPlace = "";
    private double paneWidth = DefaultPaneWidth;
    private double listWidth = DefaultListWidth;

    /// The navigation pane's width, and the list's, as their edges are dragged: within these.
    public const double DefaultPaneWidth = 220, MinPaneWidth = 180, MaxPaneWidth = 360;
    public const double DefaultListWidth = 300, MinListWidth = 220, MaxListWidth = 520;

    public event PropertyChangedEventHandler? PropertyChanged;

    public Settings()
    {
        try
        {
            if (File.Exists(SavedPath)
                && JsonSerializer.Deserialize<Saved>(File.ReadAllText(SavedPath), Json) is { } saved)
            {
                // Checked as read: anything running as you can change the file.
                if (AutoLock.Choices.Contains(saved.AutoLockMinutes))
                {
                    autoLockMinutes = saved.AutoLockMinutes;
                }
                if (Enum.TryParse<QuickSearchShortcut>(saved.QuickSearch, out var shortcut) && Enum.IsDefined(shortcut))
                {
                    quickSearch = shortcut;
                }
                keepRunning = saved.KeepRunning ?? keepRunning;
                toldStillRunning = saved.ToldStillRunning ?? false;
                expandedFolders = saved.ExpandedFolders ?? [];
                showsArchivedFolders = saved.ShowsArchivedFolders ?? true;
                windowPlace = saved.WindowPlace ?? "";
                paneWidth = Math.Clamp(saved.PaneWidth ?? DefaultPaneWidth, MinPaneWidth, MaxPaneWidth);
                listWidth = Math.Clamp(saved.ListWidth ?? DefaultListWidth, MinListWidth, MaxListWidth);
            }
        }
        catch (Exception error) when (error is IOException or JsonException or UnauthorizedAccessException)
        {
            // The defaults, then.
        }
    }

    /// The demo and the edit check change settings without saving them.
    internal bool Saves { get; set; } = true;

    /// Minutes without using Keystead before it locks; 0 for only when Windows locks. One of
    /// AutoLock.Choices.
    public int AutoLockMinutes
    {
        get => autoLockMinutes;
        set
        {
            if (value == autoLockMinutes || !AutoLock.Choices.Contains(value))
            {
                return;
            }
            autoLockMinutes = value;
            Notify();
            Save();
        }
    }

    /// The shortcut that opens quick search from any app.
    public QuickSearchShortcut QuickSearch
    {
        get => quickSearch;
        set
        {
            if (value == quickSearch || !Enum.IsDefined(value))
            {
                return;
            }
            quickSearch = value;
            Notify();
            Save();
        }
    }

    /// Closing the window keeps Keystead running in the notification area, as the Mac app
    /// keeps running with its window closed; quitting is in the icon's menu.
    public bool KeepRunning
    {
        get => keepRunning;
        set
        {
            if (value == keepRunning)
            {
                return;
            }
            keepRunning = value;
            Notify();
            Save();
        }
    }

    /// Whether Windows has said, the first time the window closed, that Keystead is still
    /// running.
    public bool ToldStillRunning
    {
        get => toldStillRunning;
        set
        {
            if (value == toldStillRunning)
            {
                return;
            }
            toldStillRunning = value;
            Save();
        }
    }

    /// The folders open in the navigation pane, as "<folder ID>#<depth>": IDs, never names,
    /// which are encrypted.
    public string[] ExpandedFolders
    {
        get => expandedFolders;
        set
        {
            if (value.SequenceEqual(expandedFolders))
            {
                return;
            }
            expandedFolders = value;
            Save();
        }
    }

    /// Whether Archive shows the archived folders under it, as the Mac keeps it.
    public bool ShowsArchivedFolders
    {
        get => showsArchivedFolders;
        set
        {
            if (value == showsArchivedFolders)
            {
                return;
            }
            showsArchivedFolders = value;
            Save();
        }
    }

    /// Where the window was: left, top, width and height, and whether maximised.
    public string WindowPlace
    {
        get => windowPlace;
        set
        {
            if (value == windowPlace)
            {
                return;
            }
            windowPlace = value;
            Save();
        }
    }

    /// How wide the navigation pane is when open, as its edge was last dragged.
    public double PaneWidth
    {
        get => paneWidth;
        set
        {
            value = Math.Round(Math.Clamp(value, MinPaneWidth, MaxPaneWidth));
            if (value == paneWidth)
            {
                return;
            }
            paneWidth = value;
            Save();
        }
    }

    /// How wide the list is beside the selected login, People or a group, as its edge was
    /// last dragged; the same in each.
    public double ListWidth
    {
        get => listWidth;
        set
        {
            value = Math.Round(Math.Clamp(value, MinListWidth, MaxListWidth));
            if (value == listWidth)
            {
                return;
            }
            listWidth = value;
            Save();
        }
    }

    private void Save()
    {
        if (!Saves)
        {
            return;
        }
        try
        {
            Directory.CreateDirectory(AppIdentity.Folder);
            var temporary = SavedPath + ".tmp";
            File.WriteAllText(temporary, JsonSerializer.Serialize(
                new Saved(autoLockMinutes, quickSearch.ToString(), keepRunning, toldStillRunning, expandedFolders,
                    showsArchivedFolders, windowPlace, paneWidth, listWidth), Json));
            File.Move(temporary, SavedPath, overwrite: true);
        }
        catch (Exception error) when (error is IOException or UnauthorizedAccessException)
        {
            // It holds until Keystead quits, then the last saved one comes back.
        }
    }

    private void Notify([CallerMemberName] string name = "") => PropertyChanged?.Invoke(this, new PropertyChangedEventArgs(name));
}

/// The shortcuts quick search can have, as the Mac's Settings › General offers ⇧⌘Space, ⌥⌘K
/// and ⌃⌥⌘K: Ctrl in place of ⌘, as Windows has it.
internal enum QuickSearchShortcut
{
    CtrlShiftSpace,
    CtrlAltK,
    CtrlAltShiftK,
    Off,
}

internal static class QuickSearchShortcuts
{
    /// 1Password's choice for the same thing on Windows, as ⇧⌘Space is on the Mac.
    public const QuickSearchShortcut Standard = QuickSearchShortcut.CtrlShiftSpace;

    public static string Label(this QuickSearchShortcut shortcut) => shortcut switch
    {
        QuickSearchShortcut.CtrlShiftSpace => "Ctrl+Shift+Space",
        QuickSearchShortcut.CtrlAltK => "Ctrl+Alt+K",
        QuickSearchShortcut.CtrlAltShiftK => "Ctrl+Alt+Shift+K",
        _ => "Off",
    };

    /// RegisterHotKey's modifiers and virtual key, or null when off.
    public static (int Modifiers, int Key)? HotKey(this QuickSearchShortcut shortcut)
    {
        const int alt = 0x1, control = 0x2, shift = 0x4;
        return shortcut switch
        {
            QuickSearchShortcut.CtrlShiftSpace => (control | shift, 0x20),
            QuickSearchShortcut.CtrlAltK => (control | alt, 0x4B),
            QuickSearchShortcut.CtrlAltShiftK => (control | alt | shift, 0x4B),
            _ => null,
        };
    }
}
