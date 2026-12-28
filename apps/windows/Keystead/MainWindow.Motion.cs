using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;
using System.Windows.Media.Animation;

namespace Keystead;

/// Moving between pages, as Windows 11's own apps move. Setting up slides each page in from
/// the right going on and from the left going back, as Settings does going into a page and
/// out, while the app's mark goes from where it was to where it is on the next page, growing
/// or shrinking, as the Mac's does between its welcome and its forms; the welcome page and the lock screen rise into place a part at a time, as Windows'
/// own first screens do; the unlocked window and each of its pages (the logins, People,
/// Groups, Recently deleted, your account) rise in, as Settings' pages do. The working page
/// fades in only if it's still there a moment later, so a quick unlock doesn't flash it.
/// Motion follows Windows' "Animation effects" setting, and stays off for snapshots.
public partial class MainWindow
{
    /// Windows 11's curve for something coming to rest: fast, then easing into place.
    private static readonly IEasingFunction Settle = new BezierEase(0.1, 0.9, 0.2, 1);

    private static readonly TimeSpan Glide = TimeSpan.FromMilliseconds(420);

    /// The mark's own curve between pages: easing in and out, so its growing or shrinking
    /// shows, as the Mac's does, rather than snapping most of the way at once.
    private static readonly IEasingFunction Morph = new BezierEase(0.4, 0, 0.2, 1);
    private static readonly TimeSpan MorphTime = TimeSpan.FromMilliseconds(400);
    private static readonly TimeSpan Fade = TimeSpan.FromMilliseconds(220);

    /// What the unlocked window shows, by kind: a page of its own rises in when it changes.
    private object? shownPlace;

    /// Whether the window has drawn itself once. Until it has, the page it opens on waits,
    /// hidden, so its motion isn't spent before the window shows.
    private bool drawnOnce;
    private (Phase? From, Phase To, FrameworkElement Page)? waitingToEnter;

    /// Where the app's mark sat on the page being left, taken just before it goes.
    private Rect? markLeaving;

    /// The page's parts, which slide in one by one around its mark.
    private Panel? PartsOf(FrameworkElement page) => page switch
    {
        ScrollViewer { Content: Panel inside } => inside,
        _ when page == WaitingPage => WaitingPanel.Visibility == Visibility.Visible ? WaitingPanel : FinishPanel,
        Panel panel => panel,
        _ => null,
    };

    /// The app's mark on a page of setting up: the first picture on it.
    private FrameworkElement? MarkOf(Phase phase) =>
        Depth(phase) is not null && PageOf(phase) is { } page && PartsOf(page) is { } parts
            ? parts.Children.OfType<Image>().FirstOrDefault()
            : null;

    private Rect Bounds(FrameworkElement element) =>
        element.TransformToAncestor(WindowRoot).TransformBounds(new Rect(element.RenderSize));

    /// Called before the page changes: where its mark is, to move from.
    private void NoteLeavingMark() =>
        markLeaving = Animates && drawnOnce && shownPhase is { } leaving && MarkOf(leaving) is { IsVisible: true } mark
            ? Bounds(mark)
            : null;

    /// How far into setting up a page is: further slides in from the right, back from the left.
    private static int? Depth(Phase phase) => phase switch
    {
        Phase.Welcome => 0,
        Phase.JoinTeam or Phase.NewServer or Phase.AddThisPc or Phase.Recover => 1,
        Phase.RecoverWithHelp => 2,
        Phase.ChooseUnlock or Phase.AddingThisPc => 3,
        Phase.WaitingForOwner => 4,
        _ => null,
    };

    private FrameworkElement? PageOf(Phase phase) => phase switch
    {
        Phase.Welcome => WelcomePage,
        Phase.JoinTeam => JoinPage,
        Phase.NewServer => NewServerPage,
        Phase.AddThisPc => AddThisPcPage,
        Phase.Recover => RecoverPage,
        Phase.RecoverWithHelp => RecoverWithHelpPage,
        Phase.ChooseUnlock => UnlockChoicePage,
        Phase.AddingThisPc or Phase.WaitingForOwner => WaitingPage,
        Phase.Working => WorkingPage,
        Phase.Locked => LockedPage,
        Phase.Unlocked => UnlockedPage,
        _ => null,
    };

