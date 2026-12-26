using System.IO;
using System.Runtime.InteropServices;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Media.Imaging;
using Microsoft.Win32;

namespace Keystead;

/// Your picture, from the account page, as the Mac's picture popover sets it: a file, a
/// picture you copied or dropped on it, or the one Windows shows for you; or Remove, for
/// your initials again. The core draws it 128 pixels square from its middle, keeping
/// nothing else of the original, and signs it; everyone in the team sees it.
public partial class MainWindow
{
    /// Whether Windows has a picture for you that Keystead can read, asked once.
    private readonly Lazy<bool> hasWindowsPicture = new(() => AccountPicture.Read() is not null);
    private bool settingPicture;
    private string? pictureProblem;

    private void ShowPictureChoices()
    {
        if (!model.IsAccountPage)
        {
            return;
        }
        var takes = model.ServerTakesAvatars;
        PictureText.Text = takes
            ? "Your team sees your picture beside your name, and on your lock screen."
            : "Pictures need your team's server on Keystead 0.28.0 or later.";
        ChangePictureButton.IsEnabled = takes && !settingPicture;
        PictureProblem.Text = pictureProblem ?? "";
        PictureProblem.Visibility = Visible(pictureProblem is not null);
    }

    private async Task UsePictureAsync(byte[]? image, string? none = null)
    {
        if (settingPicture)
        {
            return;
        }
        if (image is null)
        {
            pictureProblem = none;
            ShowPictureChoices();
            return;
        }
        settingPicture = true;
        pictureProblem = null;
        ShowPictureChoices();
        try
        {
            pictureProblem = await model.SetPictureAsync(image);
        }
        finally
        {
            settingPicture = false;
            ShowPictureChoices();
        }
    }

    /// Change picture: Windows' ways to pick one, as Settings' Your info offers them.
    private void ChangePictureClicked(object sender, RoutedEventArgs e)
    {
        var menu = new ContextMenu { PlacementTarget = ChangePictureButton, Placement = System.Windows.Controls.Primitives.PlacementMode.Bottom };
        void Add(string header, string glyph, RoutedEventHandler click, bool enabled = true)
        {
            var item = new MenuItem { Header = header, Icon = MenuIcons.Of(glyph), IsEnabled = enabled };
            item.Click += click;
            menu.Items.Add(item);
        }
        Add("Browse files…", MenuIcons.Browse, ChoosePictureClicked);
        Add("Paste a picture", MenuIcons.Paste, PastePictureClicked, SecureClipboard.HasPicture || SecureClipboard.HasFiles);
        if (hasWindowsPicture.Value)
        {
            Add("Use your Windows picture", MenuIcons.Username, UseWindowsPictureClicked);
        }
        menu.Items.Add(new Separator());
        Add("Remove picture", MenuIcons.Delete, RemovePictureClicked, model.MyPicture is not null);
        menu.IsOpen = true;
#if DEBUG
        openMenu = menu;
#endif
    }

    private async void ChoosePictureClicked(object sender, RoutedEventArgs e)
    {
        var dialog = new OpenFileDialog
        {
            Title = "Choose a picture",
            Filter = "Pictures|*.png;*.jpg;*.jpeg;*.gif;*.webp;*.bmp;*.ico",
            InitialDirectory = Environment.GetFolderPath(Environment.SpecialFolder.MyPictures),
        };
        if (dialog.ShowDialog(this) == true)
        {
            await UsePictureAsync(ReadPicture(dialog.FileName), "That file couldn't be read.");
        }
    }

    private async void PastePictureClicked(object sender, RoutedEventArgs e)
    {
        byte[]? picture = null;
        var none = "There's no picture on the clipboard: copy one first.";
        try
        {
            picture = PictureFrom(Clipboard.GetDataObject());
        }
        catch (COMException error)
        {
            // Another app keeps the clipboard.
            none = AppModel.Describe(error);
        }
        await UsePictureAsync(picture, none);
    }

    private async void UseWindowsPictureClicked(object sender, RoutedEventArgs e) =>
        await UsePictureAsync(AccountPicture.Read(), "Keystead couldn't read your Windows account picture.");

    private async void RemovePictureClicked(object sender, RoutedEventArgs e)
    {
        if (settingPicture)
        {
            return;
        }
        settingPicture = true;
        pictureProblem = null;
        ShowPictureChoices();
        try
        {
            pictureProblem = await model.RemovePictureAsync();
        }
        finally
        {
            settingPicture = false;
            ShowPictureChoices();
        }
    }

    private void PictureDragOver(object sender, DragEventArgs e)
    {
        e.Effects = model.ServerTakesAvatars && (e.Data.GetDataPresent(DataFormats.FileDrop) || e.Data.GetDataPresent(DataFormats.Bitmap))
            ? DragDropEffects.Copy
            : DragDropEffects.None;
        e.Handled = true;
    }

    private async void PictureDropped(object sender, DragEventArgs e)
    {
        e.Handled = true;
        await UsePictureAsync(PictureFrom(e.Data), "That isn't a picture Keystead can use.");
    }

    /// A picture from what was copied or dropped: an image itself, or the first file.
    private static byte[]? PictureFrom(IDataObject? data)
    {
        if (data is null)
        {
            return null;
        }
        if (data.GetDataPresent(DataFormats.FileDrop) && data.GetData(DataFormats.FileDrop) is string[] { Length: > 0 } files)
        {
            return ReadPicture(files[0]);
        }
        if (data.GetDataPresent(DataFormats.Bitmap) && data.GetData(DataFormats.Bitmap) is BitmapSource image)
        {
            var encoder = new PngBitmapEncoder();
            encoder.Frames.Add(BitmapFrame.Create(image));
            using var stream = new MemoryStream();
            encoder.Save(stream);
            return stream.ToArray();
        }
        return null;
    }

    /// A picture file, if it's not too big to be one: the core reads only what it needs.
    private static byte[]? ReadPicture(string path)
    {
        try
        {
            return new FileInfo(path).Length <= 50 * 1024 * 1024 ? File.ReadAllBytes(path) : null;
        }
        catch (Exception error) when (error is IOException or UnauthorizedAccessException)
        {
            return null;
        }
    }

#if DEBUG
    /// For snapshots: Change picture's menu, open.
    internal void OpenPictureMenu() => ChangePictureClicked(ChangePictureButton, new RoutedEventArgs());

    /// For snapshots: your picture set to a made-up one.
    internal async Task SetDemoPictureAsync() =>
        await UsePictureAsync(DemoLogins.DemoPicture(System.Windows.Media.Color.FromRgb(46, 110, 170)));
#endif
}
