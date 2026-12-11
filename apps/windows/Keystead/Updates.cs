using System.ComponentModel;
using System.Diagnostics;
using System.IO;
using System.Reflection;
using System.Runtime.CompilerServices;
using System.Runtime.InteropServices;
using System.Text.Json;
using System.Windows.Threading;
using Keystead.Core;

namespace Keystead;

/// Whether a newer Keystead is out, from this repository's latest GitHub release with the
/// Windows app for this PC's processor, as the Mac app's Updates: once a day on its own
/// (unless turned off on the account page), or when asked there. Nothing is downloaded or
/// installed; Download opens the release's page, which has the app and what changed.
internal sealed class Updates : INotifyPropertyChanged
{
    private static readonly TimeSpan Interval = TimeSpan.FromDays(1);

    /// This app's version, as GitHub's releases number them: 0.36.0, also for 0.36.0-rc.1,
    /// as the Mac app's own version carries only the numbers.
    public static string Current { get; } = (typeof(Updates).Assembly
        .GetCustomAttribute<AssemblyInformationalVersionAttribute>()?.InformationalVersion ?? "0")
        .Split('-', '+')[0];

    /// What's kept between launches, in `updates.json` beside the account's files: nothing
    /// secret, and it stays when Keystead is removed from the PC, as the Mac's settings do.
    private sealed record Saved(bool Automatic, DateTimeOffset? LastChecked, Found? Found, string? Dismissed);
    private sealed record Found(string Version, string Page, string Download);

    private static readonly JsonSerializerOptions Json = new()
    {
        PropertyNamingPolicy = JsonNamingPolicy.SnakeCaseLower,
        WriteIndented = true,
    };
    private static string SavedPath => Path.Combine(AppIdentity.Folder, "updates.json");

    private bool automatic = true;
    private DateTimeOffset? lastChecked;
    private AppUpdate? available;
    private bool isChecking;
    private string? failure;
    /// The version whose notice was closed: it stays closed until a newer one is out.
    private string? dismissed;
    private DispatcherTimer? hourly;
    /// Keeps "Checked 5 minutes ago" current while the account page is open.
    private readonly DispatcherTimer ticking = new() { Interval = TimeSpan.FromSeconds(30) };
    // A property, as Release builds never set it: only the demo does.
    private bool IsDemo { get; set; }

    public Updates()
    {
        try
        {
            if (File.Exists(SavedPath)
                && JsonSerializer.Deserialize<Saved>(File.ReadAllText(SavedPath), Json) is { } saved)
            {
                automatic = saved.Automatic;
                lastChecked = saved.LastChecked;
                dismissed = saved.Dismissed;
                // Checked again as read: anything running as you can change the file.
                if (saved.Found is { } found && IsNewer(found.Version)
                    && IsReleaseLink(found.Page) && IsReleaseLink(found.Download))
                {
                    available = new AppUpdate(found.Version, found.Page, found.Download);
                }
            }
        }
        catch (Exception error) when (error is IOException or JsonException or UnauthorizedAccessException)
        {
            // Starts afresh: the next check writes it again.
        }
        ticking.Tick += (_, _) => Notify(nameof(StatusDetail));
        ticking.Start();
    }

    public event PropertyChangedEventHandler? PropertyChanged;

    /// The newer version the last check found, kept across launches until it's installed.
    public AppUpdate? Available => available;
    public bool IsChecking => isChecking;
    /// Whether the window mentions it: an update is out and its notice wasn't closed.
    public bool ShowsNotice => available is { } update && update.Version != dismissed;
    public string NoticeText => available is { } update ? $"{AppIdentity.Name} {update.Version} is available." : "";

    /// Whether to check once a day on its own.
    public bool Automatic
    {
        get => automatic;
        set
        {
            if (automatic == value)
            {
                return;
            }
            automatic = value;
            Save();
            Notify();
            if (value)
            {
                _ = CheckIfDueAsync();
            }
        }
    }

    /// What the last check found, as Windows Update says it.
    public string StatusTitle =>
        isChecking ? "Checking for updates…"
        : available is { } update ? $"{AppIdentity.Name} {update.Version} is available"
        : failure is not null ? "Couldn't check for updates"
        : lastChecked is not null ? $"{AppIdentity.Name} is up to date"
        : "Not checked yet";

    public string StatusDetail =>
        isChecking ? "Asking GitHub for the latest release."
        : available is not null ? $"You have {Current}. Its page has the app and what changed."
        : failure ?? (lastChecked is { } checkedAt ? $"Version {Current}, checked {Ago(checkedAt)}." : $"Version {Current}.");

    public bool StatusIsFailure => !isChecking && available is null && failure is not null;

    /// Checks a little after the window opens, then whenever a day has passed since the
    /// last check: asked hourly, and when you come back to the window.
    public void StartAutomaticChecks()
    {
        if (hourly is not null)
        {
            return;
        }
        hourly = new DispatcherTimer { Interval = TimeSpan.FromSeconds(10) };
        hourly.Tick += async (_, _) =>
        {
            hourly.Interval = TimeSpan.FromHours(1);
            await CheckIfDueAsync();
        };
        hourly.Start();
    }

    /// Checks if checking on its own is on and a day has passed since the last check. A
    /// failure is tried again within the hour; only the account page says so.
    public async Task CheckIfDueAsync()
    {
        if (!automatic || isChecking || IsDemo || hourly is null)
        {
            return;
        }
        if (lastChecked is { } checkedAt && DateTimeOffset.Now - checkedAt < Interval)
        {
            return;
        }
        await CheckAsync();
    }

