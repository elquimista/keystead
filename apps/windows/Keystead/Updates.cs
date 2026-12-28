using System.ComponentModel;
using System.Diagnostics;
using System.IO;
using System.IO.Compression;
using System.Reflection;
using System.Runtime.CompilerServices;
using System.Runtime.InteropServices;
using System.Text.Json;
using System.Windows.Threading;
using Keystead.Core;
using Microsoft.Win32;

namespace Keystead;

/// Updates, as the Mac app's (which uses Sparkle): whether a newer Keystead is out for this
/// PC's processor, from the latest release's signed feed, once a day on its own (unless
/// turned off on the account page) or when asked there; and installing it.
///
/// Install and restart downloads the release's installer, for a Keystead installed with it,
/// or its portable zip, which the core keeps only if it's the file the release key signed
/// for; checks it's the version it should be; and quits, as the icon's Quit does, which asks
/// about anything being edited. As Keystead quits, an installed one runs the new installer
/// without its pages, which opens Keystead again once it's done; a portable one puts the new
/// Keystead.exe in its own place and starts it. Cancelled at the question about editing, the
/// update is installed when Keystead next quits.
internal sealed class Updates : INotifyPropertyChanged
{
    private static readonly TimeSpan Interval = TimeSpan.FromDays(1);

    /// This app's version, as GitHub's releases number them: 0.36.0, also for 0.36.0-rc.1,
    /// as the Mac app's own version carries only the numbers.
    public static string Current { get; } = (typeof(Updates).Assembly
        .GetCustomAttribute<AssemblyInformationalVersionAttribute>()?.InformationalVersion ?? "0")
        .Split('-', '+')[0];

    private static bool Arm64 => RuntimeInformation.ProcessArchitecture == Architecture.Arm64;

    /// What's kept between launches, in `updates.json` beside the account's files: nothing
    /// secret, and it stays when Keystead is removed from the PC, as the Mac's settings do.
    private sealed record Saved(bool Automatic, DateTimeOffset? LastChecked, Found? Found, string? Dismissed);
    private sealed record Found(string Version, string Page);

    private static readonly JsonSerializerOptions Json = new()
    {
        PropertyNamingPolicy = JsonNamingPolicy.SnakeCaseLower,
        WriteIndented = true,
    };
    private static string SavedPath => Path.Combine(AppIdentity.Folder, "updates.json");

    /// Where an update waits between its download and Keystead quitting: `%TEMP%\Keystead update`.
    private static string DownloadFolder => Path.Combine(Path.GetTempPath(), $"{AppIdentity.Name} update");

    private bool automatic = true;
    private DateTimeOffset? lastChecked;
    private Found? available;
    private bool isChecking;
    private string? failure;
    /// The version whose notice was closed: it stays closed until a newer one is out.
    private string? dismissed;
    private DispatcherTimer? hourly;
    /// Keeps "Checked 5 minutes ago" current while the account page is open.
    private readonly DispatcherTimer ticking = new() { Interval = TimeSpan.FromSeconds(30) };
    // A property, as Release builds never set it: only the demo does.
    private bool IsDemo { get; set; }

    /// A download under way: how far it's got, and the relay its Stop goes through.
    private JobRelay? downloading;
    private ulong downloaded;
    private ulong downloadTotal;
    /// An update downloaded and checked, installed as Keystead quits.
    private sealed record Prepared(string Version, bool Portable, string File);
    private Prepared? prepared;

