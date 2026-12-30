using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Media;
using System.Windows.Media.Animation;
using System.Windows.Threading;

namespace Keystead;

/// Custom fields moving among the others while a login is edited, as on the Mac (its
/// `FieldList`): dragged by its handle, the row itself rises onto a card with a shadow and
/// follows the pointer, while the others slide out of its way; let go, it settles into the
/// gap. Its size never changes, and nothing stands in for it. The order changes once it's let
/// go, so Escape, or Windows taking the mouse away, puts it back. Alt+Up and Alt+Down move it
/// the same way. Motion follows Windows' "Animation effects" setting, but for the row under
/// the pointer.
public partial class MainWindow
{
    /// Its card coming and going, the others making room, and it settling once it's let go.
    private static readonly TimeSpan FieldLiftTime = TimeSpan.FromMilliseconds(120);
    private static readonly TimeSpan FieldPassTime = TimeSpan.FromMilliseconds(180);
    private static readonly TimeSpan FieldSettleTime = TimeSpan.FromMilliseconds(220);
    private static readonly IEasingFunction FieldEase = new CubicEase { EasingMode = EasingMode.EaseOut };

    /// A field whose handle is pressed: where among the others it was, where it would go now,
    /// how far down the list it was pressed, and every row's height.
    private sealed class HeldField(EditedField field, int from, double pressed, double[] heights)
    {
        public EditedField Field { get; } = field;
        public int From { get; } = from;
        public double Pressed { get; } = pressed;
        public double[] Heights { get; } = heights;
        public int To { get; set; } = from;
        /// Whether it has moved since it was pressed.
        public bool Lifted { get; set; }

        public double Height => Heights[From];
        public double Top => Heights.Take(From).Sum();
        /// The other rows, in order.
        public int[] Others { get; } = [.. Enumerable.Range(0, heights.Length).Where(index => index != from)];
        /// Where one of them would be with this one gone.
        public double Closed(int other) => Others.Take(other).Sum(index => Heights[index]);
    }

    private HeldField? heldField;
    /// Which move is under way, so one that was cut short doesn't end the next.
    private int fieldRun;

    private void FieldHandlePressed(object sender, MouseButtonEventArgs e)
    {
        if ((sender as FrameworkElement)?.DataContext is not EditedField field)
        {
            return;
        }
        e.Handled = true;
        HoldField(field, e.GetPosition(FieldsList).Y);
        // The list has the mouse rather than the handle, which moves; off its rows, too.
        if (heldField is not null && FieldsList.CaptureMouse())
        {
            FieldsList.Cursor = Cursors.SizeAll;
        }
        else
        {
            heldField = null;
        }
    }

    private void FieldsMouseMoved(object sender, MouseEventArgs e)
    {
        if (heldField is null)
        {
            return;
        }
        if (e.LeftButton != MouseButtonState.Pressed)
        {
            LetGoOfField(keep: true);
            return;
        }
        DragField(e.GetPosition(FieldsList).Y);
    }

    private void FieldsMouseReleased(object sender, MouseButtonEventArgs e)
    {
        if (heldField is not null)
        {
            LetGoOfField(keep: true);
            e.Handled = true;
        }
    }

    /// Taken away while it's held, as when another window comes to the front.
    private void FieldsLostMouse(object sender, MouseEventArgs e)
    {
        if (e.OriginalSource == FieldsList)
        {
            LetGoOfField(keep: false);
        }
    }

    private void HoldField(EditedField field, double y)
    {
        heldField = null;
        PutFieldsInPlace();
        if (model.Editor?.Fields.IndexOf(field) is not (>= 0 and var from))
        {
            return;
        }
        FieldsList.UpdateLayout();
        heldField = new(field, from, y, [.. FieldRows().Select(row => row.ActualHeight)]);
    }

    /// Follows the pointer, within the list. Past the middle of the row above or below, it
    /// takes that row's place, which slides the other way: by where the pointer is, as the
    /// row stops at the list's ends.
    private void DragField(double y)
    {
        if (heldField is not { } it || FieldRows() is not { } rows || rows.Count != it.Heights.Length)
        {
            return;
        }
        var travel = y - it.Pressed;
        if (!it.Lifted && Math.Abs(travel) < 2)
        {
            return;
        }
        var last = it.Heights.Sum() - it.Height;
        PlaceField(rows[it.From], Math.Clamp(it.Top + travel, 0, last) - it.Top);
        var middle = it.Top + travel + it.Height / 2;
        var to = it.To;
        while (to > 0 && middle < it.Closed(to - 1) + it.Heights[it.Others[to - 1]] / 2)
        {
            to--;
        }
        while (to < it.Others.Length && middle > it.Closed(to) + it.Height + it.Heights[it.Others[to]] / 2)
        {
            to++;
        }
        if (it.Lifted && to == it.To)
        {
            return;
        }
        it.Lifted = true;
        it.To = to;
        for (var other = 0; other < it.Others.Length; other++)
        {
            var index = it.Others[other];
            var place = it.Closed(other) + (other >= to ? it.Height : 0);
            SlideField(rows[index], null, place - it.Heights.Take(index).Sum(), FieldPassTime);
        }
        RaiseField(rows[it.From], to < it.Others.Length ? rows[it.Others[to]] : null);
    }

