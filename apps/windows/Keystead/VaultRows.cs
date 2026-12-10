using System.ComponentModel;
using System.Runtime.CompilerServices;
using System.Windows;
using System.Windows.Media;
using Keystead.Core;

namespace Keystead;

/// What the navigation pane can show.
internal enum NavKind
{
    AllLogins,
    SharedWithMe,
    NoFolder,
    Folder,
    Archive,
    /// "Folders", over the folders: not a place to go.
    Header,
    Account,
}

/// An entry in the navigation pane. Records compare by value, so the same place is found
/// again after a sync rebuilds the list.
internal sealed record NavEntry(NavKind Kind, string Title, string Glyph, string? Folder = null)
{
    public bool IsHeader => Kind == NavKind.Header;
    public Visibility EntryVisibility => IsHeader ? Visibility.Collapsed : Visibility.Visible;
    public Visibility HeaderVisibility => IsHeader ? Visibility.Visible : Visibility.Collapsed;
}

/// A login in the list, with its tile. The website icon loads when the row first asks.
internal sealed class LoginRow : INotifyPropertyChanged
{
    private readonly Func<LoginRow, Task<ImageSource?>> loadImage;
    private bool loading;
    private ImageSource? image;

    public LoginRow(ItemSummary item, Func<LoginRow, Task<ImageSource?>> loadImage)
    {
        Item = item;
        this.loadImage = loadImage;
        TileFill = Tiles.Fill(item);
        (TileText, TileFont) = Tiles.Face(item);
    }

    public event PropertyChangedEventHandler? PropertyChanged;

    public ItemSummary Item { get; }
    public string Id => Item.Id;
    public string Name => Item.Name;

    /// The username, or for a login that signs in another way, how: "Google · sam@…".
    public string Detail => Item.SignIn.Length > 0
        ? string.Join(" · ", new[] { Item.SignInName, Item.Username }.Where(part => part.Length > 0))
        : Item.Username;

    /// Which of its commands apply: a login that signs in another way has no password.
    public Visibility PasswordVisibility => Shown(Item.SignIn.Length == 0);
    public Visibility UsernameVisibility => Shown(Item.Username.Length > 0);
    public Visibility CodeVisibility => Shown(Item.HasOneTimeCode);
    public Visibility WebsiteVisibility => Shown(Item.Url.Length > 0);

    private static Visibility Shown(bool shown) => shown ? Visibility.Visible : Visibility.Collapsed;

    public Visibility DetailVisibility => Shown(Detail.Length > 0);

    public Brush TileFill { get; }
    public string TileText { get; }
    public FontFamily TileFont { get; }

    public ImageSource? Image
    {
        get
        {
            if (image is null && !loading && Item.TileImageId.Length > 0)
            {
                loading = true;
                _ = LoadAsync();
            }
            return image;
        }
    }

    public Visibility ImageVisibility => image is null ? Visibility.Collapsed : Visibility.Visible;

    private async Task LoadAsync()
    {
        image = await loadImage(this);
        PropertyChanged?.Invoke(this, new PropertyChangedEventArgs(nameof(Image)));
        PropertyChanged?.Invoke(this, new PropertyChangedEventArgs(nameof(ImageVisibility)));
    }
}

/// What a row of the login's details is, for its buttons.
internal enum DetailKind
{
    Username,
    Password,
    OneTimeCode,
    Website,
    Field,
    SignIn,
    Description,
    Notes,
    Folder,
    Owner,
    SharedWith,
}

/// One row of the selected login's details. Secret ones show dots until shown, and are
/// decrypted only then.
internal sealed class DetailRow(DetailKind kind, string label, string text, bool secret = false) : INotifyPropertyChanged
{
    public event PropertyChangedEventHandler? PropertyChanged;

    public DetailKind Kind { get; } = kind;
    public string Label { get; } = label;
    public bool IsSecret { get; } = secret;
    /// A custom field's name, for decrypting it.
    public string? FieldName { get; init; }
    public bool ShowsDivider { get; set; } = true;
    public bool CanCopy { get; init; }
    public bool CanOpen { get; init; }
    public bool IsMultiline { get; init; }
    /// For values in a typewriter font, to tell l from 1: passwords and codes.
    public bool IsMono { get; init; }

    private string value = text;
    public string Value
    {
        get => value;
        set => Set(ref this.value, value);
    }

    private bool shown;
    /// A secret row shows its value.
    public bool Shown
    {
        get => shown;
        set
        {
            Set(ref shown, value);
            Notify(nameof(ShownValue));
            Notify(nameof(RevealGlyph));
            Notify(nameof(RevealTip));
        }
    }

    /// What it says beside the value, such as a code's seconds left.
    private string note = "";
    public string Note
    {
        get => note;
        set => Set(ref note, value);
    }

    public string ShownValue => IsSecret && !Shown ? "••••••••••••" : Value;
    public FontFamily ValueFont => IsMono ? MonoFont : SystemFonts.MessageFontFamily;
    public TextWrapping Wrapping => IsMultiline ? TextWrapping.Wrap : TextWrapping.NoWrap;
    public TextTrimming Trimming => IsMultiline ? TextTrimming.None : TextTrimming.CharacterEllipsis;
    public Thickness DividerThickness => ShowsDivider ? new Thickness(0, 1, 0, 0) : new Thickness(0);
    public Visibility RevealVisibility => IsSecret ? Visibility.Visible : Visibility.Collapsed;
    public Visibility CopyVisibility => CanCopy ? Visibility.Visible : Visibility.Collapsed;
    public Visibility OpenVisibility => CanOpen ? Visibility.Visible : Visibility.Collapsed;
    public Visibility NoteVisibility => Note.Length > 0 ? Visibility.Visible : Visibility.Collapsed;
    public string RevealGlyph => Shown ? "\uED1A" : "\uE890";
    public string RevealTip => Shown ? $"Hide {Label.ToLowerInvariant()}" : $"Show {Label.ToLowerInvariant()}";
    public string CopyTip => Kind switch
    {
        DetailKind.Password => "Copy password (Ctrl+C)",
        DetailKind.Username => "Copy username (Ctrl+B)",
        DetailKind.OneTimeCode => "Copy one-time code (Ctrl+T)",
        _ => $"Copy {Label.ToLowerInvariant()}",
    };

    // Consolas: WPF draws Cascadia Mono, a variable font, at the wrong weight.
    private static readonly FontFamily MonoFont = new("Consolas");

    private void Set<T>(ref T field, T newValue, [CallerMemberName] string name = "")
    {
        if (EqualityComparer<T>.Default.Equals(field, newValue))
        {
            return;
        }
        field = newValue;
        Notify(name);
        if (name == nameof(Value))
        {
            Notify(nameof(ShownValue));
        }
        if (name == nameof(Note))
        {
            Notify(nameof(NoteVisibility));
        }
    }

    private void Notify(string name) => PropertyChanged?.Invoke(this, new PropertyChangedEventArgs(name));
}
