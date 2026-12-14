using System.Runtime.InteropServices;
using System.Windows;
using System.Windows.Interop;
using System.Windows.Media;
using System.Windows.Media.Imaging;

namespace Keystead;

/// A point on the screen in pixels, as Windows gives them.
internal readonly record struct ScreenPoint(int X, int Y);

/// Keystead's icon in the notification area, by the clock, and quick search's shortcut,
/// through Windows' own calls (Shell_NotifyIcon and RegisterHotKey), as the Mac's menu bar
/// icon and Carbon hot key are. Both report to a hidden window of Keystead's own: Windows
/// only ever tells it that its own icon was clicked or its own shortcut pressed.
internal sealed partial class Tray : IDisposable
{
    private const int CallbackMessage = 0x8000 + 1; // WM_APP + 1
    private const int HotKeyMessage = 0x0312;       // WM_HOTKEY
    private const int HotKeyId = 1;
    private const int IconId = 1;

    private readonly HwndSource window;
    private readonly int taskbarCreated;
    private readonly IntPtr icon;
    private readonly string tip;

    /// A click on the icon, or Enter on it from the keyboard: where, for the panel.
    public event Action<ScreenPoint>? Clicked;
    /// A right-click on it, or the menu key: where, for its menu.
    public event Action<ScreenPoint>? MenuAsked;
    public event Action? ShortcutPressed;

    public Tray(string tip)
    {
        this.tip = tip;
        taskbarCreated = RegisterWindowMessageW("TaskbarCreated");
        // A top-level window that's never shown, rather than a message-only one: those don't
        // hear that the taskbar came back after Explorer restarted.
        window = new HwndSource(new HwndSourceParameters($"{AppIdentity.Name} notification area") { WindowStyle = 0 });
        window.AddHook(WindowMessage);
        icon = SmallIcon();
        Add();
    }

    /// Whether Windows took the shortcut: another app may have it.
    public bool ShortcutWorks { get; private set; } = true;

    /// Takes the shortcut, giving up the last; false if another app has it.
    public bool SetShortcut(QuickSearchShortcut shortcut)
    {
        UnregisterHotKey(window.Handle, HotKeyId);
        ShortcutWorks = shortcut.HotKey() is not { } key
            // No repeats while the keys are held.
            || RegisterHotKey(window.Handle, HotKeyId, key.Modifiers | 0x4000, key.Key);
        return ShortcutWorks;
    }

    /// Says something in a notification from the icon, as Windows shows them: once, such as
    /// that Keystead is still running after its window closed. Quiet hours keep it quiet.
    public void Notify(string title, string text)
    {
        var data = Data(NifInfo);
        data.szInfoTitle = title;
        data.szInfo = text;
        data.dwInfoFlags = NiifRespectQuietTime;
        Shell_NotifyIconW(NimModify, ref data);
    }

    /// The icon's menu, Windows' own, as notification icons have: the index chosen, or -1.
    /// Null items are separators; disabled ones are greyed.
    public int ShowMenu(ScreenPoint at, IReadOnlyList<(string Text, bool Enabled)?> items)
    {
        var menu = CreatePopupMenu();
        try
        {
            for (var index = 0; index < items.Count; index++)
            {
                if (items[index] is { } item)
                {
                    AppendMenuW(menu, item.Enabled ? MfString : MfString | MfGrayed, (UIntPtr)(index + 1), item.Text);
                }
                else
                {
                    AppendMenuW(menu, MfSeparator, UIntPtr.Zero, null);
                }
            }
            // As Windows asks of notification icons' menus, so a click elsewhere closes it.
            SetForegroundWindow(window.Handle);
            var alignment = GetSystemMetrics(SmMenuDropAlignment) != 0 ? TpmRightAlign : TpmLeftAlign;
            var chosen = TrackPopupMenuEx(menu, TpmReturnCommand | TpmRightButton | TpmBottomAlign | alignment,
                at.X, at.Y, window.Handle, IntPtr.Zero);
            PostMessageW(window.Handle, 0, IntPtr.Zero, IntPtr.Zero);
            return chosen - 1;
        }
        finally
        {
            DestroyMenu(menu);
        }
    }

    /// Where the icon is, in pixels, for the panel to open beside it; null if Windows won't
    /// say, as when it's in the overflow that's closed.
    public (int Left, int Top, int Right, int Bottom)? IconBounds()
    {
        var identifier = new NotifyIconIdentifier
        {
            cbSize = Marshal.SizeOf<NotifyIconIdentifier>(),
            hWnd = window.Handle,
            uID = IconId,
        };
        return Shell_NotifyIconGetRect(ref identifier, out var rect) == 0 && rect.Right > rect.Left
            ? (rect.Left, rect.Top, rect.Right, rect.Bottom)
            : null;
    }

    public void Dispose()
    {
        UnregisterHotKey(window.Handle, HotKeyId);
        var data = Data(0);
        Shell_NotifyIconW(NimDelete, ref data);
        if (icon != IntPtr.Zero)
        {
            DestroyIcon(icon);
        }
        window.RemoveHook(WindowMessage);
        window.Dispose();
    }

    private void Add()
    {
        var data = Data(NifMessage | NifIcon | NifTip | NifShowTip);
        data.uCallbackMessage = CallbackMessage;
        data.hIcon = icon;
        data.szTip = tip;
        Shell_NotifyIconW(NimAdd, ref data);
        // Clicks come as select and context-menu messages, with where.
        data.uVersion = 4;
        Shell_NotifyIconW(NimSetVersion, ref data);
    }

    private NotifyIconData Data(int flags) => new()
    {
        cbSize = Marshal.SizeOf<NotifyIconData>(),
        hWnd = window.Handle,
        uID = IconId,
        uFlags = flags,
        szTip = "",
        szInfo = "",
        szInfoTitle = "",
    };

