using System.Diagnostics;
using System.IO;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Windows;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using System.Windows.Threading;
using Keystead.Core;

namespace Keystead;

/// Opens the window, or with these arguments runs without one and quits:
///
///   Keystead.exe --check <server> <setup code>   claims a new server with a sign-in key in
///                                                the TPM and checks the core end to end,
///                                                printing each step (exit code 1 if one fails)
///   Keystead.exe --snapshot <file.png> [page] [options]
///                                                draws the window to a picture: the page
///                                                it opens on, or another (welcome,
///                                                jointeam, newserver, locked, working;
///                                                unlocked shows the demo's logins, in
///                                                Debug builds; recover, recoverwithhelp,
///                                                waitingforowner, addthispc,
///                                                addingthispc). Options: dark, light,
///                                                narrow, collapsed, account, member,
///                                                recovering, reveal, kit, aftersetup,
///                                                words, typed, approved, printpage,
///                                                adddevice, joined, kitdevice,
///                                                renamedevice, devices (the account
///                                                page scrolled to them),
///                                                section=<name>, select=<login>,
///                                                follow=<a related login> (and back,
///                                                mouseback, mouseforward),
///                                                search=<text>, end (the account page
///                                                scrolled to its foot), update=<available,
///                                                uptodate, failed, checking or
///                                                unchecked>, and editing's options (see
///                                                MainWindow.ShowDemoEditingAsync), History's
///                                                (ShowDemoHistoryAsync) or Recently
///                                                deleted's (ShowDemoDeletedAsync), in Debug
///                                                builds
///   Keystead.exe --kitalerttest                  shows a made-up notification about a
///                                                device added with the Recovery Kit (Debug
///                                                builds only)
///   Keystead.exe --editcheck                     adds, edits, moves, archives and deletes
///                                                the demo's logins as the window would,
///                                                printing each step (Debug builds only)
///   Keystead.exe --nohello                       runs as on a PC without Windows Hello,
///                                                to try the Keystead password alone
///                                                (Debug builds only)
///   Keystead.exe --notpm [tooold|notready]       runs as on a PC without a TPM, or with one
///                                                Keystead can't use, to try setting up and
///                                                unlocking without it (Debug builds only)
///   Keystead.exe --notpmcheck <server> <setup code>
///                                                with a throwaway server whose owner's change
///                                                waits a few seconds: sets up, unlocks, changes
///                                                the password and the Recovery Kit, joins and
///                                                signs out as on PCs without a TPM (Debug
///                                                builds only; NoTpmCheck)
///   Keystead.exe --demo                          opens the window on made-up logins,
///                                                without a server or Windows Hello (Debug
///                                                builds only)
///   Keystead.exe --demo [big] [--measure]        with big, 5,000 more; with --measure, prints
///                                                how long searching and clicks take, then
///                                                quits (Debug builds only; DebugMeasure)
///   Keystead.exe --demo --importtest             imports the demo's file from the account
///                                                page and prints how long the window took to
///                                                answer meanwhile (Debug builds only)
///   Keystead.exe --synctest <server> <setup code>
///                                                with a throwaway server: opens the window as
///                                                someone another person shares a login with,
///                                                and prints how long it takes to show without
///                                                Sync (Debug builds only)
///   Keystead.exe --updatetest <base> <key> [--install]
///                                                checks a test server's update feed, signed
///                                                with a test key, and with --install installs
///                                                what it finds (Debug builds only)
///   Keystead.exe --version                       prints the app's version, the core's and
///                                                the processor it runs as: X64 or Arm64
///
/// Output goes to standard output, so run them with it redirected, as
/// `Start-Process -Wait -RedirectStandardOutput` does: the app has no console of its own.
public partial class App : Application
{
    /// The icon by the clock and quick search, beside the window.
    private NotificationArea? notificationArea;

#if DEBUG
    private static TpmState PretendedTpm(string? state) => state switch
    {
        "tooold" => TpmState.TooOld,
        "notready" => TpmState.NotReady,
        _ => TpmState.Missing,
    };
#endif

