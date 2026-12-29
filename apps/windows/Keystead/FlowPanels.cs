using System.Windows;
using System.Windows.Controls;

namespace Keystead;

/// Buttons in a row at the right, going on to another row, as far right, when they don't fit.
internal sealed class RightFlow : Panel
{
    /// Between buttons, across and down.
    private const double Gap = 8;

    protected override Size MeasureOverride(Size available)
    {
        foreach (UIElement child in InternalChildren)
        {
            child.Measure(new Size(double.PositiveInfinity, double.PositiveInfinity));
        }
        var rows = Rows(available.Width);
        return new Size(
            rows.Count == 0 ? 0 : Math.Min(available.Width, rows.Max(Wide)),
            rows.Sum(Tall) + Gap * Math.Max(0, rows.Count - 1));
    }

    protected override Size ArrangeOverride(Size final)
    {
        var y = 0.0;
        foreach (var row in Rows(final.Width))
        {
            var x = Math.Max(0, final.Width - Wide(row));
            foreach (var child in row)
            {
                child.Arrange(new Rect(x, y, child.DesiredSize.Width, Tall(row)));
                x += child.DesiredSize.Width + Gap;
            }
            y += Tall(row) + Gap;
        }
        return final;
    }

    private static double Wide(List<UIElement> row) => row.Sum(child => child.DesiredSize.Width) + Gap * (row.Count - 1);

    private static double Tall(List<UIElement> row) => row.Max(child => child.DesiredSize.Height);

    /// The buttons that show, as many to a row as fit.
    private List<List<UIElement>> Rows(double width)
    {
        var rows = new List<List<UIElement>>();
        foreach (UIElement child in InternalChildren)
        {
            if (child.Visibility == Visibility.Collapsed)
            {
                continue;
            }
            // Half a pixel over is rounding, not a button too many.
            if (rows.Count == 0 || Wide(rows[^1]) + Gap + child.DesiredSize.Width > width + 0.5)
            {
                rows.Add([]);
            }
            rows[^1].Add(child);
        }
        return rows;
    }
}

/// A warning's title, text and buttons, its three children in that order: the buttons at the
/// right of the title when both fit there, as the Mac has them, otherwise under the text.
internal sealed class WarningLayout : Panel
{
    private const double Gap = 16;
    private bool beside;

    protected override Size MeasureOverride(Size available)
    {
        var (title, text, buttons) = (InternalChildren[0], InternalChildren[1], InternalChildren[2]);
        var unbounded = new Size(double.PositiveInfinity, double.PositiveInfinity);
        title.Measure(unbounded);
        buttons.Measure(unbounded);
        beside = title.DesiredSize.Width + Gap + buttons.DesiredSize.Width <= available.Width;
        text.Measure(new Size(available.Width, double.PositiveInfinity));
        if (!beside)
        {
            title.Measure(new Size(available.Width, double.PositiveInfinity));
            buttons.Measure(new Size(available.Width, double.PositiveInfinity));
        }
        var width = beside
            ? Math.Max(title.DesiredSize.Width + Gap + buttons.DesiredSize.Width, text.DesiredSize.Width)
            : Math.Max(title.DesiredSize.Width, Math.Max(text.DesiredSize.Width, buttons.DesiredSize.Width));
        return new Size(width, Top + text.DesiredSize.Height + (beside ? 0 : 8 + buttons.DesiredSize.Height));
    }

    /// Where the text starts: under the title, or the buttons beside it.
    private double Top => beside
        ? Math.Max(InternalChildren[0].DesiredSize.Height, InternalChildren[2].DesiredSize.Height) + 4
        : InternalChildren[0].DesiredSize.Height + 2;

    protected override Size ArrangeOverride(Size final)
    {
        var (title, text, buttons) = (InternalChildren[0], InternalChildren[1], InternalChildren[2]);
        var (tall, wide) = (buttons.DesiredSize.Height, buttons.DesiredSize.Width);
        text.Arrange(new Rect(0, Top, final.Width, text.DesiredSize.Height));
        if (beside)
        {
            title.Arrange(new Rect(0, (Top - 4 - title.DesiredSize.Height) / 2, title.DesiredSize.Width, title.DesiredSize.Height));
            buttons.Arrange(new Rect(final.Width - wide, 0, wide, tall));
        }
        else
        {
            title.Arrange(new Rect(0, 0, final.Width, title.DesiredSize.Height));
            buttons.Arrange(new Rect(0, Top + text.DesiredSize.Height + 8, Math.Min(wide, final.Width), tall));
        }
        return final;
    }
}
