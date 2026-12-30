using System.Windows;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;
using System.Windows.Input;
using System.Windows.Media;
using System.Windows.Media.Animation;
using System.Windows.Threading;

namespace Keystead;

/// What a drag onto the navigation pane looks like, for folders and logins alike: what's
/// dragged rises off its row onto a card, a lifted custom field's, and follows the pointer;
/// the row that would take it is lit, the light gliding from one to the next. Let go on
/// nothing, or with Escape, the card goes back to its row; a folder dropped slides from under
/// it into its place as the others make room, with a ring on its row until the server has it
/// there too (MainWindow.Dragging.cs starts and ends drags). Motion follows Windows' "Animation
/// effects" setting, but for the card under the pointer.
public partial class MainWindow
{
    /// The light going from one row to the next, and the card going back.
    private static readonly TimeSpan DropPassTime = TimeSpan.FromMilliseconds(100);
    private static readonly TimeSpan CardReturnTime = TimeSpan.FromMilliseconds(200);
    /// How near the pane's top or bottom a drag scrolls it, and how often by a row.
    private const double ScrollEdge = 20;
    private readonly DispatcherTimer scrollUnderDrag = new() { Interval = TimeSpan.FromMilliseconds(110) };
    private int scrollsUnderDrag;

    /// The row lit, by `NavKey`, which it keeps when folders inside it come or go.
    private string? litKey;
    /// Where the card is from the pointer: beside it, clear of the name of the row it's over.
    private static readonly Vector CardBeside = new(12, 11);
    /// Where the card was picked up.
    private Point cardHome;
    /// Which card this is, so one going away doesn't take the next with it.
    private int cardRun;

    /// What a row of the pane is, whatever else about it changes.
    private static string NavKey(NavEntry entry) => entry.Kind == NavKind.Folder ? $"folder {entry.Folder}" : $"{entry.Kind} {entry.Title}";

    // MARK: The card

    /// Raises the card over what's picked up, whose icon is `at` a place in the window, and
    /// from there to the pointer.
    private void RaiseCard(UIElement icon, string name, Point at)
    {
        cardRun++;
        DragCard.BeginAnimation(Canvas.LeftProperty, null);
        DragCard.BeginAnimation(Canvas.TopProperty, null);
        DragCardIcon.Child = icon;
        DragCardName.Text = name;
        DragCard.Visibility = Visibility.Visible;
        DragCard.UpdateLayout();
        // Its icon over the row's own.
        var inside = DragCardIcon.TransformToAncestor(DragCard).Transform(default);
        cardHome = new(at.X - inside.X, at.Y - inside.Y);
        CardFollows();
        if (Animates)
        {
            var rise = new TranslateTransform();
            DragCard.RenderTransform = rise;
            rise.BeginAnimation(TranslateTransform.XProperty, new DoubleAnimation(cardHome.X - Canvas.GetLeft(DragCard), 0, FieldLiftTime) { EasingFunction = FieldEase });
            rise.BeginAnimation(TranslateTransform.YProperty, new DoubleAnimation(cardHome.Y - Canvas.GetTop(DragCard), 0, FieldLiftTime) { EasingFunction = FieldEase });
        }
        DragCard.BeginAnimation(OpacityProperty, null);
        DragCard.Opacity = 0;
        FadeTo(DragCard, 1);
    }

    private void RaiseFolderCard(NavEntry entry)
    {
        if (SectionList.ItemContainerGenerator.ContainerFromItem(entry) is ListViewItem row && Named(row, "NavIcon") is { } icon)
        {
            RaiseCard(FolderIcon(), entry.Title, icon.TransformToAncestor(WindowRoot).Transform(default));
        }
    }

    private TextBlock FolderIcon() => new() { Text = "\uE8B7", Style = (Style)FindResource("NavGlyph") };

