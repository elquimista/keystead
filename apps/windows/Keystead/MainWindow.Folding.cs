using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;
using System.Windows.Media.Animation;

namespace Keystead;

/// Folders opening and closing in the navigation pane, as Windows 11's navigation view moves
/// them: the rows below slide to their new places, the folder's own fade in where they stand
/// as those uncover them, or out as those cover them, and its chevron turns. The rows change
/// at once, and only the drawing moves after them, so keys and clicks never wait for it; rows
/// that are gone, or slid out of the pane, are drawn over it meanwhile. Motion follows
/// Windows' "Animation effects" setting.
public partial class MainWindow
{
    /// How long the navigation view's items take to move, and their curve (WinUI's
    /// NavigationView.cpp).
    private static readonly TimeSpan FoldTime = TimeSpan.FromMilliseconds(200);
    private static readonly IEasingFunction FoldEase = new BezierEase(0, 0.35, 0.15, 1);

    /// How far a move has come, from 0 to 1.
    private static readonly DependencyProperty FoldStepProperty = DependencyProperty.Register(
        "FoldStep", typeof(double), typeof(MainWindow),
        new PropertyMetadata(1.0, (window, e) => ((MainWindow)window).ShowFoldStep((double)e.NewValue)));

    /// What's moving now, each drawn at a step from 0 to 1.
    private readonly List<(FrameworkElement Element, Action<double> Draw)> foldMoves = [];
    /// What's done once they're there, or cut short.
    private readonly List<Action> foldEnds = [];
    /// Which move is under way, so one that was cut short doesn't end the next.
    private int foldRun;

#if DEBUG
    /// Stops moves at a step, for checking them there.
    internal double? HoldsFoldAt { get; set; }
#endif

    /// A row of the pane that's laid out: its number, its place in the list as drawn, margins
    /// and all, and whether it's selected.
    private sealed record NavSlot(int Index, double Top, double Bottom, ListViewItem Row, bool Selected);

    private Dictionary<NavEntry, NavSlot> NavSlots()
    {
        var slots = new Dictionary<NavEntry, NavSlot>();
        for (var index = 0; index < model.Sections.Count; index++)
        {
            if (SectionList.ItemContainerGenerator.ContainerFromIndex(index) is ListViewItem { ActualHeight: > 0 } row
                && SectionList.IsAncestorOf(row))
            {
                var top = row.TransformToAncestor(SectionList).Transform(default).Y;
                slots[model.Sections[index]] = new(index, top - row.Margin.Top, top + row.ActualHeight + row.Margin.Bottom, row, row.IsSelected);
            }
        }
        return slots;
    }

    /// Does what opens or closes `fold`, then moves the pane's rows from where they were.
    private void MoveRows(NavEntry fold, Action change)
    {
        var moves = Animates;
#if DEBUG
        moves |= HoldsFoldAt is not null;
#endif
        if (!moves || !SectionList.IsVisible)
        {
            change();
            return;
        }
        // Where they are now, part way through the last move if it's still under way.
        var was = model.Sections.ToList();
        var before = NavSlots();
        StopFolding();
        change();
        SectionList.UpdateLayout();

        // The folder's rows, `count` from `first` on, are all that came or went; if something
        // else changed too, nothing moves.
        var now = model.Sections.ToList();
        var opening = now.Count > was.Count;
        var (longer, shorter) = opening ? (now, was) : (was, now);
        var (first, count) = (longer.IndexOf(fold) + 1, longer.Count - shorter.Count);
        var after = NavSlots();
        if (first == 0 || count == 0 || !after.TryGetValue(fold, out var at)
            || !longer.Where((_, index) => index < first || index >= first + count).SequenceEqual(shorter))
        {
            return;
        }

        // The edge between the folder's rows and those below, which uncovers or covers them:
        // from where the first one below is drawn now to where it goes. The pane may have
        // scrolled too, as its rows got fewer, by `drift`.
        var height = SectionList.ActualHeight;
        var drift = before.TryGetValue(fold, out var old) ? old.Top - at.Top : 0;
        var block = count * (at.Bottom - at.Top);
        var open = Math.Min(at.Bottom + block, Math.Max(height, at.Bottom));
        var from = longer.ElementAtOrDefault(first + count) is { } next && before.TryGetValue(next, out var below)
            ? Math.Min(below.Top, Math.Max(height, at.Bottom + drift))
            : opening ? at.Bottom + drift : open + drift;
        var to = opening ? open : at.Bottom;
        // How far open it's drawn now: all or nothing, but for a move cut short.
        var seen = open > at.Bottom ? Math.Clamp((from - drift - at.Bottom) / (open - at.Bottom), 0, 1) : opening ? 0 : 1;

        foreach (var slot in after.Values)
        {
            if (slot.Index < first)
            {
                if (drift != 0)
                {
                    Slide(slot.Row, drift, 0);
                }
            }
            else if (opening && slot.Index < first + count)
            {
                Slide(slot.Row, drift, 0, (from - slot.Top - drift, to - slot.Top), (seen, 1));
            }
            else
            {
                var place = opening ? at.Bottom + block : at.Bottom;
                Slide(slot.Row, from - place, to - place);
            }
        }
        // Those no longer laid out: the folder's own, closing, or the ones it pushed out.
        foreach (var (entry, slot) in before)
        {
            if (after.ContainsKey(entry) || slot.Index < first || slot.Top >= height || slot.Bottom <= 0)
            {
                continue;
            }
            if (opening)
            {
                Slide(Leaving(entry, slot, at.Row.ActualWidth), 0, to - from);
            }
            else if (slot.Index < first + count)
            {
                Slide(Leaving(entry, slot, at.Row.ActualWidth), 0, -drift, (from - slot.Top, to - slot.Top + drift), (seen, 0));
            }
        }
        // Drawn the other way up at first, which is how it looked.
        if (Descendant<Button>(at.Row)?.Content is TextBlock chevron)
        {
            var turn = new RotateTransform();
            chevron.RenderTransformOrigin = new Point(0.5, 0.5);
            chevron.RenderTransform = turn;
            foldMoves.Add((chevron, step => turn.Angle = (opening ? seen - 1 : seen) * 180 * (1 - step)));
        }
        RunFold();
    }