    /// Quits Keystead as the icon's Quit does, asking about anything being edited; the app
    /// sets it.
    public Action? Quit { get; set; }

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
                if (saved.Found is { } found && IsNewer(found.Version) && IsReleaseLink(found.Page))
                {
                    available = found;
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
    public string? Available => available?.Version;
    public bool IsChecking => isChecking;
    public bool IsDownloading => downloading is not null;
    /// Downloaded and checked: installed as Keystead quits.
    public bool IsReady => prepared is not null;
    /// Whether the window mentions it: an update is out and its notice wasn't closed, or it's
    /// on its way in.
    public bool ShowsNotice => available is { } update && (update.Version != dismissed || IsDownloading || IsReady);

    public string NoticeText => available is not { } update ? ""
        : IsDownloading ? $"Downloading {AppIdentity.Name} {update.Version}… {Percent}"
        : IsReady ? $"{AppIdentity.Name} {update.Version} is ready to install."
        : $"{AppIdentity.Name} {update.Version} is available.";

    /// What the buttons that install it say.
    public string InstallLabel => IsDownloading ? "Stop" : IsReady ? "Restart now" : "Install and restart";

    private string Percent => downloadTotal == 0 ? "" : $"{downloaded * 100 / downloadTotal}%";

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
        : available is { } update ? (IsDownloading ? $"Downloading {AppIdentity.Name} {update.Version}"
            : IsReady ? $"{AppIdentity.Name} {update.Version} is ready to install"
            : $"{AppIdentity.Name} {update.Version} is available")
        : failure is not null ? "Couldn't check for updates"
        : lastChecked is not null ? $"{AppIdentity.Name} is up to date"
        : "Not checked yet";

    public string StatusDetail =>
        isChecking ? "Asking GitHub for the latest release."
        : IsDownloading ? $"{Megabytes(downloaded)} of {Megabytes(downloadTotal)}. It's installed only if it's the file Keystead's release signed."
        : IsReady ? $"It's installed when {AppIdentity.Name} quits; Restart now installs it at once."
        : failure is not null ? failure
        : available is not null ? $"You have {Current}. Install and restart downloads it from GitHub, checks it's the file Keystead's release signed, and installs it; {AppIdentity.Name} closes and opens again."
        : lastChecked is { } checkedAt ? $"Version {Current}, checked {Ago(checkedAt)}." : $"Version {Current}.";

    public bool StatusIsFailure => !isChecking && !IsDownloading && failure is not null;

    /// The same on one line, for the pages without the account page: welcome and locked. What
    /// failed without its details, "Couldn't reach GitHub.", as those run to several lines.
    public string Line =>
        isChecking ? StatusTitle
        : StatusIsFailure ? Sentence(StatusDetail.Split(": ")[0])
        : available is not null ? NoticeText
        : lastChecked is not null ? $"{StatusTitle}. {StatusDetail}"
        : $"{AppIdentity.Name} {Current}";

    /// What the line's link does; none while it checks.
    public string LineAction =>
        isChecking ? "" : available is not null ? InstallLabel : StatusIsFailure ? "Try again" : "Check for updates";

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
        if (!automatic || isChecking || IsDownloading || IsDemo || hourly is null)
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
        if (!isChecking && !IsDownloading && !IsDemo)
        {
            await CheckAsync();
        }
    }

    /// Install and restart: downloads and checks the update, then quits to install it; Stop
    /// while it downloads; Restart now once it's ready.
    public async Task InstallAsync()
    {
        if (downloading is { } relay)
        {
            relay.Stop();
            return;
        }
        if (prepared is not null)
        {
            Quit?.Invoke();
            return;
        }
        if (available is not { } update || isChecking || IsDemo)
        {
            return;
        }
        var portable = !IsInstalled();
        var name = $"Keystead-{update.Version}-windows-{(Arm64 ? "arm64" : "x64")}{(portable ? ".zip" : "-setup.exe")}";
        var dispatcher = Dispatcher.CurrentDispatcher;
        relay = new JobRelay((done, total) => dispatcher.BeginInvoke(() =>
        {
            downloaded = done;
            downloadTotal = total;
            NotifyStatus();
        }));
        downloading = relay;
        downloaded = 0;
        downloadTotal = 0;
        failure = null;
        NotifyStatus();
        string? file = null;
        try
        {
            if (Directory.Exists(DownloadFolder))
            {
                Directory.Delete(DownloadFolder, recursive: true);
            }
            Directory.CreateDirectory(DownloadFolder);
            file = Path.Combine(DownloadFolder, name);
            var current = Current;
            var arm64 = Arm64;
            var to = file;
            var version = await Task.Run(() => KeysteadFfiMethods.DownloadWindowsAppUpdate(current, arm64, portable, to, relay));
            if (version is null)
            {
                // Nothing newer now, as when the release was withdrawn.
                available = null;
                Save();
                return;
            }
            var ready = portable ? await Task.Run(() => ExtractExe(to, version)) : to;
            CheckVersion(ready, version);
            prepared = new Prepared(version, portable, ready);
            NotifyStatus();
            Quit?.Invoke();
        }
        catch (Exception error)
        {
            // Stopped: nothing to say.
            failure = relay.Stopped ? null : Sentence(error is CoreException ? AppModel.Describe(error) : error.Message);
            prepared = null;
            ForgetDownload(file);
        }
        finally
        {
            downloading = null;
            NotifyStatus();
        }
    }