    /// One login by its tile and name; several by how many, as on the Mac.
    private void RaiseLoginsCard(LoginRow row, int count)
    {
        if (LoginList.ItemContainerGenerator.ContainerFromItem(row) is not ListViewItem item || Named(item, "RowTile") is not { } tile)
        {
            return;
        }
        UIElement icon = count == 1
            ? new ContentControl { Content = row, ContentTemplate = (DataTemplate)FindResource("Tile"), Focusable = false }
            : new TextBlock { Text = "\uE762", Style = (Style)FindResource("NavGlyph"), Margin = new Thickness(6) };
        RaiseCard(icon, count == 1 ? row.Name : $"{count:N0} logins", tile.TransformToAncestor(WindowRoot).Transform(default));
    }

    private void PlaceCard(Point at)
    {
        Canvas.SetLeft(DragCard, at.X);
        Canvas.SetTop(DragCard, at.Y);
    }

    private void CardFollows() => PlaceCard(PointerIn(DragLayer) + CardBeside);

    /// Back to the row it came from, or away where it is.
    private void PutCardDown(bool back)
    {
        if (DragCard.Visibility != Visibility.Visible)
        {
            return;
        }
        var run = ++cardRun;
        if (back && Animates)
        {
            DragCard.BeginAnimation(Canvas.LeftProperty, new DoubleAnimation(cardHome.X, CardReturnTime) { EasingFunction = FieldEase });
            DragCard.BeginAnimation(Canvas.TopProperty, new DoubleAnimation(cardHome.Y, CardReturnTime) { EasingFunction = FieldEase });
            var fade = new DoubleAnimation(0, FieldLiftTime) { BeginTime = CardReturnTime - TimeSpan.FromMilliseconds(40) };
            fade.Completed += (_, _) => HideCard(run);
            DragCard.BeginAnimation(OpacityProperty, fade);
        }
        else
        {
            FadeTo(DragCard, 0, () => HideCard(run));
        }
    }

    private void HideCard(int run)
    {
        if (run == cardRun)
        {
            DragCard.Visibility = Visibility.Collapsed;
            DragCard.RenderTransform = null;
            DragCardIcon.Child = null;
            DragCardName.Text = "";
        }
    }

    /// Where the pointer is in something of the window's, also while Windows runs a drag, when
    /// WPF's mouse says where it was before.
    private static Point PointerIn(FrameworkElement element)
    {
        var pointer = Placement.Pointer();
        return element.PointFromScreen(new Point(pointer.X, pointer.Y));
    }

    private static FrameworkElement? Named(DependencyObject parent, string name)
    {
        for (var index = 0; index < VisualTreeHelper.GetChildrenCount(parent); index++)
        {
            var child = VisualTreeHelper.GetChild(parent, index);
            if ((child as FrameworkElement)?.Name == name)
            {
                return (FrameworkElement)child;
            }
            if (Named(child, name) is { } deeper)
            {
                return deeper;
            }
        }
        return null;
    }

    /// Each time the pointer moves in a drag from this window, wherever it is: the card
    /// follows, over a plain arrow while it's in the window, where a sign for everything that
    /// takes nothing would only flicker; and off the pane, no row is lit.
    private void DragFeedback(object sender, GiveFeedbackEventArgs e)
    {
        CardFollows();
        var inWindow = new Rect(WindowRoot.RenderSize).Contains(PointerIn(WindowRoot));
        e.UseDefaultCursors = !inWindow;
        if (inWindow)
        {
            Mouse.SetCursor(Cursors.Arrow);
        }
        e.Handled = true;
        if (!new Rect(SectionList.RenderSize).Contains(PointerIn(SectionList)))
        {
            ShowDropOn(null);
            StopOpeningUnderDrag();
            scrollUnderDrag.Stop();
        }
    }

    // MARK: The row lit

    /// The pane's row at a height in it: rows meet half way between them, so the light never
    /// goes out from one to the next.
    private NavEntry? NavEntryAt(double y) =>
        NavSlots().Where(slot => y >= slot.Value.Top && y < slot.Value.Bottom).Select(slot => slot.Key).FirstOrDefault();

