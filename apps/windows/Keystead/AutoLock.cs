using System.Runtime.InteropServices;
using System.Windows;
using System.Windows.Input;
using System.Windows.Interop;
using System.Windows.Threading;
using Microsoft.Win32;

namespace Keystead;

/// Locks Keystead so its keys don't stay in memory while it isn't being used, as the Mac's
/// AutoLock does:
///
/// - after a few minutes without using Keystead (5 unless changed on the account page),
///   whatever else happens on the PC. Using means a click, key press or scroll in one of
///   Keystead's windows, so it counts from the last time you did something here, unlocking
///   included;
/// - at once when Windows locks, the PC sleeps or its display turns off, or someone else
///   takes over the screen: another user switched to, or a remote session left.
///
/// Locking clears the clipboard too if it still holds a password Keystead copied.
internal sealed partial class AutoLock
{
    /// The choices on the account page, as the Mac's Settings › Security has them; 0 is only
    /// when Windows locks, the PC sleeps or its display turns off.
    public static readonly int[] Choices = [1, 5, 10, 30, 60, 120, 240, 0];
    public const int DefaultMinutes = 5;

    /// A choice as the account page lists it: by what 0 still locks on, not "Never", since it
    /// does, as the Mac says it.
    public static string Label(int minutes) => minutes switch
    {
        0 => "Only when Windows locks",
        1 => "1 minute",
        60 => "1 hour",
        _ when minutes % 60 == 0 => $"{minutes / 60} hours",
        _ => $"{minutes} minutes",
    };

    /// Windows' "display on, off or dimmed" power setting.
    private static readonly Guid ConsoleDisplayState = new("6FE69556-704A-47A0-8F24-C28D936FDA47");

    private readonly AppModel model;
    private readonly Func<TimeSpan> clock;
    private readonly bool testing;
    private TimeSpan lastUse;
    private DispatcherTimer? timer;
    private HwndSource? source;
    private IntPtr displayNotification;

    /// `testing` (`--autolocktest` in Debug builds): checks every second, writes the time
    /// since Keystead was last used, and locks after 5 seconds of it. `clock` is for the
    /// edit check.
    internal AutoLock(AppModel model, bool testing = false, Func<TimeSpan>? clock = null)
    {
        this.model = model;
        this.testing = testing;
        this.clock = clock ?? (() => TimeSpan.FromMilliseconds(Environment.TickCount64));
        lastUse = this.clock();
        // Unlocking counts as using it, also when Windows Hello asked as the window opened.
        model.PropertyChanged += (_, e) =>
        {
            if (e.PropertyName == nameof(AppModel.Phase) && model.Phase == Phase.Unlocked)
            {
                lastUse = this.clock();
            }
        };
    }

    /// How long Keystead may go unused before it locks; zero for never.
    private TimeSpan Limit => testing ? TimeSpan.FromSeconds(5) : TimeSpan.FromMinutes(model.Settings.AutoLockMinutes);

    /// Starts watching, for the window that's open.
    public void Start(Window window)
    {
        // Only input sent to Keystead's own windows reaches it: what happens in other apps
        // isn't using Keystead.
        InputManager.Current.PreProcessInput += PreProcessInput;
        SystemEvents.SessionSwitch += SessionSwitched;
        SystemEvents.PowerModeChanged += PowerModeChanged;
        var handle = new WindowInteropHelper(window).EnsureHandle();
        source = HwndSource.FromHwnd(handle);
        source?.AddHook(WindowMessage);
        displayNotification = RegisterPowerSettingNotification(handle, ConsoleDisplayState, 0);
        timer = new DispatcherTimer { Interval = TimeSpan.FromSeconds(testing ? 1 : 15) };
        timer.Tick += (_, _) => Check();
        timer.Start();
    }

    public void Stop()
    {
        InputManager.Current.PreProcessInput -= PreProcessInput;
        SystemEvents.SessionSwitch -= SessionSwitched;
        SystemEvents.PowerModeChanged -= PowerModeChanged;
        source?.RemoveHook(WindowMessage);
        source = null;
        if (displayNotification != IntPtr.Zero)
        {
            UnregisterPowerSettingNotification(displayNotification);
            displayNotification = IntPtr.Zero;
        }
        timer?.Stop();
        timer = null;
    }

    /// A click, key press or scroll in Keystead counts as using it, unless the time without
    /// using it was up already and the next check hadn't come yet: then Keystead locks, as
    /// the check would have, and the input goes nowhere. Returns whether to pass it on.
    internal bool Used()
    {
        var now = clock();
        var limit = Limit;
        var wasUp = limit > TimeSpan.Zero && now - lastUse >= limit;
        lastUse = now;
        if (!wasUp || model.Phase != Phase.Unlocked)
        {
            return true;
        }
        model.LockBecauseAway();
        return false;
    }

    /// Locks once Keystead has gone unused for long enough: asked every 15 seconds.
    internal void Check()
    {
        var unused = clock() - lastUse;
        if (testing)
        {
            Console.Error.WriteLine($"auto-lock: unused {(int)unused.TotalSeconds} s, phase {model.Phase}");
        }
        var limit = Limit;
        if (limit > TimeSpan.Zero && unused >= limit)
        {
            model.LockBecauseAway();
        }
    }

    private void PreProcessInput(object sender, PreProcessInputEventArgs e)
    {
        var input = e.StagingItem.Input.RoutedEvent;
        if ((input == Keyboard.PreviewKeyDownEvent || input == Mouse.PreviewMouseDownEvent
                || input == Mouse.PreviewMouseWheelEvent)
            && !Used())
        {
            e.Cancel();
        }
    }

    private void SessionSwitched(object? sender, SessionSwitchEventArgs e)
    {
        if (e.Reason is SessionSwitchReason.SessionLock or SessionSwitchReason.ConsoleDisconnect
            or SessionSwitchReason.RemoteDisconnect)
        {
            Away();
        }
    }

    private void PowerModeChanged(object? sender, PowerModeChangedEventArgs e)
    {
        if (e.Mode == PowerModes.Suspend)
        {
            Away();
        }
    }

    /// The display turning off: Windows says so to the windows that asked, with the new
    /// state (0 off, 1 on, 2 dimmed) after the setting's GUID and the data's length.
    private IntPtr WindowMessage(IntPtr window, int message, IntPtr wParam, IntPtr lParam, ref bool handled)
    {
        const int PowerBroadcast = 0x0218;
        const int PowerSettingChange = 0x8013;
        if (message == PowerBroadcast && wParam == PowerSettingChange && lParam != IntPtr.Zero
            && Marshal.PtrToStructure<Guid>(lParam) == ConsoleDisplayState
            && Marshal.ReadInt32(lParam, 20) == 0)
        {
            if (testing)
            {
                Console.Error.WriteLine("auto-lock: the display turned off");
            }
            Away();
        }
        return IntPtr.Zero;
    }

    /// System events come on their own thread.
    private void Away() => Application.Current?.Dispatcher.Invoke(model.LockBecauseAway);

    [LibraryImport("user32.dll", SetLastError = true)]
    private static partial IntPtr RegisterPowerSettingNotification(IntPtr recipient, in Guid setting, int flags);

    [LibraryImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static partial bool UnregisterPowerSettingNotification(IntPtr handle);
}
