using System.Globalization;
using System.Text.RegularExpressions;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;
using System.Windows.Media.Imaging;

namespace Keystead;

/// Prints the Recovery Kit: one page, black on white, drawn in memory and handed to Windows'
/// print dialog, where "Microsoft Print to PDF" saves it as a PDF. Nothing is written to
/// disk unless the person chooses to.
///
/// It's the page the Mac app prints, at the same sizes on paper: a kit is a kit, whichever
/// computer printed it.
internal static class RecoveryKitPrinter
{
    /// One point (1/72 inch, as the Mac page's sizes are) in WPF's units (1/96 inch).
    private const double Pt = 96.0 / 72.0;

    private static readonly Brush Ink = Brushes.Black;
    /// The Mac's secondary text on white.
    private static readonly Brush Secondary = Frozen(Color.FromRgb(0x80, 0x80, 0x80));
    /// The Mac's divider and the edge of the words' box, on white.
    private static readonly Brush Separator = Frozen(Color.FromRgb(0xE3, 0xE3, 0xE3));
    private static readonly Brush BoxFill = Frozen(Color.FromRgb(0xF5, 0xF5, 0xF5));
    private static readonly FontFamily Sans = new("Segoe UI");
    private static readonly FontFamily Mono = new("Consolas");

    public static void Print(RecoveryKit kit, Window owner)
    {
        var dialog = new PrintDialog();
        if (dialog.ShowDialog() != true)
        {
            return;
        }
        var size = new Size(dialog.PrintableAreaWidth, dialog.PrintableAreaHeight);
        var page = Page(kit, DateTime.Now);
        page.Width = size.Width;
        page.Height = size.Height;
        page.Measure(size);
        page.Arrange(new Rect(size));
        page.UpdateLayout();
        dialog.PrintVisual(page, "Keystead Recovery Kit");
    }

    /// The printed page, at the size it's given.
    public static FrameworkElement Page(RecoveryKit kit, DateTime printed)
    {
        var page = new StackPanel();
        // The Mac page's 18 points between its parts.
        void Add(FrameworkElement part)
        {
            if (page.Children.Count > 0)
            {
                part.Margin = new Thickness(0, Pt * 18, 0, 0);
            }
            page.Children.Add(part);
        }

        // Keystead's icon, the title, and whose kit it is.
        var header = new DockPanel();
        var icon = new Image
        {
            Source = new BitmapImage(new Uri("pack://application:,,,/Assets/AppIcon.png")),
            Width = Pt * 52,
            Height = Pt * 52,
            Margin = new Thickness(0, 0, Pt * 12, 0),
        };
        RenderOptions.SetBitmapScalingMode(icon, BitmapScalingMode.HighQuality);
        DockPanel.SetDock(icon, Dock.Left);
        header.Children.Add(icon);
        var title = new StackPanel { VerticalAlignment = VerticalAlignment.Center };
        title.Children.Add(Line("Keystead Recovery Kit", 24, FontWeights.Bold));
        var whose = Line($"For {kit.Name} on {kit.Server}, printed {LongDate(printed)}", 11);
        whose.Margin = new Thickness(0, Pt * 3, 0, 0);
        title.Children.Add(whose);
        header.Children.Add(title);
        Add(header);
        Add(new Border { BorderBrush = Separator, BorderThickness = new Thickness(0, 1, 0, 0) });

        Add(Line("Your 24 words", 13, FontWeights.SemiBold));
        Add(Words(kit.Words));

        // The server and the fingerprints, labels beside values.
        var details = new Grid();
        details.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        details.ColumnDefinitions.Add(new ColumnDefinition());
        (string Label, string Value)[] rows =
        [
            ("Server address", kit.Server),
            ("Owner's fingerprint", kit.OwnerFingerprint),
            ("Your fingerprint", kit.Fingerprint),
        ];
        foreach (var (label, value) in rows)
        {
            var row = details.RowDefinitions.Count;
            details.RowDefinitions.Add(new RowDefinition());
            var spacing = row == 0 ? 0 : Pt * 6;
            var name = Line(label, 11, FontWeights.SemiBold);
            name.Margin = new Thickness(0, spacing, Pt * 14, 0);
            name.VerticalAlignment = VerticalAlignment.Center;
            Grid.SetRow(name, row);
            var shown = Line(value, 12, family: Mono);
            shown.Margin = new Thickness(0, spacing, 0, 0);
            shown.VerticalAlignment = VerticalAlignment.Center;
            Grid.SetRow(shown, row);
            Grid.SetColumn(shown, 1);
            details.Children.Add(name);
            details.Children.Add(shown);
        }
        Add(details);

        Add(Section("To recover on a new PC",
            "Open Keystead, choose Recover your account, and enter the server address, the owner's "
                + "fingerprint and these 24 words. Then remove your old PC under Devices, on your "
                + "account's page, so it can't sign in any more."));
        Add(Section("Keep this page safe",
            "Anyone with these words can be you on this server and read everything you can. Keep the "
                + "page somewhere safe and offline, like a safe or a sealed envelope with someone you "
                + "trust. Don't photograph it or store it on a computer or online."));

        return new Border
        {
            Background = Brushes.White,
            Padding = new Thickness(Pt * 48),
            Child = page,
        };
    }

