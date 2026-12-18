using System.Runtime.InteropServices;
using System.Windows;
using System.Windows.Interop;
using System.Windows.Media;

namespace Keystead;

/// Puts quick search and the panel where Windows' own put theirs, in pixels, as Windows
/// gives places on the screen: the window is first moved onto the right screen while still
/// hidden, so it lays out at that screen's scale, then placed by its size there.
internal static partial class Placement
{
    /// The window with the keyboard now, to give it back after quick search or the panel.
    public static IntPtr Foreground() => GetForegroundWindow();

    public static void GiveBack(IntPtr window)
    {
        if (window != IntPtr.Zero)
        {
            Tray.SetForegroundWindow(window);
        }
    }

    public static ScreenPoint Pointer() => GetCursorPos(out var point) ? new ScreenPoint(point.X, point.Y) : new ScreenPoint(0, 0);

    /// A third of the way down the screen with the pointer, in the middle, as Spotlight and
    /// PowerToys Run open.
    public static void ThirdDown(Window window, ScreenPoint on)
    {
        var (width, height) = MoveOnto(window, on);
        var area = WorkArea(on);
        var x = area.Left + (area.Right - area.Left - width) / 2;
        var y = area.Top + (area.Bottom - area.Top) / 3 - height / 2;
        Move(window, x, Math.Max(area.Top, y));
    }

    /// Beside the notification icon, toward the screen's middle, as Windows' own flyouts open
    /// from the taskbar; by where it was clicked when Windows won't say where the icon is.
    public static void BesideIcon(Window window, ScreenPoint clicked, (int Left, int Top, int Right, int Bottom)? icon)
    {
        var (width, height) = MoveOnto(window, clicked);
        var anchor = icon is { } bounds
            ? new Point32 { X = (bounds.Left + bounds.Right) / 2, Y = (bounds.Top + bounds.Bottom) / 2 }
            : new Point32 { X = clicked.X, Y = clicked.Y };
        var exclude = icon is { } around
            ? new Rect32 { Left = around.Left, Top = around.Top, Right = around.Right, Bottom = around.Bottom }
            : new Rect32 { Left = clicked.X, Top = clicked.Y, Right = clicked.X + 1, Bottom = clicked.Y + 1 };
        var size = new Size32 { Width = width, Height = height };
        // Centred on the icon, above or below it, kept within the screen's work area.
        const int center = 0x4, bottom = 0x20, vertical = 0x40, workArea = 0x10000;
        if (CalculatePopupWindowPosition(ref anchor, ref size, center | bottom | vertical | workArea, ref exclude, out var placed))
        {
            Move(window, placed.Left, placed.Top);
            return;
        }
        var area = WorkArea(clicked);
        Move(window, Math.Clamp(clicked.X - width / 2, area.Left, area.Right - width), area.Bottom - height);
    }

    /// Moves the hidden window onto the screen at `on`, keeping its size, and says that size
    /// in pixels once it has laid out there.
    private static (int Width, int Height) MoveOnto(Window window, ScreenPoint on)
    {
        var handle = new WindowInteropHelper(window).EnsureHandle();
        SetWindowPos(handle, IntPtr.Zero, on.X, on.Y, 0, 0, NoSize | NoZOrder | NoActivate);
        window.UpdateLayout();
        GetWindowRect(handle, out var rect);
        return (rect.Right - rect.Left, rect.Bottom - rect.Top);
    }

    private static void Move(Window window, int x, int y) =>
        SetWindowPos(new WindowInteropHelper(window).Handle, IntPtr.Zero, x, y, 0, 0, NoSize | NoZOrder | NoActivate);

    private static Rect32 WorkArea(ScreenPoint on)
    {
        var monitor = MonitorFromPoint(new Point32 { X = on.X, Y = on.Y }, 2);
        var info = new MonitorInfo { cbSize = Marshal.SizeOf<MonitorInfo>() };
        return GetMonitorInfoW(monitor, ref info) ? info.rcWork : new Rect32 { Right = 1280, Bottom = 800 };
    }

    /// How thick Windows makes a window's resizing frame at its screen's scale, in the
    /// window's units: as much as a maximized window's edges sit beyond the screen.
    public static double FrameThickness(Window window)
    {
        var dpi = VisualTreeHelper.GetDpi(window);
        var pixels = GetSystemMetricsForDpi(SizeFrameHeight, (uint)dpi.PixelsPerInchY)
            + GetSystemMetricsForDpi(PaddedBorderWidth, (uint)dpi.PixelsPerInchY);
        return pixels / dpi.DpiScaleY;
    }

    private const int SizeFrameHeight = 33, PaddedBorderWidth = 92;

    private const int NoSize = 0x1, NoZOrder = 0x4, NoActivate = 0x10;

    [StructLayout(LayoutKind.Sequential)]
    private struct Point32
    {
        public int X, Y;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct Size32
    {
        public int Width, Height;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct Rect32
    {
        public int Left, Top, Right, Bottom;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct MonitorInfo
    {
        public int cbSize;
        public Rect32 rcMonitor;
        public Rect32 rcWork;
        public int dwFlags;
    }

    [LibraryImport("user32.dll")]
    private static partial IntPtr GetForegroundWindow();

    [LibraryImport("user32.dll")]
    private static partial int GetSystemMetricsForDpi(int index, uint dpi);

    [LibraryImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static partial bool GetCursorPos(out Point32 point);

    [LibraryImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static partial bool SetWindowPos(IntPtr window, IntPtr after, int x, int y, int width, int height, int flags);

    [LibraryImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static partial bool GetWindowRect(IntPtr window, out Rect32 rect);

    [LibraryImport("user32.dll")]
    private static partial IntPtr MonitorFromPoint(Point32 point, int flags);

    [LibraryImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static partial bool GetMonitorInfoW(IntPtr monitor, ref MonitorInfo info);

    [LibraryImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static partial bool CalculatePopupWindowPosition(ref Point32 anchor, ref Size32 size, int flags,
        ref Rect32 exclude, out Rect32 placed);
}