    /// Let go: it settles into the gap, or goes back to where it was.
    private void LetGoOfField(bool keep)
    {
        if (heldField is not { } it)
        {
            return;
        }
        // First, as giving the mouse back tells of it.
        heldField = null;
        FieldsList.ClearValue(CursorProperty);
        FieldsList.ReleaseMouseCapture();
        if (it.Lifted)
        {
            MoveFieldTo(it.Field, keep ? it.To : it.From, FieldSettleTime);
        }
    }

    /// Alt+Up and Alt+Down in a field's name move the field, its name keeping the keyboard.
    private void FieldNameKeyDown(object sender, KeyEventArgs e)
    {
        if (e.Key != Key.System || e.SystemKey is not (Key.Up or Key.Down) || Keyboard.Modifiers != ModifierKeys.Alt
            || model.Editor is not { } editing || (sender as FrameworkElement)?.DataContext is not EditedField field)
        {
            return;
        }
        e.Handled = true;
        var to = editing.Fields.IndexOf(field) + (e.SystemKey == Key.Up ? -1 : 1);
        if (heldField is null && to >= 0 && to < editing.Fields.Count)
        {
            MoveFieldTo(field, to, FieldPassTime);
        }
    }

    /// Changes the order at once, then slides every row from where it's drawn to its place,
    /// the one moved over the others on its card, which goes once it's there.
    private void MoveFieldTo(EditedField field, int to, TimeSpan time)
    {
        if (model.Editor is not { } editing || !editing.Fields.Contains(field))
        {
            return;
        }
        var drawn = editing.Fields.Zip(FieldRows(), (each, row) => (each, Top: PlaceOf(row) + row.RenderTransform.Value.OffsetY))
            .ToDictionary(row => row.each, row => row.Top);
        // Moving takes its row out of the window and back, and the keyboard off it.
        var typing = Keyboard.FocusedElement as FrameworkElement is { DataContext: EditedField } focused && FieldsList.IsAncestorOf(focused) ? focused : null;
        editing.MoveField(field, to);
        FieldsList.UpdateLayout();
        if (typing is not null)
        {
            typing.Focus();
            Dispatcher.BeginInvoke(DispatcherPriority.Loaded, () =>
            {
                if (Keyboard.FocusedElement is null or Window)
                {
                    typing.Focus();
                }
            });
        }

        var run = ++fieldRun;
        var rows = FieldRows();
        var moved = editing.Fields.IndexOf(field);
        RaiseField(rows[moved], moved + 1 < rows.Count ? rows[moved + 1] : null);
        for (var index = 0; index < rows.Count; index++)
        {
            var from = drawn[editing.Fields[index]] - PlaceOf(rows[index]);
            SlideField(rows[index], from, 0, time, index != moved ? null : () =>
            {
                if (run == fieldRun && heldField is null)
                {
                    RaiseField(null, null);
                }
            });
        }
    }

    /// The fields' rows, top to bottom.
    private List<ContentPresenter> FieldRows() =>
        [.. Enumerable.Range(0, FieldsList.Items.Count).Select(FieldsList.ItemContainerGenerator.ContainerFromIndex).OfType<ContentPresenter>()];

    /// Where a row belongs in the list, wherever it's drawn.
    private static double PlaceOf(ContentPresenter row) => VisualTreeHelper.GetOffset(row).Y;

    private static TranslateTransform ShiftOf(ContentPresenter row)
    {
        if (row.RenderTransform is not TranslateTransform { IsFrozen: false } shift)
        {
            row.RenderTransform = shift = new TranslateTransform();
        }
        return shift;
    }

    /// Draws a row so far from its place, at once.
    private static void PlaceField(ContentPresenter row, double from)
    {
        var shift = ShiftOf(row);
        shift.BeginAnimation(TranslateTransform.YProperty, null);
        shift.Y = from;
    }

