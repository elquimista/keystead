#if DEBUG
using System.Diagnostics;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Threading;

namespace Keystead;

/// Debug builds only: with `--demo big --measure`, times what the window does with the
/// demo's 5,000 logins more, as the Mac's `-demo big -measure` does, prints it with the app's
/// memory, and quits. Build it optimized, in a folder of its own, for numbers that mean
/// something (README):
///
/// - the list's search on each keystroke, in All logins, To change and Password health: the
///   search's own work, as the Mac measures it, and until the window has drawn the list;
/// - quick search on each keystroke, after its first, which ranks every login;
/// - a click, until the window has drawn: another login picked in a long list and a short
///   one, a related login followed, and another place picked in the pane.
internal static class DebugMeasure
{
    /// How long after the process started each step of opening the window came.
    private static readonly List<string> marks = [];

    public static void Mark(string step) =>
        marks.Add($"  {step}: {(DateTime.Now - Process.GetCurrentProcess().StartTime).TotalMilliseconds:N0} ms");

    /// Typed in turn, then letters spread out, as quick search finds them too.
    private static readonly string[] Queries = ["", "l", "lo", "login 4", "user42 prod", "lgn4", "usr42 prd", "xq"];

    public static async Task<List<string>> RunAsync(AppModel model, Window window, Func<TimeSpan> shownAfter)
    {
        await model.ShowDemoAsync();
        // Let the window draw its list first, and Password health finish its first check.
        await Task.Delay(TimeSpan.FromSeconds(2));
        await Drawn(window);
        var lines = new List<string> { $"{model.ItemCount:N0} logins; the window showed {shownAfter().TotalMilliseconds:N0} ms after starting" };
        lines.AddRange(marks);
        lines.Add(Memory());
        foreach (var (label, kind) in new[] { ("all", NavKind.AllLogins), ("to change", NavKind.ToChange), ("health", NavKind.Health) })
        {
            model.Section = model.Sections.First(entry => entry.Kind == kind);
            for (var wait = 0; wait < 100 && model.Rows.Count == 0; wait++)
            {
                await Task.Delay(100);
            }
            await Drawn(window);
            foreach (var query in Queries)
            {
                model.Search = query;
                await Drawn(window);
                var work = Median(15, model.RefilterForMeasure);
                var drawn = await MedianAsync(7, async () =>
                {
                    model.Search = query.Length > 0 ? "" : "x";
                    await Drawn(window);
                }, async () =>
                {
                    model.Search = query;
                    await Drawn(window);
                });
                lines.Add($"{label} \"{query}\": {work:N2} ms, drawn {drawn:N1} ms ({model.Rows.Count:N0} listed, {Built(window):N0} rows built)");
            }
            model.Search = "";
            await Drawn(window);
        }

        // Quick search: the first time ranks every login by name; then per keystroke.
        var first = Stopwatch.StartNew();
        _ = model.QuickSearch("l");
        lines.Add($"quick search, first: {first.Elapsed.TotalMilliseconds:N2} ms");
        foreach (var query in Queries.Skip(1))
        {
            lines.Add($"quick search \"{query}\": {Median(15, () => model.QuickSearch(query)):N2} ms");
        }

        // A click, until the window has drawn.
        NavEntry Place(Func<NavEntry, bool> which) => model.Sections.First(which);
        var all = Place(entry => entry.Kind == NavKind.AllLogins);
        var finance = Place(entry => entry.Kind == NavKind.Folder && entry.Folder == "Finance");
        var production = Place(entry => entry.Kind == NavKind.Folder && entry.Folder == "Production");
        var archive = Place(entry => entry.Kind == NavKind.Archive);
        async Task Pick(NavEntry place, string id)
        {
            model.Section = place;
            await Drawn(window);
            model.Selected = model.Rows.First(row => row.Id == id);
            await Drawn(window);
        }
        var trips = new (string Label, Func<Task> From, Func<Task> To)[]
        {
            ($"pick in All logins ({model.ItemCount:N0})", () => Pick(all, "15"), () => Pick(all, "8")),
            ("pick in Finance (2 logins)", () => Pick(finance, "7"), () => Pick(finance, "8")),
            ("follow in All logins", () => Pick(all, "11"), () => Follow("15")),
            ("follow from All logins to Archive", () => Pick(all, "11"), () => Follow("14")),
            ("follow from Archive to No folder", () => Pick(archive, "14"), () => Follow("15")),
            ("All logins to Production", () => Pick(all, "15"), () => Go(production)),
            ("Production to All logins", () => Pick(production, "1"), () => Go(all)),
        };
        async Task Follow(string id)
        {
            model.ShowLogin(id);
            await Drawn(window);
        }
        async Task Go(NavEntry place)
        {
            model.Section = place;
            await Drawn(window);
        }
        foreach (var (label, from, to) in trips)
        {
            lines.Add($"{label}: {await MedianAsync(7, from, to):N1} ms");
        }
        lines.Add(Memory());
        return lines;
    }