    /// Moves everything in `foldMoves` from its first step to its last.
    private void RunFold()
    {
        ShowFoldStep(0);
#if DEBUG
        if (HoldsFoldAt is { } held)
        {
            ShowFoldStep(held);
            return;
        }
#endif
        var run = foldRun;
        var animation = new DoubleAnimation(0, 1, FoldTime) { EasingFunction = FoldEase, FillBehavior = FillBehavior.Stop };
        animation.Completed += (_, _) =>
        {
            if (run == foldRun)
            {
                StopFolding();
            }
        };
        BeginAnimation(FoldStepProperty, animation);
    }

    /// Moves a row, one of the pane's or one leaving it, from so far below its place to so far;
    /// drawn only down to an edge, which is measured from its own top, fading, and from so far
    /// to its right, if asked.
    private void Slide(FrameworkElement element, double from, double to, (double From, double To)? edge = null, (double From, double To)? fade = null,
        double across = 0)
    {
        const double far = 100_000;
        var shift = new TranslateTransform();
        var clip = new RectangleGeometry();
        element.RenderTransform = shift;
        if (edge is not null)
        {
            element.Clip = clip;
        }
        foldMoves.Add((element, step =>
        {
            shift.Y = from + (to - from) * step;
            shift.X = across * (1 - step);
            if (edge is { } seen)
            {
                clip.Rect = new Rect(-far, -far, 2 * far, Math.Max(far + seen.From + (seen.To - seen.From) * step, 0));
            }
            if (fade is { } shown)
            {
                element.Opacity = shown.From + (shown.To - shown.From) * step;
            }
        }));
    }

    private void ShowFoldStep(double step)
    {
        foreach (var (_, draw) in foldMoves)
        {
            draw(step);
        }
    }

    /// Everything in its place, whether or not it got there.
    private void StopFolding()
    {
        foldRun++;
        foreach (var (element, _) in foldMoves)
        {
            element.ClearValue(RenderTransformProperty);
            element.ClearValue(ClipProperty);
            element.ClearValue(OpacityProperty);
            element.ClearValue(Panel.ZIndexProperty);
        }
        foldMoves.Clear();
        NavGhosts.Children.Clear();
        BeginAnimation(FoldStepProperty, null);
        var ends = foldEnds.ToList();
        foldEnds.Clear();
        ends.ForEach(end => end());
        KeepLightOnRow();
    }

    /// A row as it was, drawn over the pane where it was. As a row rather than a picture of it:
    /// Windows blends a picture's text darker than its own over the window's backdrop.
    private ListViewItem Leaving(NavEntry entry, NavSlot slot, double width)
    {
        var row = new ListViewItem
        {
            Content = entry,
            // As the list sets it, for the style's bindings.
            DataContext = entry,
            ContentTemplate = SectionList.ItemTemplate,
            Style = SectionList.ItemContainerStyle,
            Width = width,
            IsSelected = slot.Selected,
            Focusable = false,
        };
        Canvas.SetTop(row, slot.Top);
        NavGhosts.Children.Add(row);
        return row;
    }

#if DEBUG
    /// Opens or closes a folder as its chevron does, for checks.
    internal void FoldForCheck(string folder)
    {
        var entry = model.Sections.First(entry => entry.Kind == NavKind.Folder && entry.Folder == folder);
        Fold(entry, !entry.Fold!.Expanded);
    }

    /// Whether every row is in its place, whole, with nothing left over it.
    internal bool FoldIsOver => foldMoves.Count == 0 && NavGhosts.Children.Count == 0
        && NavSlots().Values.All(slot => slot.Row.RenderTransform.Value.IsIdentity && slot.Row.Clip is null && slot.Row.Opacity == 1);

    internal void EndFoldForCheck() => StopFolding();

    /// Each row as drawn: its name, where, and how much of it shows from its top down.
    internal List<(string Name, double Top, double Shown, double Opacity)> DrawnRows()
    {
        // A transform just set counts from the next layout on, which comes before it's drawn.
        UpdateLayout();
        return [.. NavSlots().Select(slot => (slot.Key.Folder ?? slot.Key.Title, slot.Value.Top,
            slot.Value.Row.Clip is { } clip ? Math.Clamp(clip.Bounds.Bottom, 0, slot.Value.Bottom - slot.Value.Top) : slot.Value.Bottom - slot.Value.Top,
            slot.Value.Row.Opacity))];
    }

    /// The rows leaving, over the pane, as drawn.
    internal List<(string Name, double Top, double Shown, double Opacity)> LeavingRows()
    {
        UpdateLayout();
        return [.. NavGhosts.Children.OfType<ListViewItem>().Select(row => (((NavEntry)row.Content).Folder ?? ((NavEntry)row.Content).Title,
            Canvas.GetTop(row) + row.RenderTransform.Value.OffsetY,
            row.Clip is { } clip ? Math.Clamp(clip.Bounds.Bottom, 0, row.ActualHeight + 2) : row.ActualHeight + 2, row.Opacity))];
    }
#endif
}
