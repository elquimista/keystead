#if DEBUG
using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;
using System.Windows.Threading;

namespace Keystead;

/// Debug builds only: with `--demo --shufflefolders <seed>`, opens, closes and moves folders,
/// locks and unlocks at random for about 40 seconds, as the Mac's `-shuffleFolders` does, and
/// prints each time a row of the navigation pane shows another folder than it should, has its
/// icon at another depth's indent, or is left out of place by the motion.
internal static class DebugFolders
{
    public static async Task RunAsync(AppModel model, MainWindow window, ListView pane, int seed)
    {
        await model.ShowDemoAsync();
        foreach (var name in new[] { "Work", "Work / Clients", "Work / Clients / Birch", "Work / Ops", "Lab", "Lab / Servers", "Lab / Servers / Edge", "Zed" })
        {
            await model.CreateFolderAsync(name, null, shareLikeParent: false);
        }
        var dice = new Random(seed);
        T Pick<T>(IReadOnlyList<T> from) => from[dice.Next(from.Count)];
        await Settled(window);
        Console.WriteLine($"start: {Wrong(model, pane) ?? "right"}, {model.Sections.Count(entry => entry.Kind == NavKind.Folder)} folders shown");
        var (step, found, end) = (0, 0, DateTime.Now.AddSeconds(40));
        while (DateTime.Now < end && found < 5)
        {
            step++;
            var did = new List<string>();
            // Now and then several at once.
            for (var again = step % 3 == 0 ? 3 : 1; again > 0; again--)
            {
                var shown = model.Sections.Where(entry => entry is { Kind: NavKind.Folder, Archived: false }).ToList();
                switch (dice.Next(9))
                {
                    case < 4 when shown.Where(entry => entry.Fold is not null).ToList() is { Count: > 0 } folds:
                        var fold = Pick(folds);
                        did.Add($"{(fold.Fold!.Expanded ? "closed" : "opened")} {fold.Folder}");
                        // As its chevron does, moving the rows.
                        window.FoldForCheck(fold.Folder!);
                        break;
                    case < 8:
                        var moves = shown.Where(model.CanDragFolder).SelectMany(from => model.Sections
                            .Where(to => model.TakesFolder(to, from.Folder!)).Select(to => (from.Folder, to.Folder))).ToList();
                        if (moves.Count == 0)
                        {
                            // All of them inside one that's closed.
                            shown.ForEach(entry => model.SetFolderExpanded(entry.Folder!, expanded: true));
                            did.Add("opened what's shown");
                            break;
                        }
                        var (folder, into) = Pick(moves);
                        did.Add($"moved {folder} into {into ?? "the top"}");
                        // As a drop does, moving the rows.
                        await window.MoveForCheck(folder!, into);
                        break;
                    default:
                        did.Add("locked and unlocked");
                        model.Lock();
                        await Settled(window);
                        await model.ShowDemoAsync();
                        break;
                }
            }
            await Settled(window);
            bool Over() => window.FoldIsOver && !window.CardShows && window.LightForCheck is null;
            for (var wait = 0; wait < 50 && !Over(); wait++)
            {
                await Task.Delay(20);
            }
            if ((Over() ? Wrong(model, pane) : "rows still moving, or left out of place") is { } wrong)
            {
                found++;
                Console.WriteLine($"step {step}, {string.Join(", ", did)}: {wrong}");
            }
        }
        Console.WriteLine($"done, seed {seed}: {step} steps, {found} times wrong");
    }

    private static async Task Settled(Window window)
    {
        await Task.Delay(150);
        await window.Dispatcher.InvokeAsync(() => { }, DispatcherPriority.ContextIdle);
    }

    /// Each row drawn: its words and its icon's place, against the entry it should show.
    private static string? Wrong(AppModel model, ListView pane)
    {
        pane.UpdateLayout();
        var wrong = new List<string>();
        if (pane.Items.Count != model.Sections.Count())
        {
            wrong.Add($"{pane.Items.Count} rows, not {model.Sections.Count()}");
        }
        double? top = null;
        var row = 0;
        foreach (var entry in model.Sections)
        {
            if (pane.ItemContainerGenerator.ContainerFromIndex(row++) is not ListViewItem item || entry.IsHeader)
            {
                continue;
            }
            var words = Texts(item).Where(text => text.IsVisible).ToList();
            var title = words.FirstOrDefault(text => text.Text == entry.Title);
            var icon = words.FirstOrDefault(text => text.Text == entry.Glyph);
            if (title is null || icon is null)
            {
                wrong.Add($"{entry.Folder ?? entry.Title} shows “{string.Join(" ", words.Select(text => text.Text))}”");
                continue;
            }
            var x = icon.TransformToAncestor(pane).Transform(default).X;
            top ??= x;
            if (Math.Abs(x - top.Value - entry.Depth * 16) > 0.5)
            {
                wrong.Add($"{entry.Folder ?? entry.Title}'s icon at {x:N1}, not {top.Value + entry.Depth * 16:N1}");
            }
        }
        return wrong.Count == 0 ? null : string.Join("; ", wrong.Take(5));
    }

    private static IEnumerable<TextBlock> Texts(DependencyObject under)
    {
        for (var index = 0; index < VisualTreeHelper.GetChildrenCount(under); index++)
        {
            var child = VisualTreeHelper.GetChild(under, index);
            if (child is TextBlock text)
            {
                yield return text;
            }
            foreach (var inside in Texts(child))
            {
                yield return inside;
            }
        }
    }
}
#endif
