using System.Globalization;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Data;
using System.Windows.Documents;
using System.Windows.Input;
using System.Windows.Media;
using System.Windows.Threading;

namespace Keystead;

/// Grey text in an empty box saying what goes there, as Windows' PlaceholderText does:
/// `local:Hint.Text="Optional"` on a TextBox. It goes inside the box's own template, beside
/// where the text goes, as WinUI's placeholder does, so it moves, fades and is covered with
/// the box; a box whose template has no room for it draws it over itself instead.
internal static class Hint
{
    public static readonly DependencyProperty TextProperty = DependencyProperty.RegisterAttached(
        "Text", typeof(string), typeof(Hint), new PropertyMetadata("", TextChanged));

    /// The hint's own text block, inside the box's template.
    private static readonly DependencyProperty BlockProperty = DependencyProperty.RegisterAttached(
        "Block", typeof(TextBlock), typeof(Hint));

    public static string GetText(DependencyObject box) => (string)box.GetValue(TextProperty);

    public static void SetText(DependencyObject box, string value) => box.SetValue(TextProperty, value);

    private static void TextChanged(DependencyObject target, DependencyPropertyChangedEventArgs e)
    {
        if (target is not TextBox box)
        {
            return;
        }
        box.Loaded -= Attach;
        box.Loaded += Attach;
        box.TextChanged -= BoxTextChanged;
        box.TextChanged += BoxTextChanged;
        if (box.IsLoaded)
        {
            Attach(box, new RoutedEventArgs());
        }
        Show(box);
        HintAdorner.Of(box)?.InvalidateVisual();
    }

    private static void BoxTextChanged(object sender, TextChangedEventArgs e)
    {
        var box = (TextBox)sender;
        Show(box);
        HintAdorner.Of(box)?.InvalidateVisual();
    }

    private static void Attach(object sender, RoutedEventArgs e)
    {
        var box = (TextBox)sender;
        box.ApplyTemplate();
        if (box.Template?.FindName("PART_ContentHost", box) is FrameworkElement host && host.Parent is Panel around)
        {
            if (box.GetValue(BlockProperty) is TextBlock shown && shown.Parent == around)
            {
                Show(box);
                return;
            }
            var block = new TextBlock { IsHitTestVisible = false, TextWrapping = TextWrapping.NoWrap, TextTrimming = TextTrimming.CharacterEllipsis };
            block.SetResourceReference(TextBlock.ForegroundProperty, "TextFillColorTertiaryBrush");
            Grid.SetRow(block, Grid.GetRow(host));
            Grid.SetColumn(block, Grid.GetColumn(host));
            Grid.SetRowSpan(block, Grid.GetRowSpan(host));
            Grid.SetColumnSpan(block, Grid.GetColumnSpan(host));
            around.Children.Insert(around.Children.IndexOf(host), block);
            box.SetValue(BlockProperty, block);
            Show(box);
            return;
        }
        if (HintAdorner.Of(box) is not null || AdornerLayer.GetAdornerLayer(box) is not { } layer)
        {
            return;
        }
        var adorner = new HintAdorner(box);
        layer.Add(adorner);
        box.IsVisibleChanged += (_, _) => adorner.InvalidateVisual();
    }

    /// Shown while the box is empty: in the words' font around the box, also where the box
    /// takes a code in a typewriter font, since the hint is words, not the code; where the
    /// box's own text starts, past its border, padding and the text's margin.
    private static void Show(TextBox box)
    {
        if (box.GetValue(BlockProperty) is not TextBlock block)
        {
            return;
        }
        var text = GetText(box);
        block.Text = text;
        block.Visibility = box.Text.Length == 0 && text.Length > 0 ? Visibility.Visible : Visibility.Collapsed;
        block.FontFamily = VisualTreeHelper.GetParent(box) is { } around
            ? (FontFamily)around.GetValue(TextElement.FontFamilyProperty)
            : box.FontFamily;
        block.FontSize = box.FontSize;
        block.FontStyle = box.FontStyle;
        block.FontStretch = box.FontStretch;
        var lines = box.AcceptsReturn || box.TextWrapping != TextWrapping.NoWrap;
        block.VerticalAlignment = lines ? VerticalAlignment.Top : VerticalAlignment.Center;
        block.HorizontalAlignment = box.TextAlignment == TextAlignment.Right ? HorizontalAlignment.Right : HorizontalAlignment.Stretch;
        block.Margin = new Thickness(box.BorderThickness.Left + box.Padding.Left + 2,
            lines ? box.BorderThickness.Top + box.Padding.Top + 1 : 0, box.Padding.Right + (box.TextAlignment == TextAlignment.Right ? box.BorderThickness.Right + 2 : 4), 0);
    }

