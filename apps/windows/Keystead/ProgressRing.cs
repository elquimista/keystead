using System.Windows;
using System.Windows.Automation.Peers;
using System.Windows.Media;
using System.Windows.Media.Animation;

namespace Keystead;

/// A wait whose end isn't known, as Windows 11's ProgressRing shows one: an arc in the
/// accent colour that grows and shrinks as it goes round, where the Mac has its spinner.
/// WPF has no ring of its own, and a short indeterminate bar reads as a dash, so it's drawn
/// here. It turns only while it shows; a snapshot draws it part way round.
internal sealed class ProgressRing : FrameworkElement
{
    /// Where in its turn the ring starts, so a picture taken at once shows an arc, not a dot.
    private const double StartPhase = 0.3;

    public static readonly DependencyProperty ForegroundProperty = DependencyProperty.Register(
        nameof(Foreground), typeof(Brush), typeof(ProgressRing),
        new FrameworkPropertyMetadata(Brushes.DodgerBlue, FrameworkPropertyMetadataOptions.AffectsRender));

    private static readonly DependencyProperty PhaseProperty = DependencyProperty.Register(
        "Phase", typeof(double), typeof(ProgressRing),
        new FrameworkPropertyMetadata(StartPhase, FrameworkPropertyMetadataOptions.AffectsRender));

    public ProgressRing()
    {
        Width = 16;
        Height = 16;
        SetResourceReference(ForegroundProperty, "AccentFillColorDefaultBrush");
        IsVisibleChanged += (_, _) => Turn(IsVisible);
    }

    public Brush Foreground
    {
        get => (Brush)GetValue(ForegroundProperty);
        set => SetValue(ForegroundProperty, value);
    }

    private void Turn(bool on) => BeginAnimation(PhaseProperty, on
        ? new DoubleAnimation(StartPhase, StartPhase + 1, TimeSpan.FromSeconds(2)) { RepeatBehavior = RepeatBehavior.Forever }
        : null);

    protected override void OnRender(DrawingContext drawing)
    {
        var size = Math.Min(ActualWidth, ActualHeight);
        if (size <= 0)
        {
            return;
        }
        // As thick as Windows draws it: 2 at 16, 4 at 32.
        var thickness = Math.Max(1.5, size / 8);
        var radius = (size - thickness) / 2;
        var center = new Point(ActualWidth / 2, ActualHeight / 2);
        var phase = (double)GetValue(PhaseProperty);
        var t = phase - Math.Floor(phase);
        static double Ease(double x) => x < 0.5 ? 4 * x * x * x : 1 - Math.Pow(-2 * x + 2, 3) / 2;
        // The head runs ahead in the first half of a turn and the tail catches up in the
        // second, while the whole ring turns: by a quarter more than once round, so each turn
        // starts where the last one ended.
        var head = 270 * Ease(Math.Min(1, t * 2));
        var tail = 270 * Ease(Math.Max(0, t * 2 - 1));
        var turn = 450 * t - 90;
        var from = turn + tail;
        var sweep = head - tail + 12;
        Point At(double degrees)
        {
            var radians = degrees * Math.PI / 180;
            return new Point(center.X + radius * Math.Cos(radians), center.Y + radius * Math.Sin(radians));
        }
        var arc = new StreamGeometry();
        using (var context = arc.Open())
        {
            context.BeginFigure(At(from), false, false);
            context.ArcTo(At(from + sweep), new Size(radius, radius), 0, sweep > 180, SweepDirection.Clockwise, true, false);
        }
        arc.Freeze();
        var pen = new Pen(Foreground, thickness) { StartLineCap = PenLineCap.Round, EndLineCap = PenLineCap.Round };
        drawing.DrawGeometry(null, pen, arc);
    }

    protected override AutomationPeer OnCreateAutomationPeer() => new RingPeer(this);

    /// Read out as a progress bar, as Windows' own ring is.
    private sealed class RingPeer(ProgressRing ring) : FrameworkElementAutomationPeer(ring)
    {
        protected override AutomationControlType GetAutomationControlTypeCore() => AutomationControlType.ProgressBar;
        protected override string GetClassNameCore() => nameof(ProgressRing);
    }
}
