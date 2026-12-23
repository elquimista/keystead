using System.IO;
using System.Security;
using System.Security.Principal;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using System.Windows.Shapes;
using Microsoft.Win32;

namespace Keystead;

/// Someone as a circle, as Windows' own person picture shows them: their picture, signed
/// with their keys and checked by the core, or their initials on grey without one.
internal sealed class PersonCircle : Grid
{
    public static readonly DependencyProperty PersonNameProperty = DependencyProperty.Register(
        nameof(PersonName), typeof(string), typeof(PersonCircle), new PropertyMetadata("", (circle, _) => ((PersonCircle)circle).Show()));

    public static readonly DependencyProperty PictureProperty = DependencyProperty.Register(
        nameof(Picture), typeof(ImageSource), typeof(PersonCircle), new PropertyMetadata(null, (circle, _) => ((PersonCircle)circle).Show()));

    private readonly Ellipse fill = new();
    private readonly TextBlock initials = new()
    {
        FontWeight = FontWeights.SemiBold,
        Foreground = Brushes.White,
        HorizontalAlignment = HorizontalAlignment.Center,
        VerticalAlignment = VerticalAlignment.Center,
    };
    private readonly Ellipse picture = new();

    public PersonCircle()
    {
        fill.SetResourceReference(Shape.FillProperty, "ControlStrongFillColorDefaultBrush");
        Children.Add(fill);
        Children.Add(initials);
        Children.Add(picture);
        SizeChanged += (_, _) => initials.FontSize = Math.Max(8, ActualWidth * 0.4);
        Show();
    }

    public string PersonName
    {
        get => (string)GetValue(PersonNameProperty);
        set => SetValue(PersonNameProperty, value);
    }

    public ImageSource? Picture
    {
        get => (ImageSource?)GetValue(PictureProperty);
        set => SetValue(PictureProperty, value);
    }

    private void Show()
    {
        initials.Text = Tiles.Initials(PersonName ?? "");
        if (Picture is { } image)
        {
            var brush = new ImageBrush(image) { Stretch = Stretch.UniformToFill };
            if (image.IsFrozen)
            {
                brush.Freeze();
            }
            picture.Fill = brush;
        }
        else
        {
            picture.Fill = null;
        }
        picture.Visibility = Picture is null ? Visibility.Collapsed : Visibility.Visible;
    }

    /// A picture's PNG as something to draw, or null for none or one that won't decode.
    public static ImageSource? Decode(byte[]? png)
    {
        if (png is not { Length: > 0 })
        {
            return null;
        }
        try
        {
            using var stream = new MemoryStream(png, writable: false);
            var image = new BitmapImage();
            image.BeginInit();
            image.CacheOption = BitmapCacheOption.OnLoad;
            image.StreamSource = stream;
            image.EndInit();
            image.Freeze();
            return image;
        }
        catch (Exception error) when (error is NotSupportedException or IOException or FileFormatException)
        {
            return null;
        }
    }
}

/// The picture Windows shows for you on its sign-in screen, as the Mac app offers its
/// Mac's own: from where Windows keeps it for each account, if Keystead can read it.
internal static class AccountPicture
{
    public static byte[]? Read()
    {
        try
        {
            if (WindowsIdentity.GetCurrent().User?.Value is not { } sid)
            {
                return null;
            }
            using var key = Registry.LocalMachine.OpenSubKey($@"SOFTWARE\Microsoft\Windows\CurrentVersion\AccountPicture\Users\{sid}");
            // The largest kept, as Windows' own lock screen draws it.
            var path = new[] { "Image1080", "Image448", "Image424", "Image240", "Image208", "Image192" }
                .Select(name => key?.GetValue(name) as string)
                .FirstOrDefault(path => path is not null && File.Exists(path));
            return path is null ? null : File.ReadAllBytes(path);
        }
        catch (Exception error) when (error is IOException or UnauthorizedAccessException or SecurityException)
        {
            return null;
        }
    }
}