    /// Draws the hint over the box while it's empty, where its template has no room for it.
    private sealed class HintAdorner(TextBox box) : Adorner(box)
    {
        public static HintAdorner? Of(TextBox box) =>
            AdornerLayer.GetAdornerLayer(box)?.GetAdorners(box)?.OfType<HintAdorner>().FirstOrDefault();

        protected override void OnRender(DrawingContext drawing)
        {
            var text = GetText(box);
            if (box.Text.Length > 0 || text.Length == 0 || !box.IsVisible)
            {
                return;
            }
            var brush = box.TryFindResource("TextFillColorTertiaryBrush") as Brush ?? Brushes.Gray;
            var font = VisualTreeHelper.GetParent(box) is { } around
                ? (FontFamily)around.GetValue(TextElement.FontFamilyProperty)
                : box.FontFamily;
            var formatted = new FormattedText(
                text, CultureInfo.CurrentCulture, box.FlowDirection,
                new Typeface(font, box.FontStyle, FontWeights.Normal, box.FontStretch),
                box.FontSize, brush, VisualTreeHelper.GetDpi(box).PixelsPerDip)
            {
                MaxTextWidth = Math.Max(1, box.ActualWidth - box.Padding.Left - box.Padding.Right - 8),
                MaxLineCount = 1,
                Trimming = TextTrimming.CharacterEllipsis,
            };
            var left = box.BorderThickness.Left + box.Padding.Left + 2;
            var top = box.AcceptsReturn || box.TextWrapping != TextWrapping.NoWrap
                ? box.BorderThickness.Top + box.Padding.Top + 1
                : (box.ActualHeight - formatted.Height) / 2;
            drawing.DrawText(formatted, new Point(left, top));
        }
    }
}

/// A search box's magnifier at its right, as Windows 11's own search boxes have it:
/// `local:SearchGlyph.Shown="True"` on a TextBox. It goes in a column of the box's own template
/// after the one the box's clear button shows in once something is typed, so the ✕ sits just
/// left of the magnifier rather than on it, and the text stops short of both.
internal static class SearchGlyph
{
    public static readonly DependencyProperty ShownProperty = DependencyProperty.RegisterAttached(
        "Shown", typeof(bool), typeof(SearchGlyph), new PropertyMetadata(false, ShownChanged));

    /// The magnifier, once it's in the box's template.
    private static readonly DependencyProperty GlyphProperty = DependencyProperty.RegisterAttached(
        "Glyph", typeof(TextBlock), typeof(SearchGlyph));

    public static bool GetShown(DependencyObject box) => (bool)box.GetValue(ShownProperty);

    public static void SetShown(DependencyObject box, bool value) => box.SetValue(ShownProperty, value);

    private static void ShownChanged(DependencyObject target, DependencyPropertyChangedEventArgs e)
    {
        if (target is not TextBox box || e.NewValue is not true)
        {
            return;
        }
        box.Loaded -= Attach;
        box.Loaded += Attach;
        if (box.IsLoaded)
        {
            Attach(box, new RoutedEventArgs());
        }
    }