    /// With `--demo --importtest`: imports the demo's made-up file from the account page, a
    /// third of a second a login, and meanwhile times, from another thread, how long the window
    /// takes to answer, as a click would wait: a window that waits on the vault while an import
    /// holds it doesn't answer until the import is done.
    public static async Task<List<string>> ImportTestAsync(AppModel model, Window window)
    {
        await model.ShowDemoAsync();
        model.ShowAccount();
        await Task.Delay(TimeSpan.FromSeconds(1));
        await Drawn(window);
        using var file = await model.ReadImportAsync("export.kdbx", DemoLogins.ImportPassphrase);
        var plan = await model.PlanImportAsync(file, null);
        var total = AppModel.ImportTotal(plan);
        DemoLogins.JobDelay = TimeSpan.FromMilliseconds(300);
        var done = false;
        var waits = new List<double>();
        var sampler = Task.Run(() =>
        {
            while (!Volatile.Read(ref done))
            {
                var asked = Stopwatch.StartNew();
                window.Dispatcher.Invoke(() => { }, DispatcherPriority.Input);
                lock (waits)
                {
                    waits.Add(asked.Elapsed.TotalMilliseconds);
                }
                Thread.Sleep(50);
            }
        });
        var importing = Stopwatch.StartNew();
        var result = await model.ImportAsync(file, null, total);
        var took = importing.Elapsed;
        Volatile.Write(ref done, true);
        await sampler;
        DemoLogins.JobDelay = TimeSpan.Zero;
        waits.Sort();
        return
        [
            $"imported {result?.Added ?? 0} of {total} logins in {took.TotalSeconds:N1} s, on the account page",
            $"the window answered in {waits[waits.Count / 2]:N0} ms at the median and {waits[^1]:N0} ms at worst ({waits.Count} times asked)",
        ];
    }

    /// Until the window has taken what's changed: past layout and drawing, at the
    /// dispatcher's lowest priority but idle.
    private static async Task Drawn(Window window) =>
        await window.Dispatcher.InvokeAsync(() => { }, DispatcherPriority.ContextIdle);

    /// How many of the list's rows the window has made: with virtualizing, those in view.
    private static int Built(Window window)
    {
        static int Count(DependencyObject parent)
        {
            var count = 0;
            for (var index = 0; index < System.Windows.Media.VisualTreeHelper.GetChildrenCount(parent); index++)
            {
                var child = System.Windows.Media.VisualTreeHelper.GetChild(parent, index);
                count += child is System.Windows.Controls.ListViewItem ? 1 : Count(child);
            }
            return count;
        }
        return window.FindName("LoginList") is DependencyObject list ? Count(list) : -1;
    }

    private static string Memory()
    {
        using var process = Process.GetCurrentProcess();
        GC.Collect();
        return $"memory: working set {process.WorkingSet64 / 1_000_000:N0} MB, private {process.PrivateMemorySize64 / 1_000_000:N0} MB, "
            + $"managed {GC.GetTotalMemory(forceFullCollection: true) / 1_000_000:N0} MB";
    }

    /// The median time of `runs` runs, in milliseconds.
    private static double Median(int runs, Action work)
    {
        var times = new double[runs];
        for (var run = 0; run < runs; run++)
        {
            var watch = Stopwatch.StartNew();
            work();
            times[run] = watch.Elapsed.TotalMilliseconds;
        }
        Array.Sort(times);
        return times[runs / 2];
    }

    /// The median time of `runs` runs of `timed`, each after `before`, in milliseconds.
    private static async Task<double> MedianAsync(int runs, Func<Task> before, Func<Task> timed)
    {
        var times = new double[runs];
        for (var run = 0; run < runs; run++)
        {
            await before();
            var watch = Stopwatch.StartNew();
            await timed();
            times[run] = watch.Elapsed.TotalMilliseconds;
        }
        Array.Sort(times);
        return times[runs / 2];
    }
}
#endif