    /// Lights the row that would take what's dragged, or none.
    private void ShowDropOn(NavEntry? entry)
    {
        var key = entry is null ? null : NavKey(entry);
        if (key == litKey)
        {
            return;
        }
        litKey = key;
        if (LitPlace() is not { } place)
        {
            FadeTo(NavDropFill, 0);
            return;
        }
        if (NavDropFill.Background is null)
        {
            var accent = TryFindResource("SystemAccentColor") is Color color ? color : Color.FromRgb(0, 120, 212);
            NavDropFill.Background = new SolidColorBrush(Color.FromArgb(0x48, accent.R, accent.G, accent.B));
        }
        // From the row it's on, if it is on one; else there at once.
        var glides = Animates && NavDropFill.Opacity > 0;
        var from = Canvas.GetTop(NavDropFill);
        var high = NavDropFill.Height;
        PutLight(place);
        if (glides)
        {
            NavDropFill.BeginAnimation(Canvas.TopProperty, new DoubleAnimation(from, place.Top, DropPassTime) { EasingFunction = FieldEase, FillBehavior = FillBehavior.Stop });
            NavDropFill.BeginAnimation(HeightProperty, new DoubleAnimation(high, place.Height, DropPassTime) { EasingFunction = FieldEase, FillBehavior = FillBehavior.Stop });
        }
        FadeTo(NavDropFill, 1);
    }

    private void PutLight(Rect place)
    {
        NavDropFill.BeginAnimation(Canvas.TopProperty, null);
        NavDropFill.BeginAnimation(HeightProperty, null);
        Canvas.SetLeft(NavDropFill, place.Left);
        Canvas.SetTop(NavDropFill, place.Top);
        NavDropFill.Width = place.Width;
        NavDropFill.Height = place.Height;
    }

    /// Where the lit row is filled: as a selected one is; the Folders heading around its line.
    private Rect? LitPlace()
    {
        if (litKey is null || model.Sections.FirstOrDefault(entry => NavKey(entry) == litKey) is not { } entry
            || SectionList.ItemContainerGenerator.ContainerFromItem(entry) is not ListViewItem { ActualHeight: > 0 } row)
        {
            return null;
        }
        var fill = (entry.IsHeader ? row.Template?.FindName("DropFill", row) as Border : Descendant<Border>(row)) ?? (FrameworkElement)row;
        return fill.TransformToAncestor(SectionList).TransformBounds(new Rect(fill.RenderSize));
    }

    /// The light stays on its row as the pane scrolls.
    private void KeepLightOnRow()
    {
        if (litKey is not null && LitPlace() is { } place)
        {
            PutLight(place);
        }
    }

    // MARK: Scrolling

    /// Near the pane's top or bottom, a drag scrolls it a row at a time, as File Explorer's.
    private void ScrollUnderDrag(double y)
    {
        scrollsUnderDrag = y < ScrollEdge ? -1 : y > SectionList.ActualHeight - ScrollEdge ? 1 : 0;
        if (scrollsUnderDrag == 0)
        {
            scrollUnderDrag.Stop();
        }
        else if (!scrollUnderDrag.IsEnabled)
        {
            scrollUnderDrag.Start();
        }
    }

    private void ScrollStep(object? sender, EventArgs e)
    {
        if (Descendant<ScrollViewer>(SectionList) is not { } scroller || (activeDragFolder is null && activeDragLogins is null))
        {
            scrollUnderDrag.Stop();
            return;
        }
        if (scrollsUnderDrag < 0)
        {
            scroller.LineUp();
        }
        else
        {
            scroller.LineDown();
        }
        SectionList.UpdateLayout();
        AimDrag(PointerIn(SectionList).Y);
    }

    // MARK: A folder going to its place

