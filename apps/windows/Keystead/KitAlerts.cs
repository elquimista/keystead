using System.IO;
using System.Runtime.InteropServices;
using System.Text.Json;
using System.Windows;
using System.Windows.Threading;
using Keystead.Core;
using Microsoft.Win32;
using Windows.Data.Xml.Dom;
using Windows.UI.Notifications;

namespace Keystead;

/// Tells the person when a device was added to their account with its Recovery Kit, with a
/// Windows notification, also while Keystead is locked: every minute it asks the server with
/// this PC's check token, which opens nothing else (`LockedKitDevices`), locked or not, as
/// the unlocked window syncs only when it comes to the front, and it tells after each sync.
/// Each device is told about once on this PC; while the person is looking at the unlocked
/// window, the notice there says it instead. As the Mac's KitAlerts, which asks only while
/// locked: the Mac's unlocked window waits on the server.
internal sealed class KitAlerts
{
    private static readonly TimeSpan Interval = TimeSpan.FromMinutes(1);
    private static string ToldPath => Path.Combine(AppIdentity.Folder, "kit-devices-told.json");

    /// Who the notifications are from, as Windows shows them: this build's own app id, so a
    /// Debug build's are "Keystead Dev".
#if DEBUG
    private const string AppId = "io.github.elquimista.Keystead.Dev";
#else
    private const string AppId = "io.github.elquimista.Keystead";
#endif

    private readonly AppModel model;
    private readonly Window window;
    private readonly DispatcherTimer timer = new() { Interval = TimeSpan.FromSeconds(20) };
    private bool checking;

    public KitAlerts(AppModel model, Window window)
    {
        this.model = model;
        this.window = window;
        model.KitDevicesChanged += Tell;
        timer.Tick += async (_, _) =>
        {
            timer.Interval = Interval;
            await CheckAsync();
        };
    }

    /// Asks soon after the window opens, then every minute, locked or not.
    public void Start() => timer.Start();

    /// Asks the server, without unlocking, which devices the kit added.
    private async Task CheckAsync()
    {
        if (checking || model.ProfilePath is not { } path)
        {
            return;
        }
        checking = true;
        try
        {
            var devices = await Task.Run(() => KeysteadFfiMethods.LockedKitDevices(path));
            if (devices is not null)
            {
                Tell(devices);
            }
        }
        catch (Exception)
        {
            // Offline, or the server's away: asked again in a minute.
        }
        finally
        {
            checking = false;
        }
    }

    /// Tells about each device not told about yet: in a notification, unless the person is
    /// looking at the unlocked window, whose notice says it. Ones the server no longer lists
    /// are forgotten.
    private void Tell(IReadOnlyList<AccountDevice> devices)
    {
        var listed = devices.Select(device => device.DeviceId).ToHashSet();
        var told = ReadTold();
        told.IntersectWith(listed);
        var fresh = devices.Where(device => !told.Contains(device.DeviceId)).ToList();
        told.UnionWith(fresh.Select(device => device.DeviceId));
        WriteTold(told);
        if (fresh.Count == 0 || (window.IsActive && model.Phase == Phase.Unlocked))
        {
            return;
        }
        foreach (var device in fresh)
        {
            Show(device);
        }
    }

    private void Show(AccountDevice device)
    {
        try
        {
            Register();
            var name = device.Name.Length > 0 ? $"“{device.Name}”" : "A device";
            var body = $"{name} was added to your account{When(device)}. If it wasn't you, open {AppIdentity.Name} "
                + "to remove it: whoever added it has your kit's words.";
            var xml = new XmlDocument();
            xml.LoadXml("<toast><visual><binding template=\"ToastGeneric\"><text/><text/></binding></visual></toast>");
            var texts = xml.GetElementsByTagName("text");
            texts[0].AppendChild(xml.CreateTextNode("A device was added with your Recovery Kit"));
            texts[1].AppendChild(xml.CreateTextNode(body));
            var toast = new ToastNotification(xml) { Tag = device.DeviceId[..Math.Min(16, device.DeviceId.Length)], Group = "kit" };
            // A click brings the window to the front; the notice is there once it's unlocked.
            toast.Activated += (_, _) => window.Dispatcher.Invoke(() =>
            {
                if (window.WindowState == WindowState.Minimized)
                {
                    window.WindowState = WindowState.Normal;
                }
                window.Show();
                window.Activate();
            });
            ToastNotificationManager.CreateToastNotifier(AppId).Show(toast);
        }
        catch (Exception)
        {
            // Notifications off, or Windows without them: the notice in the window still says it.
        }
    }

    /// " today at 2:02 PM", " yesterday at 9:15 AM", " on 12/3/2026 at 6:40 PM".
    public static string When(AccountDevice device)
    {
        if (device.AddedAt is not { } at)
        {
            return "";
        }
        var added = DateTimeOffset.FromUnixTimeSeconds(at).LocalDateTime;
        return added.Date == DateTime.Today ? $" today at {added:t}"
            : added.Date == DateTime.Today.AddDays(-1) ? $" yesterday at {added:t}"
            : $" on {added:d} at {added:t}";
    }

    /// Names this app to Windows for its notifications, as an app that isn't installed from a
    /// package does: its id under the current user's classes, with its name and icon, and the
    /// process's own id, so the notifications are this app's.
    private static void Register()
    {
        Directory.CreateDirectory(AppIdentity.Folder);
        var icon = Path.Combine(AppIdentity.Folder, "notification-icon.png");
        if (!File.Exists(icon))
        {
            var resource = Application.GetResourceStream(new Uri("pack://application:,,,/Assets/AppIcon.png"));
            if (resource is not null)
            {
                using var file = File.Create(icon);
                resource.Stream.CopyTo(file);
            }
        }
        using (var key = Registry.CurrentUser.CreateSubKey($@"Software\Classes\AppUserModelId\{AppId}"))
        {
            key.SetValue("DisplayName", AppIdentity.Name);
            if (File.Exists(icon))
            {
                key.SetValue("IconUri", icon);
            }
        }
        SetCurrentProcessExplicitAppUserModelID(AppId);
    }

    private static HashSet<string> ReadTold()
    {
        try
        {
            return File.Exists(ToldPath)
                ? JsonSerializer.Deserialize<HashSet<string>>(File.ReadAllText(ToldPath)) ?? []
                : [];
        }
        catch (Exception error) when (error is IOException or JsonException or UnauthorizedAccessException)
        {
            return [];
        }
    }

    private static void WriteTold(HashSet<string> told)
    {
        try
        {
            Directory.CreateDirectory(AppIdentity.Folder);
            File.WriteAllText(ToldPath, JsonSerializer.Serialize(told.Order().ToList()));
        }
        catch (Exception error) when (error is IOException or UnauthorizedAccessException)
        {
            // Told again next time, at worst.
        }
    }

    [DllImport("shell32.dll", CharSet = CharSet.Unicode, PreserveSig = false)]
    private static extern void SetCurrentProcessExplicitAppUserModelID(string appId);

#if DEBUG
    /// `--kitalerttest` (Debug builds): shows a made-up notification right away, to see it.
    public void ShowTest() => Show(new AccountDevice(
        "00000000-0000-4000-8000-0000000000d3", "MacBook Pro",
        new DateTimeOffset(DateTime.Today.AddHours(14).AddMinutes(2)).ToUnixTimeSeconds(), false, "kit", false));
#endif
}