    /// From the account page, which shows what it found, or why it couldn't check.
    public async Task CheckNowAsync()
    {
        if (!isChecking && !IsDemo)
        {
            await CheckAsync();
        }
    }

    /// Opens the release's page in the browser.
    public void OpenPage()
    {
        if (available is { } update && IsReleaseLink(update.Page))
        {
            Process.Start(new ProcessStartInfo(update.Page) { UseShellExecute = true });
        }
    }

    /// Closes the notice until a newer version than this one is out.
    public void Dismiss()
    {
        if (available is { } update)
        {
            dismissed = update.Version;
            Save();
            Notify(nameof(ShowsNotice));
        }
    }

    /// Whether a link is one of this repository's release pages or downloads. The core
    /// checks GitHub's answer as it reads it; this checks the links again where they come
    /// back from `updates.json`.
    public static bool IsReleaseLink(string link) =>
        Uri.TryCreate(link, UriKind.Absolute, out var uri)
        && uri.Scheme == Uri.UriSchemeHttps
        && uri.Host == "github.com"
        && uri.IsDefaultPort
        && uri.UserInfo.Length == 0
        && uri.AbsolutePath.StartsWith("/elquimista/keystead/releases/", StringComparison.Ordinal)
        && !uri.Segments.Any(segment => segment.TrimEnd('/') == "..");

    private async Task CheckAsync()
    {
        isChecking = true;
        NotifyStatus();
        try
        {
            var current = Current;
            var arm64 = RuntimeInformation.ProcessArchitecture == Architecture.Arm64;
            var update = await Task.Run(() => KeysteadFfiMethods.CheckForWindowsAppUpdate(current, arm64));
            failure = null;
            available = update;
            lastChecked = DateTimeOffset.Now;
            Save();
        }
        catch (Exception error)
        {
            failure = Sentence(AppModel.Describe(error));
        }
        finally
        {
            isChecking = false;
            NotifyStatus();
        }
    }

    private void Save()
    {
        if (IsDemo)
        {
            return;
        }
        var found = available is { } update ? new Found(update.Version, update.Page, update.Download) : null;
        try
        {
            Directory.CreateDirectory(AppIdentity.Folder);
            var temporary = SavedPath + ".tmp";
            File.WriteAllText(temporary, JsonSerializer.Serialize(new Saved(automatic, lastChecked, found, dismissed), Json));
            File.Move(temporary, SavedPath, overwrite: true);
        }
        catch (Exception error) when (error is IOException or UnauthorizedAccessException)
        {
            // Checking again tomorrow, or sooner, costs nothing.
        }
    }

    /// "couldn't reach GitHub: …" as "Couldn't reach GitHub: ….".
    private static string Sentence(string reason)
    {
        var sentence = reason.Length > 0 ? char.ToUpperInvariant(reason[0]) + reason[1..] : reason;
        return sentence.EndsWith('.') ? sentence : sentence + ".";
    }

    /// "just now", "5 minutes ago", "3 hours ago", "2 days ago".
    private static string Ago(DateTimeOffset when)
    {
        var elapsed = DateTimeOffset.Now - when;
        static string Count(int count, string unit) => count == 1 ? $"1 {unit} ago" : $"{count} {unit}s ago";
        return elapsed.TotalMinutes < 1 ? "just now"
            : elapsed.TotalHours < 1 ? Count((int)elapsed.TotalMinutes, "minute")
            : elapsed.TotalDays < 1 ? Count((int)elapsed.TotalHours, "hour")
            : Count((int)elapsed.TotalDays, "day");
    }

    /// Whether `version` is newer than this app's, comparing the numbers ("0.13.10" is newer
    /// than "0.13.9").
    private static bool IsNewer(string version) =>
        Version.TryParse(version, out var found) && Version.TryParse(Current, out var running) && found > running;

    private void NotifyStatus()
    {
        Notify(nameof(IsChecking));
        Notify(nameof(Available));
        Notify(nameof(ShowsNotice));
        Notify(nameof(NoticeText));
        Notify(nameof(StatusTitle));
        Notify(nameof(StatusDetail));
        Notify(nameof(StatusIsFailure));
    }

    private void Notify([CallerMemberName] string name = "") =>
        PropertyChanged?.Invoke(this, new PropertyChangedEventArgs(name));

#if DEBUG
    internal enum DemoState { Available, UpToDate, Failed, Checking, Unchecked }

    /// Demo and snapshots: what a check might have found, without asking GitHub or saving.
    public void ShowDemo(DemoState state = DemoState.Available)
    {
        IsDemo = true;
        available = state == DemoState.Available
            ? new AppUpdate(
                "0.37.0",
                "https://github.com/elquimista/keystead/releases/tag/v0.37.0",
                "https://github.com/elquimista/keystead/releases/download/v0.37.0/Keystead-0.37.0-windows-x64.zip")
            : null;
        failure = state == DemoState.Failed ? Sentence("couldn't reach GitHub: the network is offline") : null;
        isChecking = state == DemoState.Checking;
        dismissed = null;
        lastChecked = state == DemoState.Unchecked ? null : DateTimeOffset.Now.AddMinutes(-5);
        NotifyStatus();
    }
#endif
}