    /// The 24 words in six rows of four, numbered across the rows so they read in order like
    /// text, in a light box.
    private static Border Words(string[] words)
    {
        var grid = new Grid { HorizontalAlignment = HorizontalAlignment.Center };
        for (var column = 0; column < 4; column++)
        {
            grid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        }
        for (var row = 0; row < 6; row++)
        {
            grid.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
        }
        for (var index = 0; index < words.Length && index < 24; index++)
        {
            var (row, column) = (index / 4, index % 4);
            var cell = new StackPanel
            {
                Orientation = Orientation.Horizontal,
                Margin = new Thickness(column == 0 ? 0 : Pt * 20, row == 0 ? 0 : Pt * 8, 0, 0),
            };
            var number = Line($"{index + 1}", 13, brush: Secondary);
            number.Width = Pt * 20;
            number.TextAlignment = TextAlignment.Right;
            number.Margin = new Thickness(0, 0, Pt * 6, 0);
            number.VerticalAlignment = VerticalAlignment.Center;
            cell.Children.Add(number);
            var word = Line(words[index], 15, family: Mono);
            word.VerticalAlignment = VerticalAlignment.Center;
            cell.Children.Add(word);
            Grid.SetRow(cell, row);
            Grid.SetColumn(cell, column);
            grid.Children.Add(cell);
        }
        return new Border
        {
            Background = BoxFill,
            BorderBrush = Separator,
            BorderThickness = new Thickness(Pt * 0.5),
            CornerRadius = new CornerRadius(Pt * 10),
            Padding = new Thickness(Pt * 16),
            Child = grid,
        };
    }

    private static StackPanel Section(string heading, string text)
    {
        var section = new StackPanel();
        section.Children.Add(Line(heading, 13, FontWeights.SemiBold));
        var body = Line(text, 11);
        body.Margin = new Thickness(0, Pt * 6, 0, 0);
        section.Children.Add(body);
        return section;
    }

    /// The date as the Mac prints it: long, without the weekday Windows' long date starts with.
    private static string LongDate(DateTime date)
    {
        var format = CultureInfo.CurrentCulture.DateTimeFormat;
        var pattern = Regex.Replace(format.LongDatePattern, @"dddd,?\s*", "").Trim(' ', ',');
        return date.ToString(pattern.Length > 0 ? pattern : "D", format);
    }

    /// Text at a size in points.
    private static TextBlock Line(
        string text, double points, FontWeight? weight = null, FontFamily? family = null, Brush? brush = null) => new()
    {
        Text = text,
        FontSize = Pt * points,
        FontWeight = weight ?? FontWeights.Normal,
        FontFamily = family ?? Sans,
        Foreground = brush ?? Ink,
        TextWrapping = TextWrapping.Wrap,
    };

    private static SolidColorBrush Frozen(Color color)
    {
        var brush = new SolidColorBrush(color);
        brush.Freeze();
        return brush;
    }
}
