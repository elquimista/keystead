using System.Globalization;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Media;
using System.Windows.Media.Animation;
using System.Windows.Threading;

namespace Keystead;

/// The window's finish, as Windows 11's own apps have it: dialogs ease in and give the
/// keyboard back where it was when they close; a login's details ease in as it's picked;
/// copy buttons turn into a checkmark for a moment; and the window opens where you left it.
/// Motion follows Windows' "Animation effects" setting.
public partial class MainWindow
{
    /// Off for snapshots, which draw a moment that mustn't be mid-motion.
    internal static bool Animations { get; set; } = true;

    private static bool Animates => Animations && SystemParameters.ClientAreaAnimation;

    private FrameworkElement[] Dialogs => [AskOverlay, PickOverlay, KitOverlay, AddDeviceOverlay, ShareOverlay,
        JobOverlay, HistoryOverlay, PortOverlay, HelpOverlay, GroupOverlay, SetPasswordOverlay, PasswordOverlay];

    /// Where the keyboard was before a dialog opened, for when they've all closed.
    private IInputElement? focusBeforeDialog;

    private void WatchDialogs()
    {
        foreach (var dialog in Dialogs)
        {
            dialog.IsVisibleChanged += (_, e) =>
            {
                if ((bool)e.NewValue)
                {
                    DialogOpened(dialog);
                }
                else
                {
                    DialogClosed();
                }
            };
        }
    }

    private void DialogOpened(FrameworkElement dialog)
    {
        if (Keyboard.FocusedElement is DependencyObject focused && !Dialogs.Any(each => each.IsAncestorOf(focused)))
        {
            focusBeforeDialog = Keyboard.FocusedElement;
        }
        if (!Animates)
        {
            return;
        }
        // Its backdrop fades in and the dialog grows into place, as Windows 11's dialogs open.
        dialog.BeginAnimation(OpacityProperty, new DoubleAnimation(0, 1, TimeSpan.FromMilliseconds(120)));
        if (dialog is Panel { Children.Count: > 0 } panel && panel.Children[0] is FrameworkElement box)
        {
            var scale = new ScaleTransform(0.96, 0.96);
            box.RenderTransformOrigin = new Point(0.5, 0.5);
            box.RenderTransform = scale;
            var grow = new DoubleAnimation(0.96, 1, TimeSpan.FromMilliseconds(220)) { EasingFunction = new CubicEase { EasingMode = EasingMode.EaseOut } };
            scale.BeginAnimation(ScaleTransform.ScaleXProperty, grow);
            scale.BeginAnimation(ScaleTransform.ScaleYProperty, grow);
        }
    }

    private void DialogClosed()
    {
        if (!IsVisible)
        {
            return;
        }
        if (Dialogs.Any(each => each.IsVisible))
        {
            // One over another closed, as the password dialog over Change password: the
            // keyboard goes back into the one still open.
            Dispatcher.BeginInvoke(DispatcherPriority.Input, () =>
            {
                if (Dialogs.LastOrDefault(each => each.IsVisible) is { } open
                    && !(Keyboard.FocusedElement is DependencyObject focused && open.IsAncestorOf(focused)))
                {
                    open.MoveFocus(new TraversalRequest(FocusNavigationDirection.First));
                }
            });
            return;
        }
        var back = focusBeforeDialog;
        focusBeforeDialog = null;
        Dispatcher.BeginInvoke(DispatcherPriority.Input, () =>
        {
            // Something in the window already has it, as a field a dialog's answer opened.
            if (Keyboard.FocusedElement is UIElement { IsVisible: true } now && IsAncestorOf(now) && now is not Window)
            {
                return;
            }
            if (back is UIElement { IsVisible: true } element && IsAncestorOf(element))
            {
                Keyboard.Focus(element);
            }
            else if (model.ShowsLogins)
            {
                FocusSelectedLogin();
            }
        });
    }

    // MARK: A login's details

    private object? shownDetails;

    /// The details ease in when another login is picked, as Windows 11's content does.
    private void EaseInDetails()
    {
        var picked = model.Selected?.Id;
        if (Equals(picked, shownDetails))
        {
            return;
        }
        shownDetails = picked;
        if (!Animates || picked is null || model.Editor is not null)
        {
            return;
        }
        var shift = new TranslateTransform(0, 8);
        DetailsPanel.RenderTransform = shift;
        var ease = new CubicEase { EasingMode = EasingMode.EaseOut };
        DetailsPanel.BeginAnimation(OpacityProperty, new DoubleAnimation(0, 1, TimeSpan.FromMilliseconds(160)));
        shift.BeginAnimation(TranslateTransform.YProperty, new DoubleAnimation(8, 0, TimeSpan.FromMilliseconds(220)) { EasingFunction = ease });
    }