    private static void Attach(object sender, RoutedEventArgs e)
    {
        var box = (TextBox)sender;
        box.ApplyTemplate();
        if (box.Template?.FindName("PART_ContentHost", box) is not FrameworkElement host
            || host.Parent is not Grid around
            || box.GetValue(GlyphProperty) is TextBlock shown && shown.Parent == around)
        {
            return;
        }
        // The template's columns: the text, then the clear button. The magnifier gets a third,
        // and the box's border and fill reach under it.
        around.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        var columns = around.ColumnDefinitions.Count;
        foreach (UIElement child in around.Children)
        {
            if (Grid.GetColumn(child) == 0 && Grid.GetColumnSpan(child) == columns - 1)
            {
                Grid.SetColumnSpan(child, columns);
            }
        }
        var glyph = new TextBlock
        {
            Text = "\uE721",
            FontFamily = new FontFamily("Segoe Fluent Icons, Segoe MDL2 Assets"),
            FontSize = 14,
            IsHitTestVisible = false,
            VerticalAlignment = VerticalAlignment.Center,
            Margin = new Thickness(4, 0, 10, 0),
        };
        glyph.SetResourceReference(TextBlock.ForegroundProperty, "TextFillColorSecondaryBrush");
        Grid.SetColumn(glyph, columns - 1);
        Grid.SetRowSpan(glyph, Math.Max(1, around.RowDefinitions.Count));
        around.Children.Add(glyph);
        box.SetValue(GlyphProperty, glyph);
    }
}

/// A secret's box, hidden as dots until its eye shows it, then in a typewriter font to tell
/// l from 1, as the login's page shows secrets: the password, a one-time code's secret, a
/// custom field's value. Several lines, shown, are edited on their lines; hidden, they're
/// twelve dots that can't be typed into, as on the Mac.
internal sealed class SecretBox : DockPanel
{
    public static readonly DependencyProperty ValueProperty = DependencyProperty.Register(
        nameof(Value), typeof(string), typeof(SecretBox),
        new FrameworkPropertyMetadata("", FrameworkPropertyMetadataOptions.BindsTwoWayByDefault, ValueChanged));

    public static readonly DependencyProperty ShownProperty = DependencyProperty.Register(
        nameof(Shown), typeof(bool), typeof(SecretBox), new PropertyMetadata(false, ShownChanged));

    public static readonly DependencyProperty PlaceholderProperty = DependencyProperty.Register(
        nameof(Placeholder), typeof(string), typeof(SecretBox), new PropertyMetadata("", PlaceholderChanged));

    /// What it is, for the eye's tooltip: "password" gives "Show password".
    public static readonly DependencyProperty WhatProperty = DependencyProperty.Register(
        nameof(What), typeof(string), typeof(SecretBox), new PropertyMetadata("value", ShownChanged));

    private static readonly FontFamily Mono = new("Consolas");
    private readonly PasswordBox hidden = new() { VerticalAlignment = VerticalAlignment.Center };
    private readonly TextBox shown = new()
    {
        VerticalAlignment = VerticalAlignment.Center,
        FontFamily = Mono,
        TextWrapping = TextWrapping.Wrap,
    };
    private readonly Button eye;
    private readonly Grid boxes = new();
    private bool eyeInside;
    private readonly TextBlock hint = new()
    {
        IsHitTestVisible = false,
        Margin = new Thickness(12, 0, 0, 0),
        VerticalAlignment = VerticalAlignment.Center,
        TextTrimming = TextTrimming.CharacterEllipsis,
    };
    private bool syncing;

    public SecretBox()
    {
        LastChildFill = true;
        eye = new Button
        {
            Width = 32,
            Height = 32,
            MinWidth = 0,
            MinHeight = 0,
            Padding = new Thickness(0),
            Margin = new Thickness(4, 0, 0, 0),
            Background = Brushes.Transparent,
            BorderBrush = Brushes.Transparent,
            FontFamily = Tiles.IconFont,
            FontSize = 14,
            VerticalAlignment = VerticalAlignment.Center,
            Focusable = true,
        };
        eye.Click += (_, _) => Reveal();
        PreviewKeyDown += (_, e) =>
        {
            // Windows' key for showing a password, as at its own sign-in.
            if (eyeInside && e.SystemKey == Key.F8 && Keyboard.Modifiers == ModifierKeys.Alt)
            {
                Reveal();
                e.Handled = true;
            }
        };
        SetDock(eye, Dock.Right);
        // The eye comes first here, to be laid out beside the box, but Tab goes to the box first,
        // as it's read: a value typed after Tab would press the eye with its first space.
        KeyboardNavigation.SetTabNavigation(this, KeyboardNavigationMode.Local);
        hidden.TabIndex = shown.TabIndex = 0;
        eye.TabIndex = 1;
        Children.Add(eye);
        boxes.Children.Add(hidden);
        boxes.Children.Add(shown);
        boxes.Children.Add(hint);
        Children.Add(boxes);
        hint.SetResourceReference(TextBlock.ForegroundProperty, "TextFillColorTertiaryBrush");
        hidden.PasswordChanged += (_, _) =>
        {
            if (!syncing && !LinesHidden)
            {
                syncing = true;
                Value = hidden.Password;
                syncing = false;
            }
        };
        shown.SetBinding(TextBox.TextProperty, new Binding(nameof(Value))
        {
            Source = this,
            Mode = BindingMode.TwoWay,
            UpdateSourceTrigger = UpdateSourceTrigger.PropertyChanged,
        });
        // A box's own Enter, in a single line, is the editor's Save; in several, a new line.
        shown.AcceptsReturn = false;
        KeepCopiesSecret();
        Show();
    }