    /// Does what moves a folder in the pane, to `name`, and slides every row from where it was
    /// to where it is now: the folder's from under the card, which goes as it gets there.
    private void SlideFolder(string folder, string name, Action change)
    {
        var moves = Animates;
#if DEBUG
        moves |= HoldsFoldAt is not null;
#endif
        if (!moves || !SectionList.IsVisible)
        {
            change();
            KeepLightOnRow();
            PutCardDown(back: false);
            return;
        }
        var before = new Dictionary<string, (NavEntry Entry, NavSlot Slot)>();
        foreach (var (entry, slot) in NavSlots())
        {
            // By the names they have afterwards.
            var went = entry is { Kind: NavKind.Folder, Folder: { } old } ? AppModel.Went(old, folder, name) : null;
            before.TryAdd(NavKey(went is null ? entry : entry with { Folder = went }), (entry, slot));
        }
        var light = LitPlace();
        StopFolding();
        change();
        SectionList.UpdateLayout();
        var after = NavSlots();
        var width = SectionList.ActualWidth;
        foreach (var (entry, slot) in after)
        {
            width = slot.Row.ActualWidth;
            if (!before.Remove(NavKey(entry), out var old))
            {
                Slide(slot.Row, 0, 0, fade: (0, 1));
                continue;
            }
            var (down, across) = (old.Slot.Top - slot.Top, old.Entry.IndentWidth - entry.IndentWidth);
            if (entry is { Kind: NavKind.Folder } && entry.Folder == name)
            {
                Panel.SetZIndex(slot.Row, 1);
                if (DragCard.Visibility == Visibility.Visible && Named(slot.Row, "NavIcon") is { } icon)
                {
                    // Where the card has its icon, to where the row has.
                    var carried = DragCardIcon.TransformToAncestor(DragLayer).Transform(default)
                        - icon.TransformToAncestor(WindowRoot).Transform(default);
                    (down, across) = (carried.Y, carried.X);
                    var run = ++cardRun;
                    var from = new Point(Canvas.GetLeft(DragCard), Canvas.GetTop(DragCard));
                    DragCard.BeginAnimation(OpacityProperty, null);
                    foldMoves.Add((DragCard, step =>
                    {
                        PlaceCard(from - carried * step);
                        DragCard.Opacity = Math.Clamp((1 - step) * 2, 0, 1);
                    }));
                    foldEnds.Add(() => HideCard(run));
                }
            }
            Slide(slot.Row, down, 0, across: across);
        }
        foreach (var (entry, slot) in before.Values.Where(old => old.Slot.Bottom > 0 && old.Slot.Top < SectionList.ActualHeight))
        {
            Slide(Leaving(entry, slot, width), 0, 0, fade: (1, 0));
        }
        if (light is { } lit && LitPlace() is { } place)
        {
            PutLight(place);
            foldMoves.Add((NavDropFill, step => Canvas.SetTop(NavDropFill, lit.Top + (place.Top - lit.Top) * step)));
        }
        foldEnds.Add(() => ShowDropOn(null));
        RunFold();
    }

#if DEBUG
    // For checks: a drag without the pointer, which a check can't move.

    internal void LiftFolderForCheck(string folder)
    {
        activeDragFolder = (folder, "check");
        RaiseFolderCard(model.Sections.First(entry => entry.Kind == NavKind.Folder && entry.Folder == folder));
    }

    /// The row at a height in the pane, whether it takes what's dragged, and which is lit.
    internal (string? Row, bool Takes, string? Lit) AimForCheck(double y)
    {
        var takes = AimDrag(y);
        return (NavEntryAt(y) is { } entry ? NavKey(entry) : null, takes, litKey);
    }

    internal Task DropForCheck(string? parent)
    {
        var folder = activeDragFolder!.Value.Folder;
        activeDragFolder = null;
        EndDrag();
        return DropFolderAsync(folder, parent);
    }

    /// Moves a folder as a drop does, unasked.
    internal async Task MoveForCheck(string folder, string? parent)
    {
        LiftFolderForCheck(folder);
        activeDragFolder = null;
        if (await ShowDroppedAsync(folder, parent) is { } moving)
        {
            await FinishDroppedAsync(moving);
        }
    }

    internal bool OpensUnderDragForCheck => openUnderDrag.IsEnabled;
    internal Rect? LightForCheck => litKey is null ? null
        : new(Canvas.GetLeft(NavDropFill), Canvas.GetTop(NavDropFill), NavDropFill.Width, NavDropFill.Height);
    internal bool CardShows => DragCard.Visibility == Visibility.Visible;

    /// Where a folder's icon is drawn, and the card's, in the window.
    internal (Point Row, Point Card) IconsForCheck(string folder)
    {
        UpdateLayout();
        var row = NavSlots().First(slot => slot.Key.Folder == folder).Value.Row;
        return (Named(row, "NavIcon")!.TransformToAncestor(WindowRoot).Transform(default), DragCardIcon.TransformToAncestor(DragLayer).Transform(default));
    }
#endif
}