    // MARK: Copying

    /// A copy button says it copied, a checkmark for a moment, as Windows 11's do.
    private static void ShowCopied(object sender)
    {
        if (sender is not Button button)
        {
            return;
        }
        TextBlock? glyph = button.Content as TextBlock;
        if (glyph is null && button.Content is Panel { Children.Count: > 0 } panel)
        {
            glyph = panel.Children[0] as TextBlock;
        }
        if (glyph is null && button.Content is string)
        {
            var was = button.Content;
            button.Content = "";
            Restore(() => button.Content = was);
            return;
        }
        if (glyph is null || glyph.Text == "")
        {
            return;
        }
        var text = glyph.Text;
        glyph.Text = "";
        Restore(() => glyph.Text = text);
    }

    private static void Restore(Action back)
    {
        var timer = new DispatcherTimer { Interval = TimeSpan.FromSeconds(1.5) };
        timer.Tick += (_, _) =>
        {
            timer.Stop();
            back();
        };
        timer.Start();
    }

    // MARK: The empty list

    private void ShowEmptyList()
    {
        EmptyGlyph.Text = model.EmptyGlyph;
        EmptyGlyph.Visibility = Visible(!model.EmptyBusy);
        EmptyRing.Visibility = Visible(model.EmptyBusy);
        EmptyHint.Text = model.EmptyHint;
        EmptyHint.Visibility = Visible(model.EmptyHint.Length > 0);
        EmptyAction.Visibility = Visible(model.EmptyAction != EmptyActions.None);
        EmptyAction.Content = model.EmptyAction switch
        {
            EmptyActions.ClearSearch => "Clear search",
            EmptyActions.SearchAll => "Search all logins",
            _ => "New login",
        };
    }

    private void EmptyActionClicked(object sender, RoutedEventArgs e)
    {
        switch (model.EmptyAction)
        {
            case EmptyActions.ClearSearch:
                model.Search = "";
                SearchBox.Focus();
                break;
            case EmptyActions.SearchAll:
                SearchAllClicked(sender, e);
                break;
            case EmptyActions.NewLogin:
                model.NewLogin();
                break;
        }
    }

    // MARK: Where the window was

    /// Opens where you left it, maximised or not, if that's still on a screen.
    private void ReturnToWindowPlace()
    {
        var parts = model.Settings.WindowPlace.Split(',');
        if (parts.Length != 5
            || !double.TryParse(parts[0], NumberStyles.Float, CultureInfo.InvariantCulture, out var left)
            || !double.TryParse(parts[1], NumberStyles.Float, CultureInfo.InvariantCulture, out var top)
            || !double.TryParse(parts[2], NumberStyles.Float, CultureInfo.InvariantCulture, out var width)
            || !double.TryParse(parts[3], NumberStyles.Float, CultureInfo.InvariantCulture, out var height))
        {
            return;
        }
        var screen = new Rect(SystemParameters.VirtualScreenLeft, SystemParameters.VirtualScreenTop,
            SystemParameters.VirtualScreenWidth, SystemParameters.VirtualScreenHeight);
        // Enough of its title bar on a screen to take hold of.
        if (width < MinWidth || height < MinHeight || !screen.IntersectsWith(new Rect(left + 40, top, Math.Max(width - 80, 1), 32)))
        {
            return;
        }
        WindowStartupLocation = WindowStartupLocation.Manual;
        Left = left;
        Top = top;
        Width = width;
        Height = height;
        if (parts[4] == "max")
        {
            WindowState = WindowState.Maximized;
        }
    }

    private void KeepWindowPlace()
    {
        var bounds = WindowState == WindowState.Normal ? new Rect(Left, Top, ActualWidth, ActualHeight) : RestoreBounds;
        if (bounds.IsEmpty || bounds.Width <= 0)
        {
            return;
        }
        model.Settings.WindowPlace = string.Join(",", new[] { bounds.Left, bounds.Top, bounds.Width, bounds.Height }
            .Select(value => Math.Round(value).ToString(CultureInfo.InvariantCulture)))
            + (WindowState == WindowState.Maximized ? ",max" : ",normal");
    }
}