    private void Reveal()
    {
        Shown = !Shown;
        // Inside the box, typing goes on where it was, as Windows' own reveal button keeps it.
        if (eyeInside)
        {
            Dispatcher.BeginInvoke(DispatcherPriority.Input, () =>
            {
                Box.Focus();
                if (Box is TextBox typed)
                {
                    typed.CaretIndex = typed.Text.Length;
                }
            });
        }
    }

    public string Value
    {
        get => (string)GetValue(ValueProperty);
        set => SetValue(ValueProperty, value);
    }

    public bool Shown
    {
        get => (bool)GetValue(ShownProperty);
        set => SetValue(ShownProperty, value);
    }

    public string Placeholder
    {
        get => (string)GetValue(PlaceholderProperty);
        set => SetValue(PlaceholderProperty, value);
    }

    public string What
    {
        get => (string)GetValue(WhatProperty);
        set => SetValue(WhatProperty, value);
    }

    /// The eye inside the box, at its right edge, as Windows 11's own password boxes show
    /// theirs: for a password typed to get in or to protect a file, where the box stands
    /// alone and lines up with the button under it. Off, the eye is beside the box, among a
    /// login's other buttons, as on the Mac. Inside, Tab passes it by, as in Windows' own, so
    /// it goes from a password to its repeat; Alt+F8 shows it from the keyboard.
    public bool EyeInside
    {
        get => eyeInside;
        set
        {
            if (eyeInside == value)
            {
                return;
            }
            eyeInside = value;
            eye.IsTabStop = !value;
            Children.Remove(eye);
            boxes.Children.Remove(eye);
            if (value)
            {
                eye.Width = 28;
                eye.Height = 24;
                eye.FontSize = 12;
                eye.Margin = new Thickness(0, 0, 4, 0);
                eye.HorizontalAlignment = HorizontalAlignment.Right;
                boxes.Children.Add(eye);
            }
            else
            {
                eye.Width = 32;
                eye.Height = 32;
                eye.FontSize = 14;
                eye.Margin = new Thickness(4, 0, 0, 0);
                eye.HorizontalAlignment = HorizontalAlignment.Stretch;
                Children.Insert(0, eye);
            }
            hint.Margin = new Thickness(12, 0, value ? 34 : 0, 0);
            // The text stops short of the eye: the theme's padding, wider at the right.
            var padding = value ? new Thickness(10, 5, 34, 6) : (Thickness?)null;
            foreach (var box in new Control[] { hidden, shown })
            {
                if (padding is { } inside)
                {
                    box.Padding = inside;
                }
                else
                {
                    box.ClearValue(Control.PaddingProperty);
                }
            }
        }
    }

    /// What's typed is at the right, as a login's values are, rather than the left.
    public bool FromRight
    {
        get => shown.TextAlignment == TextAlignment.Right;
        set
        {
            shown.TextAlignment = value ? TextAlignment.Right : TextAlignment.Left;
            // A PasswordBox has no TextAlignment of its own, but takes this one.
            hidden.HorizontalContentAlignment = value ? HorizontalAlignment.Right : HorizontalAlignment.Left;
            hint.HorizontalAlignment = value ? HorizontalAlignment.Right : HorizontalAlignment.Stretch;
            hint.Margin = value ? new Thickness(12, 0, 12, 0) : new Thickness(12, 0, eyeInside ? 34 : 0, 0);
        }
    }