    /// The page for `to` comes in, as it suits where it came from.
    private void MovePageIn(Phase? from, Phase to)
    {
        if (!Animates || PageOf(to) is not { } page)
        {
            return;
        }
        if (!drawnOnce)
        {
            if (waitingToEnter is { } earlier)
            {
                earlier.Page.ClearValue(OpacityProperty);
            }
            else
            {
                ContentRendered += EnterOnceDrawn;
            }
            waitingToEnter = (from, to, page);
            page.Opacity = 0;
            UpdateLine.Opacity = 0;
            return;
        }
        // Under the page, once its parts are nearly in.
        FadeInLater(UpdateLine, TimeSpan.FromMilliseconds(200));
        var (was, now) = (from is { } before ? Depth(before) : null, Depth(to));
        if (to == Phase.Welcome && was is null)
        {
            RiseInTurn(PartsOf(WelcomePage)!, 28, 45);
        }
        else if (was is { } a && now is { } b && a != b)
        {
            if (!MoveMarkAcross(to, page, b > a ? 64 : -64))
            {
                SlideIn(page, b > a ? 64 : -64);
            }
        }
        else if (to == Phase.Locked)
        {
            RiseInTurn(LockedPage, 20, 50);
        }
        else if (to == Phase.Working)
        {
            FadeInLater(page, TimeSpan.FromMilliseconds(150));
        }
        else
        {
            RiseIn(page, 24);
        }
    }

    private void EnterOnceDrawn(object? sender, EventArgs e)
    {
        ContentRendered -= EnterOnceDrawn;
        drawnOnce = true;
        if (waitingToEnter is { } entering)
        {
            waitingToEnter = null;
            entering.Page.ClearValue(OpacityProperty);
            UpdateLine.ClearValue(OpacityProperty);
            MovePageIn(entering.From, entering.To);
        }
    }

    /// Once unlocked, a page of another kind rises in: going from the logins to People, say,
    /// but not from one folder to another, which only changes the list.
    private void MovePlaceIn(bool phaseChanged)
    {
        if (model.Phase != Phase.Unlocked)
        {
            shownPlace = null;
            return;
        }
        FrameworkElement place = model.IsAccountPage ? AccountPage
            : model.IsPeoplePage ? PeoplePane
            : model.IsGroupsPage ? GroupsPane
            : model.IsDeletedPage ? DeletedPane
            : LoginsPane;
        var was = shownPlace;
        shownPlace = place;
        if (was is not null && was != place && !phaseChanged && Animates)
        {
            RiseIn(place, 20);
        }
    }

    /// The page's parts slide in, all but its mark, which goes from where the last page's was,
    /// growing or shrinking to its own size. False when there's no mark to move.
    private bool MoveMarkAcross(Phase to, FrameworkElement page, double fromX)
    {
        var from = markLeaving;
        markLeaving = null;
        if (from is not { } was || MarkOf(to) is not { } mark || PartsOf(page) is not { } parts)
        {
            return false;
        }
        page.RenderTransform = null;
        page.BeginAnimation(OpacityProperty, null);
        foreach (UIElement part in parts.Children)
        {
            part.RenderTransform = null;
        }
        UpdateLayout();
        if (!mark.IsVisible || mark.RenderSize.Width <= 0)
        {
            return false;
        }
        var now = Bounds(mark);
        // The rest keeps to the mark's foot as it grows or shrinks, as the Mac's layout moves
        // with its mark, so the mark never passes over the words under it.
        var drop = was.Bottom - now.Bottom;
        foreach (UIElement part in parts.Children)
        {
            if (part != mark && part.Visibility == Visibility.Visible)
            {
                var shift = new TranslateTransform(fromX, drop);
                part.RenderTransform = shift;
                part.BeginAnimation(OpacityProperty, new DoubleAnimation(0, 1, Fade) { FillBehavior = FillBehavior.Stop });
                shift.BeginAnimation(TranslateTransform.XProperty, new DoubleAnimation(fromX, 0, Glide) { EasingFunction = Settle });
                shift.BeginAnimation(TranslateTransform.YProperty, new DoubleAnimation(drop, 0, MorphTime) { EasingFunction = Morph });
            }
        }
        var scale = was.Width / now.Width;
        var size = new ScaleTransform(scale, scale);
        var place = new TranslateTransform(was.X - now.X, was.Y - now.Y);
        mark.RenderTransformOrigin = new Point(0, 0);
        mark.RenderTransform = new TransformGroup { Children = { size, place } };
        DoubleAnimation To0(double start) => new(start, 0, MorphTime) { EasingFunction = Morph };
        DoubleAnimation To1(double start) => new(start, 1, MorphTime) { EasingFunction = Morph };
        size.BeginAnimation(ScaleTransform.ScaleXProperty, To1(scale));
        size.BeginAnimation(ScaleTransform.ScaleYProperty, To1(scale));
        place.BeginAnimation(TranslateTransform.XProperty, To0(was.X - now.X));
        place.BeginAnimation(TranslateTransform.YProperty, To0(was.Y - now.Y));
        return true;
    }