    private IntPtr WindowMessage(IntPtr hwnd, int message, IntPtr wParam, IntPtr lParam, ref bool handled)
    {
        if (message == CallbackMessage)
        {
            // Version 4: what happened in lParam's low word, where in wParam.
            var what = (int)(lParam.ToInt64() & 0xFFFF);
            var where = new ScreenPoint((short)(wParam.ToInt64() & 0xFFFF), (short)((wParam.ToInt64() >> 16) & 0xFFFF));
            switch (what)
            {
                case NinSelect or NinKeySelect:
                    Clicked?.Invoke(where);
                    break;
                case WmContextMenu:
                    MenuAsked?.Invoke(where);
                    break;
            }
            handled = true;
        }
        else if (message == HotKeyMessage && wParam.ToInt64() == HotKeyId)
        {
            ShortcutPressed?.Invoke();
            handled = true;
        }
        else if (message == taskbarCreated)
        {
            // Explorer restarted: its notification area starts empty.
            Add();
        }
        return IntPtr.Zero;
    }

    /// The app's icon, large, for the panel's header while nobody's signed in.
    public static ImageSource? AppIcon()
    {
        if (Environment.ProcessPath is not { } path || ExtractIconExW(path, 0, out var large, IntPtr.Zero, 1) == 0
            || large == IntPtr.Zero)
        {
            return null;
        }
        try
        {
            var image = Imaging.CreateBitmapSourceFromHIcon(large, Int32Rect.Empty, BitmapSizeOptions.FromEmptyOptions());
            image.Freeze();
            return image;
        }
        finally
        {
            DestroyIcon(large);
        }
    }

    /// The app's icon at the notification area's size, from Keystead.exe itself.
    private static IntPtr SmallIcon()
    {
        if (Environment.ProcessPath is { } path && ExtractIconExW(path, 0, IntPtr.Zero, out var small, 1) > 0
            && small != IntPtr.Zero)
        {
            return small;
        }
        return LoadIconW(IntPtr.Zero, (IntPtr)32512);
    }

    private const int NimAdd = 0, NimModify = 1, NimDelete = 2, NimSetVersion = 4;
    private const int NifMessage = 0x1, NifIcon = 0x2, NifTip = 0x4, NifInfo = 0x10, NifShowTip = 0x80;
    private const int NiifRespectQuietTime = 0x80;
    private const int NinSelect = 0x400, NinKeySelect = 0x401, WmContextMenu = 0x7B;
    private const int MfString = 0x0, MfGrayed = 0x1, MfSeparator = 0x800;
    private const int TpmLeftAlign = 0x0, TpmRightAlign = 0x8, TpmBottomAlign = 0x20, TpmRightButton = 0x2,
        TpmReturnCommand = 0x100;
    private const int SmMenuDropAlignment = 40;

    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    private struct NotifyIconData
    {
        public int cbSize;
        public IntPtr hWnd;
        public int uID;
        public int uFlags;
        public int uCallbackMessage;
        public IntPtr hIcon;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 128)]
        public string szTip;
        public int dwState;
        public int dwStateMask;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 256)]
        public string szInfo;
        public int uVersion;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 64)]
        public string szInfoTitle;
        public int dwInfoFlags;
        public Guid guidItem;
        public IntPtr hBalloonIcon;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct NotifyIconIdentifier
    {
        public int cbSize;
        public IntPtr hWnd;
        public int uID;
        public Guid guidItem;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct Rect
    {
        public int Left, Top, Right, Bottom;
    }

    [DllImport("shell32.dll", CharSet = CharSet.Unicode)]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static extern bool Shell_NotifyIconW(int message, ref NotifyIconData data);

    [DllImport("shell32.dll")]
    private static extern int Shell_NotifyIconGetRect(ref NotifyIconIdentifier identifier, out Rect rect);

    [DllImport("shell32.dll", CharSet = CharSet.Unicode)]
    private static extern uint ExtractIconExW(string file, int index, IntPtr large, out IntPtr small, uint count);

    [DllImport("shell32.dll", CharSet = CharSet.Unicode)]
    private static extern uint ExtractIconExW(string file, int index, out IntPtr large, IntPtr small, uint count);

    [LibraryImport("user32.dll")]
    private static partial IntPtr LoadIconW(IntPtr instance, IntPtr name);

    [LibraryImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static partial bool DestroyIcon(IntPtr icon);

    [LibraryImport("user32.dll", StringMarshalling = StringMarshalling.Utf16)]
    private static partial int RegisterWindowMessageW(string name);

    [LibraryImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static partial bool RegisterHotKey(IntPtr window, int id, int modifiers, int key);

    [LibraryImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static partial bool UnregisterHotKey(IntPtr window, int id);

    [LibraryImport("user32.dll")]
    private static partial IntPtr CreatePopupMenu();

    [LibraryImport("user32.dll", StringMarshalling = StringMarshalling.Utf16)]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static partial bool AppendMenuW(IntPtr menu, int flags, UIntPtr id, string? text);

    [LibraryImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static partial bool DestroyMenu(IntPtr menu);

    [LibraryImport("user32.dll")]
    private static partial int TrackPopupMenuEx(IntPtr menu, int flags, int x, int y, IntPtr window, IntPtr parameters);

    [LibraryImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    internal static partial bool SetForegroundWindow(IntPtr window);

    [LibraryImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static partial bool PostMessageW(IntPtr window, int message, IntPtr wParam, IntPtr lParam);

    [LibraryImport("user32.dll")]
    private static partial int GetSystemMetrics(int index);
}