    /// As Keystead quits: installs the update downloaded and checked before, if there is one;
    /// not as Windows shuts down or signs out, when it's left for the next check.
    public void FinishInstall(bool windowsEnding)
    {
        if (prepared is not { } ready)
        {
            return;
        }
        prepared = null;
        if (windowsEnding)
        {
            return;
        }
        try
        {
            if (ready.Portable)
            {
                // A running exe can't be replaced, but can be renamed: it's deleted once the new
                // one starts.
                var exe = Environment.ProcessPath ?? throw new InvalidOperationException("no exe");
                var old = exe + ".old";
                if (File.Exists(old))
                {
                    File.Delete(old);
                }
                File.Move(exe, old);
                try
                {
                    File.Move(ready.File, exe);
                }
                catch
                {
                    File.Move(old, exe);
                    throw;
                }
                var start = new ProcessStartInfo(exe) { UseShellExecute = false };
                start.ArgumentList.Add("--after-update");
                start.ArgumentList.Add(Environment.ProcessId.ToString());
                Process.Start(start);
            }
            else
            {
                // Without its pages; it closes this Keystead first if it hasn't yet (see
                // Keystead.iss), and opens the new one when it's done.
                var start = new ProcessStartInfo(ready.File) { UseShellExecute = false };
                foreach (var argument in new[] { "/SILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/relaunch=yes" })
                {
                    start.ArgumentList.Add(argument);
                }
                Process.Start(start);
            }
        }
        catch (Exception error) when (error is IOException or UnauthorizedAccessException
            or InvalidOperationException or System.ComponentModel.Win32Exception)
        {
            // Keystead is quitting, so there's nowhere to say so; the next check offers the
            // update again.
        }
    }

    /// As a portable Keystead that just put this one in its place quits: its old exe, and
    /// any download left over.
    public static void CleanUp()
    {
        try
        {
            if (Environment.ProcessPath is { } exe && File.Exists(exe + ".old"))
            {
                File.Delete(exe + ".old");
            }
            if (Directory.Exists(DownloadFolder))
            {
                Directory.Delete(DownloadFolder, recursive: true);
            }
        }
        catch (Exception error) when (error is IOException or UnauthorizedAccessException)
        {
            // Still in use, as by the installer that just opened this one: next time.
        }
    }

    /// Whether this Keystead was installed with its setup: its folder is the one the setup's
    /// entry in Settings › Apps names. Otherwise it's the portable exe, kept wherever you put it.
    private static bool IsInstalled()
    {
        using var entry = Registry.CurrentUser.OpenSubKey(
            $@"Software\Microsoft\Windows\CurrentVersion\Uninstall\{AppIdentity.SetupId}_is1");
        if (entry?.GetValue("InstallLocation") is not string location || Environment.ProcessPath is not { } exe)
        {
            return false;
        }
        return string.Equals(Path.GetFullPath(location).TrimEnd('\\'), Path.GetDirectoryName(Path.GetFullPath(exe)),
            StringComparison.OrdinalIgnoreCase);
    }

    /// The portable zip's Keystead.exe, put beside this one as Keystead.exe.new to take its
    /// place as Keystead quits.
    private static string ExtractExe(string zip, string version)
    {
        var exe = Environment.ProcessPath ?? throw new InvalidOperationException("Keystead doesn't know where its exe is.");
        var next = exe + ".new";
        using (var archive = ZipFile.OpenRead(zip))
        {
            var entry = archive.GetEntry("Keystead.exe")
                ?? throw new InvalidDataException($"The release's zip for {version} has no Keystead.exe.");
            try
            {
                entry.ExtractToFile(next, overwrite: true);
            }
            catch (UnauthorizedAccessException)
            {
                throw new UnauthorizedAccessException(
                    $"Keystead can't write to {Path.GetDirectoryName(exe)}, so it can't replace itself there. "
                    + "Download the new version from its page, or keep Keystead in a folder of your own.");
            }
        }
        File.Delete(zip);
        return next;
    }