    /// Slides a row to so far from its place, from where it's drawn or where it's said to be.
    private static void SlideField(ContentPresenter row, double? from, double to, TimeSpan time, Action? then = null)
    {
        if (!Animates)
        {
            PlaceField(row, to);
            then?.Invoke();
            return;
        }
        if (from is { } start)
        {
            // Said at once, not from the animation's first frame on: another move may come before it.
            PlaceField(row, start);
        }
        var animation = new DoubleAnimation(to, time) { EasingFunction = FieldEase };
        if (then is not null)
        {
            animation.Completed += (_, _) => then();
        }
        ShiftOf(row).BeginAnimation(TranslateTransform.YProperty, animation);
    }

    /// Puts one row on its card, over the others, and the rest down. Lines go between rows, but
    /// not on the one lifted, nor under the gap it leaves, which `below` is the row after.
    private void RaiseField(ContentPresenter? lifted, ContentPresenter? below)
    {
        foreach (var row in FieldRows())
        {
            var up = row == lifted;
            if (row.ContentTemplate.FindName("Lift", row) is Border card && row.ContentTemplate.FindName("Line", row) is Border line)
            {
                if (up)
                {
                    Panel.SetZIndex(row, 1);
                    card.Visibility = Visibility.Visible;
                    FadeTo(card, 1);
                }
                else if (card.Visibility == Visibility.Visible)
                {
                    FadeTo(card, 0, () => PutDown(row, card));
                }
                FadeTo(line, up || row == below ? 0 : 1);
            }
        }
    }

    /// Its card is gone, unless it was lifted again meanwhile.
    private static void PutDown(ContentPresenter row, Border card)
    {
        if (card.Opacity == 0)
        {
            card.Visibility = Visibility.Collapsed;
            row.ClearValue(Panel.ZIndexProperty);
        }
    }

    private static void FadeTo(UIElement element, double to, Action? then = null)
    {
        if (!Animates)
        {
            element.BeginAnimation(OpacityProperty, null);
            element.Opacity = to;
            then?.Invoke();
            return;
        }
        var animation = new DoubleAnimation(to, FieldLiftTime) { EasingFunction = FieldEase };
        if (then is not null)
        {
            animation.Completed += (_, _) => then();
        }
        element.BeginAnimation(OpacityProperty, animation);
    }

    /// Every row in its place at once, with no card.
    private void PutFieldsInPlace()
    {
        fieldRun++;
        foreach (var row in FieldRows())
        {
            row.ClearValue(RenderTransformProperty);
            row.ClearValue(Panel.ZIndexProperty);
            if (row.ContentTemplate.FindName("Lift", row) is Border card && row.ContentTemplate.FindName("Line", row) is Border line)
            {
                card.BeginAnimation(OpacityProperty, null);
                card.Opacity = 0;
                card.Visibility = Visibility.Collapsed;
                line.BeginAnimation(OpacityProperty, null);
                line.Opacity = 1;
            }
        }
    }

#if DEBUG
    /// Presses a field's handle, drags it so far, and lets go, for checks.
    internal void HoldFieldForCheck(string name) => HoldField(model.Editor!.Fields.First(field => field.Name == name), 1000);

    internal void DragFieldForCheck(double by) => DragField(1000 + by);

    internal void LetGoForCheck(bool keep) => LetGoOfField(keep);

    internal void FocusFieldNameForCheck(int row) => Descendant<TextBox>(FieldRows()[row])!.Focus();

    /// Each field's row as drawn: its name, where, how much of its card and its line show, and
    /// whether it's over the others.
    internal List<(string Name, double Top, double Card, double Line, bool Over)> DrawnFields()
    {
        FieldsList.UpdateLayout();
        return [.. FieldRows().Select(row => (((EditedField)row.Content).Name, PlaceOf(row) + row.RenderTransform.Value.OffsetY,
            row.ContentTemplate.FindName("Lift", row) is Border { Visibility: Visibility.Visible } card ? card.Opacity : 0,
            ((Border)row.ContentTemplate.FindName("Line", row)).Opacity, Panel.GetZIndex(row) > 0))];
    }

    /// Where a part of a field's row is across the window, and how wide.
    internal (double Left, double Width) FieldPart<T>(int row, string? named = null) where T : FrameworkElement
    {
        var part = named is null ? Descendant<T>(FieldRows()[row])! : (T)FieldRows()[row].ContentTemplate.FindName(named, FieldRows()[row]);
        return (part.TransformToAncestor(this).Transform(default).X, part.ActualWidth);
    }
#endif
}