    /// The box that takes typing now, to focus it.
    public Control Box => Shown ? shown : hidden;

    /// Hidden with several lines: dots stand in, and it's changed once shown.
    private bool LinesHidden => !Shown && (Value.Contains('\n') || Value.Contains('\r'));

    public new bool Focus() => Box.Focus();

    private static void ValueChanged(DependencyObject target, DependencyPropertyChangedEventArgs e) =>
        ((SecretBox)target).Show();

    private static void ShownChanged(DependencyObject target, DependencyPropertyChangedEventArgs e) =>
        ((SecretBox)target).Show();

    private static void PlaceholderChanged(DependencyObject target, DependencyPropertyChangedEventArgs e) =>
        ((SecretBox)target).Show();

    private void Show()
    {
        var multiline = Value.Contains('\n') || Value.Contains('\r');
        if (!syncing)
        {
            syncing = true;
            var dots = LinesHidden ? new string('x', 12) : Value;
            if (hidden.Password != dots)
            {
                hidden.Password = dots;
            }
            syncing = false;
        }
        hidden.Visibility = Shown ? Visibility.Collapsed : Visibility.Visible;
        hidden.IsEnabled = !LinesHidden;
        hidden.ToolTip = LinesHidden ? "It has several lines: show it to change it" : null;
        shown.Visibility = Shown ? Visibility.Visible : Visibility.Collapsed;
        shown.AcceptsReturn = multiline;
        // One line runs on past the box, as a password does; several wrap.
        shown.TextWrapping = multiline ? TextWrapping.Wrap : TextWrapping.NoWrap;
        hint.Text = Placeholder;
        hint.Visibility = Value.Length == 0 ? Visibility.Visible : Visibility.Collapsed;
        eye.Content = Shown ? "\uED1A" : "\uE890";
        var tip = Shown ? $"Hide {What}" : $"Show {What}";
        eye.ToolTip = eyeInside ? $"{tip} (Alt+F8)" : tip;
        AutomationPropertiesName(eye, tip);
    }

    /// Its `AutomationProperties.Name` is the boxes' own, which are what screen readers read;
    /// without one, its placeholder says what goes there, as in WinUI's boxes.
    protected override void OnPropertyChanged(DependencyPropertyChangedEventArgs e)
    {
        base.OnPropertyChanged(e);
        if (e.Property == System.Windows.Automation.AutomationProperties.NameProperty || e.Property == PlaceholderProperty)
        {
            var given = System.Windows.Automation.AutomationProperties.GetName(this);
            var name = string.IsNullOrEmpty(given) ? Placeholder : given;
            AutomationPropertiesName(hidden, name);
            AutomationPropertiesName(shown, name);
        }
    }

    private static void AutomationPropertiesName(DependencyObject target, string name) =>
        System.Windows.Automation.AutomationProperties.SetName(target, name);

    /// Copies a secret as the login's page does, kept out of Windows' clipboard history and
    /// cleared after 30 seconds; set by the window. False if it couldn't be.
    public static Func<string, Task<bool>>? CopySecret { get; set; }

    /// Copying or cutting from a shown secret goes the same way: a hidden box doesn't copy
    /// at all, as PasswordBox never does.
    private void KeepCopiesSecret() => KeepSecret(shown);

    /// Makes a box holding a secret, such as the notes, copy and cut that way.
    public static void KeepSecret(TextBox box)
    {
        box.CommandBindings.Add(new CommandBinding(ApplicationCommands.Copy, (_, e) =>
        {
            if (box.SelectionLength > 0)
            {
                CopySecret?.Invoke(box.SelectedText);
            }
            e.Handled = true;
        }));
        box.CommandBindings.Add(new CommandBinding(ApplicationCommands.Cut, async (_, e) =>
        {
            e.Handled = true;
            var (all, start, length) = (box.Text, box.SelectionStart, box.SelectionLength);
            // Only once it's on the clipboard, and if nothing was typed while it waited for it.
            if (length > 0 && CopySecret is { } copy && await copy(box.SelectedText) && box.Text == all)
            {
                box.Select(start, length);
                box.SelectedText = "";
            }
        }));
    }
}