    protected override void OnStartup(StartupEventArgs e)
    {
#if DEBUG
        DebugMeasure.Mark("the app starts");
#endif
        base.OnStartup(e);
        switch (Arguments(e.Args))
        {
            case ["--check", var server, var setupCode]:
                ShutdownMode = ShutdownMode.OnExplicitShutdown;
                var passed = SignInCheck.Run(server, setupCode, "Windows check", Console.WriteLine);
                Shutdown(passed ? 0 : 1);
                break;
            case ["--version"]:
                ShutdownMode = ShutdownMode.OnExplicitShutdown;
                // Loads the core too, so a packaged build shows it has a working one.
                var version = typeof(App).Assembly
                    .GetCustomAttribute<AssemblyInformationalVersionAttribute>()?.InformationalVersion;
                Console.WriteLine($"Keystead {version}, core {KeysteadFfiMethods.CoreVersion()}, "
                    + $"{RuntimeInformation.ProcessArchitecture}");
                Shutdown(0);
                break;
            case ["--snapshot", var file, .. var options]:
                ShutdownMode = ShutdownMode.OnExplicitShutdown;
                Dispatcher.InvokeAsync(async () =>
                {
                    await SnapshotAsync(file, options);
                    Shutdown(0);
                });
                break;
#if DEBUG
            case ["--kitalerttest"]:
                var tested = new AppModel();
                var testWindow = new MainWindow(tested, live: false);
                testWindow.Show();
                testWindow.ShowKitAlertTest();
                break;
            case ["--passwordtest"]:
                // The TPM key a Keystead password opens: made, used with the right password
                // and a wrong one, then deleted.
                ShutdownMode = ShutdownMode.OnExplicitShutdown;
                Shutdown(PasswordKeyTest(Console.WriteLine) ? 0 : 1);
                break;
            case ["--editcheck"]:
                ShutdownMode = ShutdownMode.OnExplicitShutdown;
                Dispatcher.InvokeAsync(async () => Shutdown(await EditCheck.RunAsync(Console.WriteLine) ? 0 : 1));
                break;
            case ["--demo"]:
            case ["--demo", "nested"]:
            case ["--demo", "slow"]:
            case ["--demo", "failing"]:
                DemoLogins.Nested = e.Args.Length > 1;
                // As with a distant server; `failing` loses it as a folder moves.
                DemoLogins.JobDelay = TimeSpan.FromMilliseconds(DemoLogins.Nested && e.Args[1] != "nested" ? 700 : 0);
                DemoLogins.FailMoves = e.Args.Contains("failing");
                var demo = new AppModel();
                var demoWindow = new MainWindow(demo, live: false);
                demoWindow.Show();
                StartNotificationArea(demo, demoWindow);
                _ = demo.ShowDemoAsync();
                demo.Updates.ShowDemo();
                break;
            case ["--demo", "--shufflefolders", var seed]:
                DemoLogins.Nested = true;
                var shuffled = new AppModel();
                var shuffledWindow = new MainWindow(shuffled, live: false) { Height = 900 };
                shuffledWindow.Show();
                Dispatcher.InvokeAsync(async () =>
                {
                    try
                    {
                        await DebugFolders.RunAsync(shuffled, shuffledWindow, shuffledWindow.SectionList, int.Parse(seed));
                    }
                    catch (Exception error)
                    {
                        Console.WriteLine($"stopped: {error}");
                    }
                    Shutdown(0);
                });
                break;
            case ["--demo", "big"]:
            case ["--demo", "big", "--measure"]:
            case ["--demo", "--measure"]:
                DemoLogins.Big = e.Args.Contains("big");
                var big = new AppModel();
                DebugMeasure.Mark("the model is made");
                var bigWindow = new MainWindow(big, live: false);
                DebugMeasure.Mark("the window is made");
                var shownAfter = TimeSpan.Zero;
                bigWindow.SourceInitialized += (_, _) => DebugMeasure.Mark("the window has its handle");
                bigWindow.Loaded += (_, _) => DebugMeasure.Mark("the window is laid out");
                bigWindow.ContentRendered += (_, _) =>
                {
                    DebugMeasure.Mark("the window is drawn");
                    shownAfter = DateTime.Now - System.Diagnostics.Process.GetCurrentProcess().StartTime;
                };
                bigWindow.Show();
                if (e.Args.Contains("--measure"))
                {
                    Dispatcher.InvokeAsync(async () =>
                    {
                        foreach (var line in await DebugMeasure.RunAsync(big, bigWindow, () => shownAfter))
                        {
                            Console.WriteLine(line);
                        }
                        Shutdown(0);
                    });
                }
                else
                {
                    StartNotificationArea(big, bigWindow);
                    _ = big.ShowDemoAsync();
                }
                break;
            case ["--demo", "--importtest"]:
                var importing = new AppModel();
                var importWindow = new MainWindow(importing, live: false);
                importWindow.Show();
                Dispatcher.InvokeAsync(async () =>
                {
                    foreach (var line in await DebugMeasure.ImportTestAsync(importing, importWindow))
                    {
                        Console.WriteLine(line);
                    }
                    Shutdown(0);
                });
                break;
            case ["--synctest", var syncServer, var syncSetupCode]:
                var syncing = new AppModel();
                var syncWindow = new MainWindow(syncing, live: false);
                syncWindow.Show();
                Dispatcher.InvokeAsync(async () =>
                {
                    var lines = await DebugMeasure.SyncTestAsync(syncing, syncServer, syncSetupCode);
                    foreach (var line in lines)
                    {
                        Console.WriteLine(line);
                    }
                    Shutdown(lines.Any(line => line.StartsWith("FAILED")) ? 1 : 0);
                });
                break;
            case ["--notpm", .. var state]:
                // As on a PC without a TPM. For trying it with a throwaway server.
                if (!SingleInstance.Claim())
                {
                    Shutdown();
                    return;
                }
                TpmStatus.Pretended = PretendedTpm(state.FirstOrDefault());
                var withoutTpm = new AppModel();
                var withoutTpmWindow = new MainWindow(withoutTpm);
                withoutTpmWindow.Show();
                StartNotificationArea(withoutTpm, withoutTpmWindow);
                SingleInstance.Listen(() => notificationArea?.ShowWindow(), withoutTpmWindow.Quit);
                break;
            case ["--notpmcheck", var checkServer, var checkCode]:
                Dispatcher.InvokeAsync(async () =>
                    Shutdown(await NoTpmCheck.RunAsync(checkServer, checkCode, Console.WriteLine) ? 0 : 1));
                break;
            case ["--nohello"]:
                // As on a PC without Windows Hello: setting up offers the Keystead password
                // alone. For trying it with a throwaway server.
                if (!SingleInstance.Claim())
                {
                    Shutdown();
                    return;
                }
                var withoutHello = new AppModel { pretendsNoHello = true };
                var withoutHelloWindow = new MainWindow(withoutHello);
                withoutHelloWindow.Show();
                StartNotificationArea(withoutHello, withoutHelloWindow);
                SingleInstance.Listen(() => notificationArea?.ShowWindow(), withoutHelloWindow.Quit);
                break;
            case ["--demo", "--autolocktest"]:
                // As the Mac's -autoLockTest: the time since Keystead was last used, every
                // second on stderr, and locking after 5 seconds of it.
                var watched = new AppModel();
                var watchedWindow = new MainWindow(watched, live: false);
                watchedWindow.Show();
                watchedWindow.StartAutoLock(testing: true);
                _ = watched.ShowDemoAsync();
                break;
#endif
            default:
                // Already running, perhaps by the clock with its window closed: that one shows it.
                if (!SingleInstance.Claim())
                {
                    Shutdown();
                    return;
                }
                Updates.CleanUp();
                var model = new AppModel();
                var window = new MainWindow(model);
                window.Show();
                StartNotificationArea(model, window);
                SingleInstance.Listen(() => notificationArea?.ShowWindow(), window.Quit);
                updates = model.Updates;
                model.Updates.Quit = window.Quit;
                model.Updates.StartAutomaticChecks();
#if DEBUG
                if (updateTest is { } install)
                {
                    Dispatcher.InvokeAsync(async () => await model.Updates.TestAsync(install));
                }
#endif
                break;
        }
    }