    private static void SlideIn(FrameworkElement page, double fromX)
    {
        var shift = new TranslateTransform(fromX, 0);
        page.RenderTransform = shift;
        page.BeginAnimation(OpacityProperty, new DoubleAnimation(0, 1, Fade) { FillBehavior = FillBehavior.Stop });
        shift.BeginAnimation(TranslateTransform.XProperty, new DoubleAnimation(fromX, 0, Glide) { EasingFunction = Settle });
    }

    private static void RiseIn(FrameworkElement page, double rise)
    {
        var shift = new TranslateTransform(0, rise);
        page.RenderTransform = shift;
        page.BeginAnimation(OpacityProperty, new DoubleAnimation(0, 1, Fade) { FillBehavior = FillBehavior.Stop });
        shift.BeginAnimation(TranslateTransform.YProperty, new DoubleAnimation(rise, 0, Glide) { EasingFunction = Settle });
    }

    /// Each part of the page rises in a moment after the one above it.
    private static void RiseInTurn(Panel page, double rise, int stepMilliseconds)
    {
        page.RenderTransform = null;
        page.BeginAnimation(OpacityProperty, null);
        var start = TimeSpan.Zero;
        foreach (UIElement part in page.Children)
        {
            if (part.Visibility != Visibility.Visible)
            {
                continue;
            }
            var fade = new DoubleAnimationUsingKeyFrames { FillBehavior = FillBehavior.Stop };
            fade.KeyFrames.Add(new DiscreteDoubleKeyFrame(0, KeyTime.FromTimeSpan(TimeSpan.Zero)));
            fade.KeyFrames.Add(new LinearDoubleKeyFrame(0, KeyTime.FromTimeSpan(start)));
            fade.KeyFrames.Add(new LinearDoubleKeyFrame(1, KeyTime.FromTimeSpan(start + Fade)));
            part.BeginAnimation(OpacityProperty, fade);
            var shift = new TranslateTransform(0, rise);
            part.RenderTransform = shift;
            var move = new DoubleAnimationUsingKeyFrames();
            move.KeyFrames.Add(new DiscreteDoubleKeyFrame(rise, KeyTime.FromTimeSpan(TimeSpan.Zero)));
            move.KeyFrames.Add(new LinearDoubleKeyFrame(rise, KeyTime.FromTimeSpan(start)));
            move.KeyFrames.Add(new EasingDoubleKeyFrame(0, KeyTime.FromTimeSpan(start + Glide), Settle));
            shift.BeginAnimation(TranslateTransform.YProperty, move);
            start += TimeSpan.FromMilliseconds(stepMilliseconds);
        }
    }

    private static void FadeInLater(FrameworkElement page, TimeSpan wait)
    {
        var fade = new DoubleAnimationUsingKeyFrames { FillBehavior = FillBehavior.Stop };
        fade.KeyFrames.Add(new DiscreteDoubleKeyFrame(0, KeyTime.FromTimeSpan(TimeSpan.Zero)));
        fade.KeyFrames.Add(new LinearDoubleKeyFrame(0, KeyTime.FromTimeSpan(wait)));
        fade.KeyFrames.Add(new LinearDoubleKeyFrame(1, KeyTime.FromTimeSpan(wait + Fade)));
        page.BeginAnimation(OpacityProperty, fade);
    }
}

/// A timing curve from (0, 0) to (1, 1) by its two control points, as CSS's cubic-bezier and
/// Windows' key splines give theirs.
internal sealed class BezierEase(double x1, double y1, double x2, double y2) : IEasingFunction
{
    public double Ease(double normalizedTime)
    {
        var t = normalizedTime;
        if (t <= 0)
        {
            return 0;
        }
        if (t >= 1)
        {
            return 1;
        }
        // Where the curve is at that time: a few steps of Newton's method, then halving.
        var s = t;
        for (var step = 0; step < 8; step++)
        {
            var off = Curve(s, x1, x2) - t;
            if (Math.Abs(off) < 1e-6)
            {
                return Curve(s, y1, y2);
            }
            var slope = Slope(s, x1, x2);
            if (Math.Abs(slope) < 1e-6)
            {
                break;
            }
            s = Math.Clamp(s - off / slope, 0, 1);
        }
        double low = 0, high = 1;
        s = t;
        for (var step = 0; step < 30; step++)
        {
            var x = Curve(s, x1, x2);
            if (Math.Abs(x - t) < 1e-6)
            {
                break;
            }
            if (x < t)
            {
                low = s;
            }
            else
            {
                high = s;
            }
            s = (low + high) / 2;
        }
        return Curve(s, y1, y2);
    }

    private static double Curve(double s, double p1, double p2) =>
        3 * (1 - s) * (1 - s) * s * p1 + 3 * (1 - s) * s * s * p2 + s * s * s;

    private static double Slope(double s, double p1, double p2) =>
        3 * (1 - s) * (1 - s) * p1 + 6 * (1 - s) * s * (p2 - p1) + 3 * s * s * (1 - p2);
}