    /// The file says it's `version`, as the signed feed did: a release's own file for an older
    /// version, signed then, doesn't stand in for it.
    private static void CheckVersion(string file, string version)
    {
        // Setup's is padded with spaces.
        var said = FileVersionInfo.GetVersionInfo(file).FileVersion?.Trim();
        if (!Version.TryParse(said, out var found) || !Version.TryParse(version, out var expected)
            || (found.Major, found.Minor, found.Build) != (expected.Major, expected.Minor, expected.Build))
        {
            File.Delete(file);
            throw new InvalidDataException($"The download says it's version {said}, not {version}, so it wasn't installed.");
        }
    }

    private static void ForgetDownload(string? file)
    {
        try
        {
            if (file is not null && File.Exists(file))
            {
                File.Delete(file);
            }
            if (Environment.ProcessPath is { } exe && File.Exists(exe + ".new"))
            {
                File.Delete(exe + ".new");
            }
        }
        catch (Exception error) when (error is IOException or UnauthorizedAccessException)
        {
        }
    }

    /// Opens the release's page in the browser: what changed.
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

    /// Whether a link is one of this repository's release pages. The core checks the feed's
    /// as it reads it; this checks it again where it comes back from `updates.json`.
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
            var arm64 = Arm64;
            var update = await Task.Run(() => KeysteadFfiMethods.CheckForWindowsAppUpdate(current, arm64));
            failure = null;
            available = update is { } found ? new Found(found.Version, found.Page) : null;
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
        try
        {
            Directory.CreateDirectory(AppIdentity.Folder);
            var temporary = SavedPath + ".tmp";
            File.WriteAllText(temporary, JsonSerializer.Serialize(new Saved(automatic, lastChecked, available, dismissed), Json));
            File.Move(temporary, SavedPath, overwrite: true);
        }
        catch (Exception error) when (error is IOException or UnauthorizedAccessException)
        {
            // Checking again tomorrow, or sooner, costs nothing.
        }
    }

    /// "couldn't reach GitHub: …" as "Couldn't reach GitHub: ….".
    internal static string Sentence(string reason)
    {
        var sentence = reason.Length > 0 ? char.ToUpperInvariant(reason[0]) + reason[1..] : reason;
        return sentence.EndsWith('.') ? sentence : sentence + ".";
    }

    private static string Megabytes(ulong bytes) => $"{bytes / 1_048_576.0:0.0} MB";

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
        Notify(nameof(IsDownloading));
        Notify(nameof(IsReady));
        Notify(nameof(Available));
        Notify(nameof(ShowsNotice));
        Notify(nameof(NoticeText));
        Notify(nameof(InstallLabel));
        Notify(nameof(StatusTitle));
        Notify(nameof(StatusDetail));
        Notify(nameof(StatusIsFailure));
    }

    private void Notify([CallerMemberName] string name = "") =>
        PropertyChanged?.Invoke(this, new PropertyChangedEventArgs(name));

#if DEBUG
    internal enum DemoState { Available, UpToDate, Failed, Checking, Unchecked, Downloading }

    /// Demo and snapshots: what a check might have found, without asking GitHub or saving.
    public void ShowDemo(DemoState state = DemoState.Available)
    {
        IsDemo = true;
        available = state is DemoState.Available or DemoState.Downloading
            ? new Found("0.37.0", "https://github.com/elquimista/keystead/releases/tag/v0.37.0")
            : null;
        failure = state == DemoState.Failed ? Sentence("couldn't reach GitHub: the network is offline") : null;
        isChecking = state == DemoState.Checking;
        downloading = state == DemoState.Downloading ? new JobRelay((_, _) => { }) : null;
        downloaded = 19_293_798;
        downloadTotal = 47_799_606;
        dismissed = null;
        lastChecked = state == DemoState.Unchecked ? null : DateTimeOffset.Now.AddMinutes(-5);
        NotifyStatus();
    }

    /// `--updatetest <base> <key> [--install]`: checks a test server's feed, signed with a test
    /// key, rather than the releases', and with --install installs what it finds as Install and
    /// restart does, saying what happened on standard output. Debug builds only, as is the
    /// core's test source.
    public async Task TestAsync(bool install)
    {
        await CheckAsync();
        Console.WriteLine($"update test: {StatusTitle}. {StatusDetail}");
        if (install && available is not null)
        {
            Console.WriteLine($"update test: installing as {(IsInstalled() ? "an installed" : "a portable")} Keystead");
            await InstallAsync();
            Console.WriteLine($"update test: {StatusTitle}. {StatusDetail}");
        }
    }
#endif
}
