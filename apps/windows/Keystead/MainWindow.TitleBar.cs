using System.Windows;
using System.Windows.Controls;
using System.Windows.Interop;
using System.Windows.Shell;

namespace Keystead;

/// The title bar, as Windows 11's own apps have one: the window's content runs up into it,
/// over Mica, with the pane's button, Back and Forward at its left, then the app's icon and
/// name, greyed while another window is in front. Windows still draws its own minimize,
/// maximize and close buttons at the right, so they keep their snap layouts, and dragging
/// the bar or double-clicking it works as on any window. Where WPF draws no Mica (before
/// Windows 11 22H2, or in a high contrast theme), Windows' own title bar stays, and the row
/// under it holds only the buttons, while unlocked.
public partial class MainWindow
{
    private const double TitleBarHeight = 48;
    private const double PlainTitleRowHeight = 40;

    /// The content runs into the title bar where Windows 11 draws Mica behind it.
    private static bool ContentInTitleBar =>
        OperatingSystem.IsWindowsVersionAtLeast(10, 0, 22621) && !SystemParameters.HighContrast;

    private WindowChrome? chrome;

    private void StartTitleBar()
    {
        SourceInitialized += (_, _) => HwndSource.FromHwnd(new WindowInteropHelper(this).Handle)?.AddHook(NoMenuForAlt);
        TitleText.Text = AppIdentity.Name;
        ApplyTitleBar();
        SystemParameters.StaticPropertyChanged += (_, e) =>
        {
            if (e.PropertyName == nameof(SystemParameters.HighContrast))
            {
                Dispatcher.Invoke(ApplyTitleBar);
            }
        };
        StateChanged += (_, _) => FitFrame();
        DpiChanged += (_, _) => FitFrame();
        Activated += (_, _) => TitleText.SetResourceReference(TextBlock.ForegroundProperty, "TextFillColorPrimaryBrush");
        Deactivated += (_, _) => TitleText.SetResourceReference(TextBlock.ForegroundProperty, "TextFillColorTertiaryBrush");
    }

    /// Alt or F10 on its own opens a window's menu bar, whose next key is a menu's. There's none
    /// here to see it opened: the shortcut after it, as Ctrl+C, would be lost. Alt+Space still
    /// opens the window's own menu.
    private static nint NoMenuForAlt(nint window, int message, nint wParam, nint lParam, ref bool handled)
    {
        const int SystemCommand = 0x0112;
        const int KeyMenu = 0xF100;
        handled |= message == SystemCommand && (wParam & 0xFFF0) == KeyMenu && lParam == 0;
        return 0;
    }

    private void ApplyTitleBar()
    {
        if (ContentInTitleBar)
        {
            chrome ??= new WindowChrome
            {
                GlassFrameThickness = new Thickness(-1),
                ResizeBorderThickness = new Thickness(4),
                UseAeroCaptionButtons = true,
                // Windows keeps the frame's sides and foot, with their shadow, rounded corners
                // and resizing; only the top is the window's own.
                NonClientFrameEdges = NonClientFrameEdges.Left | NonClientFrameEdges.Right | NonClientFrameEdges.Bottom,
            };
            WindowChrome.SetWindowChrome(this, chrome);
        }
        else
        {
            WindowChrome.SetWindowChrome(this, null);
        }
        TitleIdentity.Visibility = ContentInTitleBar ? Visibility.Visible : Visibility.Collapsed;
        // Room for Windows' own minimize, maximize and close, beside the search.
        CaptionColumn.Width = new GridLength(ContentInTitleBar ? 138 : 0);
        FitFrame();
        ShowTitleBar();
    }

    /// The buttons show while unlocked; without Mica, the row only then.
    private void ShowTitleBar()
    {
        var unlocked = model.Phase == Phase.Unlocked;
        TitleNav.Visibility = unlocked ? Visibility.Visible : Visibility.Collapsed;
        TitleBar.Height = ContentInTitleBar ? TitleBarHeight : PlainTitleRowHeight;
        TitleBar.Visibility = ContentInTitleBar || unlocked ? Visibility.Visible : Visibility.Collapsed;
    }

    /// Windows' frame at the sides and foot is thicker than the one WPF leaves there for
    /// the content run into the title bar: the rest of it is the content's margin, so
    /// nothing sits under the frame's invisible edge. Maximized, Windows also puts the
    /// window's top above the screen, by the frame's thickness; the content moves down by
    /// as much, so the title bar stays whole, and the part you can drag still ends where the
    /// bar does.
    private void FitFrame()
    {
        if (!ContentInTitleBar)
        {
            WindowRoot.Margin = default;
            return;
        }
        var frame = Placement.FrameThickness(this);
        var side = Math.Max(0, frame - SystemParameters.WindowResizeBorderThickness.Left);
        var foot = Math.Max(0, frame - SystemParameters.WindowResizeBorderThickness.Bottom);
        var top = WindowState == WindowState.Maximized ? frame : 0;
        WindowRoot.Margin = new Thickness(side, top, side, foot);
        if (chrome is not null)
        {
            chrome.CaptionHeight = top + TitleBarHeight - chrome.ResizeBorderThickness.Top;
        }
    }
}