    /// The icon by the clock and quick search's shortcut; closing the window then keeps
    /// Keystead running, unless that's turned off, and quitting is in the icon's menu.
    private void StartNotificationArea(AppModel model, MainWindow window)
    {
        ShutdownMode = ShutdownMode.OnMainWindowClose;
        notificationArea = new NotificationArea(model, window);
        window.KeepsRunning = true;
        // Windows shutting down or signing out quits, rather than closing the window.
        SessionEnding += (_, _) =>
        {
            windowsEnding = true;
            window.QuitWhenClosed();
        };
    }

    /// The window's updates, for installing one downloaded already as Keystead quits.
    private Updates? updates;
    private bool windowsEnding;

    protected override void OnExit(ExitEventArgs e)
    {
        notificationArea?.Dispose();
        updates?.FinishInstall(windowsEnding);
        base.OnExit(e);
    }

    /// The arguments to act on, after the ones that only say how this start came about:
    /// `--after-update <id>`, from a portable Keystead that just put this one in its place,
    /// waits for that one to finish quitting first, so this start isn't handed to it as a
    /// second one; and in Debug builds `--updatetest <base> <key> [--install]` (see
    /// Updates.TestAsync).
    private string[] Arguments(string[] args)
    {
        if (args is ["--after-update", var id, .. var rest] && int.TryParse(id, out var quitting))
        {
            try
            {
                using var process = Process.GetProcessById(quitting);
                process.WaitForExit(30_000);
            }
            catch (Exception error) when (error is ArgumentException or InvalidOperationException)
            {
                // Gone already.
            }
            args = rest;
        }
#if DEBUG
        if (args is ["--updatetest", var source, var key, .. var options])
        {
            KeysteadFfiMethods.UseTestUpdateSource(source, key);
            updateTest = options.Contains("--install");
            args = [];
        }
#endif
        return args;
    }

#if DEBUG
    /// With `--updatetest`: whether to install what the test server has, not only check.
    private bool? updateTest;
#endif

