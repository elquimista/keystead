using System.Windows;
using System.Windows.Controls;

namespace Keystead;

/// A row of a card, as the Mac's forms lay theirs out: what it is at the left, its value at the
/// right, then its buttons. Its three children, in that order. The label gets all the room the
/// value leaves, so only a long name beside a long value ends in …; it never takes more than
/// its share of the row then, so the value stays readable too.
internal sealed class LabelledRow : Panel
{
    /// The label's share of the row when both it and the value are long.
    private const double LabelShare = 0.45;

    /// What each text gets beyond what it asks for: rounding to whole pixels can take a sliver
    /// back, and a text a sliver short ends in … with room to spare.
    private const double Slack = 1;

    private double labelWidth;

    protected override Size MeasureOverride(Size available)
    {
        var (label, value, buttons) = (InternalChildren[0], InternalChildren[1], InternalChildren[2]);
        var unbounded = new Size(double.PositiveInfinity, available.Height);
        buttons.Measure(unbounded);
        label.Measure(unbounded);
        value.Measure(unbounded);
        if (double.IsInfinity(available.Width))
        {
            labelWidth = label.DesiredSize.Width;
        }
        else
        {
            var room = Math.Max(0, available.Width - buttons.DesiredSize.Width);
            labelWidth = Math.Min(label.DesiredSize.Width + Slack,
                Math.Max(room - value.DesiredSize.Width - Slack, room * LabelShare));
            label.Measure(new Size(labelWidth, available.Height));
            value.Measure(new Size(room - labelWidth, available.Height));
        }
        return new Size(
            labelWidth + value.DesiredSize.Width + buttons.DesiredSize.Width,
            Math.Max(label.DesiredSize.Height, Math.Max(value.DesiredSize.Height, buttons.DesiredSize.Height)));
    }

    protected override Size ArrangeOverride(Size final)
    {
        var buttonsWidth = InternalChildren[2].DesiredSize.Width;
        InternalChildren[0].Arrange(new Rect(0, 0, labelWidth, final.Height));
        InternalChildren[1].Arrange(new Rect(labelWidth, 0, Math.Max(0, final.Width - labelWidth - buttonsWidth), final.Height));
        InternalChildren[2].Arrange(new Rect(Math.Max(0, final.Width - buttonsWidth), 0, buttonsWidth, final.Height));
        return final;
    }
}