    /// Draws a page of the window, set up as the options say, to a picture.
    private async Task SnapshotAsync(string file, string[] options)
    {
        Keystead.MainWindow.Animations = false;
#if DEBUG
        // `motion=<ms>`: motion on, drawn that long after the page shows, or after `then=<page>`
        // follows it, to check it part way.
        Keystead.MainWindow.Animations = options.Any(option => option.StartsWith("motion=", StringComparison.Ordinal));
#endif
        var model = new AppModel();
        var page = model.Phase;
        string? Option(string name) =>
            options.FirstOrDefault(option => option.StartsWith(name + "=", StringComparison.Ordinal))?[(name.Length + 1)..];
        foreach (var option in options)
        {
            if (Enum.TryParse<Phase>(option, ignoreCase: true, out var chosen))
            {
                page = chosen;
            }
        }
        if (options.Contains("dark"))
        {
            ThemeMode = ThemeMode.Dark;
        }
        else if (options.Contains("light"))
        {
            ThemeMode = ThemeMode.Light;
        }
#if DEBUG
        if (page == Phase.Unlocked)
        {
            // Password health while its first check runs, or with a server too old to say
            // when passwords were set or to keep what you ignore.
            DemoLogins.HealthDelay = options.Contains("checking") ? TimeSpan.FromSeconds(10) : TimeSpan.Zero;
            DemoLogins.OldServer = options.Contains("oldserver");
            DemoLogins.Nested = options.Contains("nested");
            await model.ShowDemoAsync();
        }
#endif
#if DEBUG
        // How this PC unlocks: unlock=password (with Windows Hello) or unlock=passwordonly
        // (where Windows Hello isn't set up); wrongpassword, and askpassword for the dialog.
        if (Option("unlock") is { } unlockWays)
        {
            model.ShowDemoUnlockWays(password: true, hello: unlockWays != "passwordonly",
                problem: options.Contains("wrongpassword") ? "The password is incorrect. Try again." : null,
                asking: options.Contains("askpassword") ? "show your Recovery Kit" : null);
        }
#endif
        model.ShowForSnapshot(page);
#if DEBUG
        // `message=<text>`: what the bar at the window's foot says, as after a failed sync.
        if (Option("message") is { } message)
        {
            model.Message = message;
        }
        // `notice=<text>`: what was just done, floating over the window's foot.
        if (Option("notice") is { } notice)
        {
            model.ShowDemoNotice(notice);
        }
#endif
#if DEBUG
        // tpm=<missing, tooold or notready>, with say=<taken, nottaken, owneronly,
        // serverold or unknown>: the choice page as on a PC without a TPM. notpm: this PC was set up so.
        if (Option("tpm") is { } tpmState)
        {
            model.ShowDemoTpm(PretendedTpm(tpmState), Option("say") switch
            {
                "nottaken" => AppModel.WithoutTpmSay.NotTaken,
                "serverold" => AppModel.WithoutTpmSay.ServerTooOld,
                "owneronly" => AppModel.WithoutTpmSay.OwnerOnly,
                "unknown" => AppModel.WithoutTpmSay.Unknown,
                _ => AppModel.WithoutTpmSay.Taken,
            });
        }
        if (options.Contains("notpm"))
        {
            model.ShowDemoWithoutTpm();
        }
        if (page == Phase.ChooseUnlock)
        {
            model.ShowDemoUnlockAction("Join");
        }
        if (page == Phase.WaitingForOwner)
        {
            model.ShowDemoClaim(approved: options.Contains("approved"));
        }
        if (page == Phase.AddingThisPc)
        {
            model.ShowDemoJoining();
        }
        if (options.Contains("member") || options.Contains("recovering"))
        {
            model.ShowDemoAccount(member: options.Contains("member"), recovering: options.Contains("recovering"));
        }
        if (options.Contains("printpage"))
        {
            await model.ShowRecoveryKitAsync();
            var printed = RecoveryKitPrinter.Page(model.Kit!, DateTime.Now);
            // US Letter at 96 dots per inch.
            printed.Width = 816;
            printed.Height = 1056;
            printed.Measure(new Size(816, 1056));
            printed.Arrange(new Rect(0, 0, 816, 1056));
            printed.UpdateLayout();
            var paper = new RenderTargetBitmap(816, 1056, 96, 96, PixelFormats.Pbgra32);
            paper.Render(printed);
            var png = new PngBitmapEncoder();
            png.Frames.Add(BitmapFrame.Create(paper));
            using var stream = File.Create(file);
            png.Save(stream);
            return;
        }
#endif
        var window = new MainWindow(model, live: false);
        if (options.Contains("narrow"))
        {
            window.Width = 860;
        }
        window.ShowActivated = false;
        window.Show();
#if DEBUG
        if (options.Contains("typed"))
        {
            window.TypeDemoWords(shown: options.Contains("words"));
        }
#endif
        if (options.Contains("collapsed"))
        {
            model.NavExpanded = false;
        }
#if DEBUG
        if (options.Contains("picture") && page == Phase.Unlocked)
        {
            await window.SetDemoPictureAsync();
        }
        if (page == Phase.Locked && (options.Contains("lockedme") || options.Contains("picture")))
        {
            model.ShowDemoLockedAccount(picture: options.Contains("picture"));
        }
        if (Option("archivefolder") is { } archiving)
        {
            await model.ArchiveFolderAsync(archiving, "Contract ended");
        }
        // Folders opened first, so one inside another can be chosen.
        foreach (var option in options.Where(option => option.StartsWith("expand=", StringComparison.Ordinal)))
        {
            model.SetFolderExpanded(option["expand=".Length..], expanded: true);
        }
#endif
        if (Option("section") is { } section)
        {
            model.Section = model.Sections.First(entry => entry.Title == section);
        }
        if (model.IsHealthPage && !options.Contains("checking"))
        {
            await model.CheckHealthAsync(quietly: true);
            model.ShowsIgnoredHealth = options.Contains("ignoredopen");
        }
        if (Option("person") is { } person)
        {
            await model.ReloadPeopleAsync();
            model.SelectedPerson = model.PeopleRows.First(row => row.Name == person);
        }
        if (Option("search") is { } search)
        {
            model.Search = search;
        }
        if (Option("select") is { } login)
        {
            if (model.IsDeletedPage)
            {
                await model.ReloadDeletedAsync();
                model.SelectedDeleted = model.DeletedRows.First(row => row.Name == login);
            }
            else
            {
                model.Selected = model.Rows.First(row => row.Name == login);
            }
        }
#if DEBUG
        // A related login of the one selected followed, and with `back`, Back to it again:
        // `follow=<login>`. Each step is noted once what it selects has settled.
        if (Option("follow") is { } followed)
        {
            await Dispatcher.Yield(DispatcherPriority.ContextIdle);
            model.ShowLogin(model.RelatedRows.First(row => row.Title == followed).Id);
            await Dispatcher.Yield(DispatcherPriority.ContextIdle);
            if (options.Contains("back"))
            {
                model.GoBack();
                await Dispatcher.Yield(DispatcherPriority.ContextIdle);
            }
            // The mouse's back button, then perhaps its forward one, over the list.
            if (options.Contains("mouseback"))
            {
                window.ReleaseSideButton(System.Windows.Input.MouseButton.XButton1);
                await Dispatcher.Yield(DispatcherPriority.ContextIdle);
                Console.Error.WriteLine($"mouse back went to {model.Selected?.Name}");
            }
            if (options.Contains("mouseforward"))
            {
                window.ReleaseSideButton(System.Windows.Input.MouseButton.XButton2);
                await Dispatcher.Yield(DispatcherPriority.ContextIdle);
                Console.Error.WriteLine($"mouse forward went to {model.Selected?.Name}");
            }
        }
        // Folders selected together: `folders=<name>,<name>`.
        if (Option("folders") is { } folders)
        {
            List<NavEntry> picked = [.. folders.Split(',').Select(name => model.Sections.First(entry => entry.Folder == name))];
            model.ShowPlaces(picked, picked[^1]);
        }
        if (Option("several") is { } several)
        {
            await window.ShowDemoSeveralAsync(options, several);
        }
        else if (options.Any(option => option is "export" or "exported" or "import" or "importwrong" or "importpreview"
            or "importunfiled" or "imported"))
        {
            await window.ShowDemoPortAsync(options);
        }
        else if (options.Any(option => option == "newfolder" || option.StartsWith("newfolderin=", StringComparison.Ordinal)
            || option.StartsWith("renamefolder=", StringComparison.Ordinal) || option.StartsWith("deletefolder=", StringComparison.Ordinal)
            || option.StartsWith("sharefolder=", StringComparison.Ordinal) || option.StartsWith("foldermenu=", StringComparison.Ordinal)))
        {
            await window.ShowDemoFoldersAsync(options);
        }
        else if (model.IsDeletedPage)
        {
            await window.ShowDemoDeletedAsync(options);
        }
        else if (model.IsPeoplePage || model.IsGroupsPage)
        {
            await window.ShowDemoTeamAsync(options);
        }
        else
        {
            await window.ShowDemoEditingAsync(options);
            if (options.Contains("history"))
            {
                await window.ShowDemoHistoryAsync(options);
            }
        }
#endif
        if (options.Contains("reveal"))
        {
            foreach (var row in model.Details.Where(row => row.IsSecret).ToList())
            {
                await model.RevealAsync(row);
            }
        }
        if (options.Contains("account"))
        {
            model.ShowAccount();
        }
        if (options.Contains("end"))
        {
            window.ScrollAccountPageToEnd();
        }

#if DEBUG
        if (options.Contains("setpassword"))
        {
            window.OpenSetPassword();
        }
        if (options.Contains("choosepassword"))
        {
            window.ChoosePasswordForSnapshot();
        }
        if (options.Contains("picturemenu"))
        {
            window.UpdateLayout();
            window.OpenPictureMenu();
        }
#endif
#if DEBUG
        if (options.Contains("adddevice"))
        {
            model.ShowDemoAddDevice(joined: options.Contains("joined"));
        }
        if (options.Contains("kitdevice"))
        {
            model.ShowDemoKitDevice();
        }
        if (options.Contains("devices"))
        {
            await model.LoadDevicesAsync();
            window.ScrollAccountPageToDevices();
        }
        if (options.Contains("renamedevice"))
        {
            await model.LoadDevicesAsync();
            window.ShowDemoRenameDevice();
        }
        // Changing the Recovery Kit: waiting here or elsewhere, the owner's, done, and the
        // owner's change heard.
        if (options.Contains("kitchangehere"))
        {
            model.ShowDemoKitChange(here: true, owner: false);
        }
        if (options.Contains("kitchangeelsewhere"))
        {
            model.ShowDemoKitChange(here: false, owner: false);
        }
        if (options.Contains("ownerkitchange"))
        {
            model.ShowDemoKitChange(here: true, owner: true);
        }
        if (options.Contains("kitchangeended"))
        {
            model.ShowDemoKitChangeEnded();
        }
        if (options.Contains("kitchangelapsed"))
        {
            model.ShowDemoKitChangeEnded(KitChangeEnd.Lapsed);
        }
        if (options.Contains("kitchanged"))
        {
            model.ShowDemoKitChanged();
        }
        if (options.Contains("ownerchanged"))
        {
            model.ShowDemoOwnerChange();
        }
        // After those, as it says if signing out ends a change of the kit.
        if (options.Contains("signout"))
        {
            window.AskSignOutForSnapshot();
        }
        if (Option("update") is { } update)
        {
            model.Updates.ShowDemo(update switch
            {
                "uptodate" => Updates.DemoState.UpToDate,
                "failed" => Updates.DemoState.Failed,
                "checking" => Updates.DemoState.Checking,
                "unchecked" => Updates.DemoState.Unchecked,
                "downloading" => Updates.DemoState.Downloading,
                _ => Updates.DemoState.Available,
            });
        }
#endif
        if (options.Contains("kit") || options.Contains("aftersetup"))
        {
            await model.ShowRecoveryKitAsync();
#if DEBUG
            if (options.Contains("aftersetup"))
            {
                model.ShowDemoKitAfterSetup();
            }
#endif
            model.KitWordsShown = options.Contains("words");
        }
#if DEBUG
        if (options.Any(option => option.StartsWith("dropon=", StringComparison.Ordinal) || option.StartsWith("dragging=", StringComparison.Ordinal)
            || option.StartsWith("askarchive=", StringComparison.Ordinal)
            || option.StartsWith("movefolder=", StringComparison.Ordinal)))
        {
            window.ShowDemoFolderTree(options);
        }
#endif
#if DEBUG
        if (Option("motion") is { } motion && int.TryParse(motion, out var after))
        {
            if (Option("then") is { } then && Enum.TryParse<Phase>(then, ignoreCase: true, out var next))
            {
                await Task.Delay(900);
                model.ShowForSnapshot(next);
            }
            await Task.Delay(after);
            Snapshot(window, file);
            return;
        }
#endif
        // Website icons and one-time codes load behind.
        await Task.Delay(300);
#if DEBUG
        // Quick search or the notification icon's panel, over the window, as they open.
        if (options.FirstOrDefault(option => option is "quicksearch" or "panel") is { } beside)
        {
            if (Option("copied") is { } copied)
            {
                await model.CopyAsync(model.QuickSearch(copied, 1)[0], DetailKind.Password);
            }
            var shown = NotificationArea.ShowForSnapshot(model, beside, Option("query") ?? "");
            await Task.Delay(300);
            Snapshot(shown, file);
            window.Close();
            return;
        }
#endif
        Snapshot(window, file);
    }

    /// Draws the window once it's laid out, on the colour Windows puts behind it, and
    /// closes it.
    private static void Snapshot(Window window, string file)
    {
        window.UpdateLayout();
        window.Dispatcher.Invoke(() => { }, DispatcherPriority.ContextIdle);
        var dpi = VisualTreeHelper.GetDpi(window);
        var bitmap = new RenderTargetBitmap(
            (int)Math.Ceiling(window.ActualWidth * dpi.DpiScaleX),
            (int)Math.Ceiling(window.ActualHeight * dpi.DpiScaleY),
            dpi.PixelsPerInchX, dpi.PixelsPerInchY, PixelFormats.Pbgra32);
        var backdrop = new DrawingVisual();
        using (var context = backdrop.RenderOpen())
        {
            var fill = window.TryFindResource("SolidBackgroundFillColorBaseBrush") as Brush ?? Brushes.White;
            context.DrawRectangle(fill, null, new Rect(0, 0, window.ActualWidth, window.ActualHeight));
        }
        bitmap.Render(backdrop);
        bitmap.Render(window);
#if DEBUG
        // A pop-up or menu draws in a window of its own, so it's drawn on top, where it shows.
        if (window is MainWindow main && main.DemoPopup() is { } popup)
        {
            var over = new DrawingVisual();
            using (var context = over.RenderOpen())
            {
                var size = new Size(popup.Visual.ActualWidth, popup.Visual.ActualHeight);
                context.DrawRectangle(new VisualBrush(popup.Visual), null, new Rect(popup.At, size));
            }
            bitmap.Render(over);
        }
#endif
        var encoder = new PngBitmapEncoder();
        encoder.Frames.Add(BitmapFrame.Create(bitmap));
        using (var stream = File.Create(file))
        {
            encoder.Save(stream);
        }
        window.Close();
    }

#if DEBUG
    private static bool PasswordKeyTest(Action<string> report)
    {
        const string name = "Keystead Dev password test";
        var challenge = System.Security.Cryptography.RandomNumberGenerator.GetBytes(32);
        try
        {
            var watch = System.Diagnostics.Stopwatch.StartNew();
            using (var made = TpmPasswordKey.Create(name, "correct horse"))
            {
                report($"made an RSA key in the TPM in {watch.ElapsedMilliseconds} ms, public key {made.PublicKey().Length} bytes");
            }
            using var key = TpmPasswordKey.Open(name);
            watch.Restart();
            var first = key.Sign(challenge, "correct horse");
            report($"signed with the password in {watch.ElapsedMilliseconds} ms: {first.Length} bytes");
            using var again = TpmPasswordKey.Open(name);
            var second = again.Sign(challenge, "correct horse");
            report($"signed again, opened afresh: the same signature {first.AsSpan().SequenceEqual(second)}");
            try
            {
                using var wrong = TpmPasswordKey.Open(name);
                wrong.Sign(challenge, "wrong horse");
                report("FAILED: a wrong password signed");
                return false;
            }
            catch (Exception error)
            {
                report($"a wrong password: {error.GetType().Name}: {error.Message} ({error.HResult:X8} {error.InnerException?.HResult:X8})");
            }
            try
            {
                // The key opened silently, without the password: Windows can't ask for it.
                using var rsa = new System.Security.Cryptography.RSACng(System.Security.Cryptography.CngKey.Open(name,
                    new System.Security.Cryptography.CngProvider("Microsoft Platform Crypto Provider"), System.Security.Cryptography.CngKeyOpenOptions.Silent));
                rsa.SignData(challenge, System.Security.Cryptography.HashAlgorithmName.SHA256, System.Security.Cryptography.RSASignaturePadding.Pkcs1);
                report("FAILED: it signed with no password at all");
                return false;
            }
            catch (System.Security.Cryptography.CryptographicException error)
            {
                report($"no password: refused ({error.HResult:X8}: {error.Message.Trim()})");
            }
            using var after = TpmPasswordKey.Open(name);
            var third = after.Sign(challenge, "correct horse");
            report($"the right password still works after those: {first.AsSpan().SequenceEqual(third)}");
            return first.AsSpan().SequenceEqual(second) && first.AsSpan().SequenceEqual(third);
        }
        catch (Exception error)
        {
            report($"FAILED: {error.GetType().Name}: {error.Message} ({error.HResult:X8})");
            return false;
        }
        finally
        {
            TpmPasswordKey.Delete(name);
            report($"deleted it: gone {!TpmPasswordKey.Exists(name)}");
        }
    }
#endif

}
