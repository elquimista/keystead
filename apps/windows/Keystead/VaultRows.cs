using System.ComponentModel;
using System.Runtime.CompilerServices;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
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
    /// Logins whose passwords someone who lost access may still know.
    ToChange,
    /// Logins you can change whose password is weak, reused or over a year old.
    Health,
    Archive,
    /// Logins deleted in the last 30 days, a list of its own.
    RecentlyDeleted,
    /// "Folders", over the folders: not a place to go.
    Header,
    /// "New folder", under them: makes one rather than going anywhere.
    NewFolder,
    /// The team, and its invites.
    People,
    /// The team's groups.
    Groups,
    Account,
}

/// An entry in the navigation pane. Records compare by value, so the same place is found
/// again after a sync rebuilds the list; its count is the same object each time, so it
/// changes without making the entry another, and so is a folder's fold. A folder inside
/// another is titled by the last part of its name and steps in by its depth; a level is
/// one that's no folder of its own, as older imports left above the folders they made.
/// What a screen reader says for a row of a list: its words, joined as a sentence would
/// list them, commas for the dots between them on screen, which would be read out. A row
/// with no name of its own is read out by its type's, "Keystead.LoginRow", so every row a
/// list shows has one. Never a secret's value: a password is "Password".
internal static class Spoken
{
    public static string Join(params string?[] parts) =>
        string.Join(", ", parts.Where(part => !string.IsNullOrWhiteSpace(part)).Select(part => part!.Replace(" · ", ", ")));
}

internal sealed record NavEntry(NavKind Kind, string Title, string Glyph, string? Folder = null, NavCount? Count = null,
    int Depth = 0, NavFold? Fold = null, bool IsLevel = false, bool Archived = false, NavMoving? Moving = null)
{
    public bool IsHeader => Kind == NavKind.Header;
    /// The Folders heading, with New folder's + beside it.
    public bool HasAdd => Kind == NavKind.Header && Title == "Folders";
    /// A heading with nothing to press on it.
    public bool IsInert => IsHeader && !HasAdd;
    public Visibility AddVisibility => HasAdd ? Visibility.Visible : Visibility.Collapsed;
    public Visibility EntryVisibility => IsHeader ? Visibility.Collapsed : Visibility.Visible;
    public Visibility HeaderVisibility => IsHeader ? Visibility.Visible : Visibility.Collapsed;
    /// Folders inside folders step in, as in File Explorer's navigation pane.
    public double IndentWidth => Depth * 16;
    public Visibility FoldVisibility => Fold is null ? Visibility.Collapsed : Visibility.Visible;
    /// A folder's whole name, "Production / Staging", in its tooltip; a page's, with its keys.
    public string Tip => PageKeys.Of(Kind) is { } keys ? $"{Title} ({keys})" : Folder ?? Title;

    public override string ToString() => Spoken.Join(Folder ?? Title, Count is { Visibility: Visibility.Visible } count ? count.Text : null,
        Archived ? "archived" : null, Moving is { Shows: true } ? "moving" : null);
}

/// The keys that go to the pane's pages, numbered in its order as the Mac's ⌘1 to ⌘8 are:
/// Ctrl+1 for All logins to Ctrl+8 for Groups. Folders, which come and go, have none.
internal static class PageKeys
{
    private static readonly NavKind[] pages =
    [
        NavKind.AllLogins, NavKind.SharedWithMe, NavKind.ToChange, NavKind.RecentlyDeleted,
        NavKind.Archive, NavKind.Health, NavKind.People, NavKind.Groups,
    ];

    /// The page a key goes to, on the number row or the number pad.
    public static NavKind? Asked(Key key, ModifierKeys modifiers)
    {
        var index = key is >= Key.D1 and <= Key.D8 ? key - Key.D1
            : key is >= Key.NumPad1 and <= Key.NumPad8 ? key - Key.NumPad1
            : -1;
        return modifiers == ModifierKeys.Control && index >= 0 ? pages[index] : null;
    }

    /// "Ctrl+1", or null for a place without.
    public static string? Of(NavKind page) => Array.IndexOf(pages, page) is >= 0 and var index ? $"Ctrl+{index + 1}" : null;
}

/// Whether a folder's row shows a ring: it was moved there, and the server doesn't have it
/// there yet. Changes in place, so its row stays the same one.
internal sealed class NavMoving : Observable
{
    private bool shows;

    public bool Shows
    {
        get => shows;
        set
        {
            if (Set(ref shows, value))
            {
                Notify(nameof(Visibility));
            }
        }
    }

    public Visibility Visibility => shows ? Visibility.Visible : Visibility.Collapsed;
}

/// Whether a folder with folders inside it shows them, as Windows 11's navigation view
/// opens an item with others under it: its chevron, down to open, up to close.
internal sealed class NavFold : Observable
{
    private bool expanded;

    public bool Expanded
    {
        get => expanded;
        set
        {
            if (Set(ref expanded, value))
            {
                Notify(nameof(Glyph));
                Notify(nameof(Name));
            }
        }
    }

    public string Glyph => expanded ? "\uE70E" : "\uE70D";
    public string Name => expanded ? "Close folder" : "Open folder";
}

/// How many logins a navigation entry has that need something done, beside its name, as
/// Mail counts unread messages: To change's and Password health's. None shows nothing.
internal sealed class NavCount : Observable
{
    private int value;
    public int Value
    {
        get => value;
        set
        {
            if (Set(ref this.value, value))
            {
                Notify(nameof(Text));
                Notify(nameof(Visibility));
            }
        }
    }

    public string Text => value.ToString("N0", System.Globalization.CultureInfo.CurrentCulture);
    public Visibility Visibility => value > 0 ? Visibility.Visible : Visibility.Collapsed;
}

/// What the window's notice says: something done, as copying; that it's still being done; or
/// why nothing was.
internal enum NoticeKind
{
    Done,
    Busy,
    Refusal,
}

/// Password health's Ignored heading: a row of the list, before the logins whose every
/// problem you ignore, that folds them away.
internal sealed class IgnoredFold(int count)
{
    public int Count { get; } = count;
    public string Text => $"Ignored ({Count:N0})";

    public override string ToString() => Spoken.Join("Ignored", Count.ToString("N0"));
}

/// The list's rows: a login's style, the Ignored heading's, or those of a search's results: a
/// heading, and a person or group found.
internal sealed class ListRowStyles : StyleSelector
{
    public Style? Login { get; set; }
    public Style? Fold { get; set; }
    public Style? Heading { get; set; }
    public Style? Found { get; set; }

    public override Style? SelectStyle(object item, DependencyObject container) => item switch
    {
        IgnoredFold => Fold,
        FoundHeading => Heading,
        FoundRow => Found,
        _ => Login,
    };
}

/// What those rows show; the headings draw their own.
internal sealed class ListRowTemplates : DataTemplateSelector
{
    public DataTemplate? Login { get; set; }
    public DataTemplate? Person { get; set; }
    public DataTemplate? Group { get; set; }

    public override DataTemplate? SelectTemplate(object item, DependencyObject container) => item switch
    {
        LoginRow => Login,
        FoundRow { Person: not null } => Person,
        FoundRow => Group,
        _ => null,
    };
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

    private string? shownName;
    public string Name => shownName ?? Item.Name;

    /// A new login's row, before it's saved, follows its name and tile as they're typed.
    public void ShowAs(string name, Brush fill, string text, FontFamily font)
    {
        shownName = name;
        TileFill = fill;
        TileText = text;
        TileFont = font;
        foreach (var property in new[] { nameof(Name), nameof(TileFill), nameof(TileText), nameof(TileFont) })
        {
            PropertyChanged?.Invoke(this, new PropertyChangedEventArgs(property));
        }
    }

    /// The username, or for a login that signs in another way, how: "Google · sam@…". On
    /// To change, who lost access instead.
    public string Detail => shownDetail ?? (Item.SignIn.Length > 0
        ? string.Join(" · ", new[] { Item.SignInName, Item.Username }.Where(part => part.Length > 0))
        : Item.Username);

    private string? shownDetail;
    /// On Password health, what's wrong with its password, beside its name: "Weak, reused".
    public string Note { get; private set; } = "";
    /// The note in a sentence or two, for its tooltip.
    public string? NoteTip { get; private set; }
    /// Under Ignored on Password health: greyed, with what you ignore.
    public bool IsIgnored { get; private set; }
    public Visibility NoteVisibility => Shown(Note.Length > 0);
    public double RowOpacity => IsIgnored ? 0.6 : 1;

    public override string ToString() => Spoken.Join(Name, Detail, Note, IsIgnored ? "ignored" : null);

    /// What its row says in the list shown: on To change, who lost access in place of the
    /// username; on Password health, what's wrong; elsewhere, nothing more.
    public void ShowFor(string? detail, string note, string? noteTip, bool ignored)
    {
        if (shownDetail == detail && Note == note && NoteTip == noteTip && IsIgnored == ignored)
        {
            return;
        }
        shownDetail = detail;
        Note = note;
        NoteTip = noteTip;
        IsIgnored = ignored;
        foreach (var property in new[]
        {
            nameof(Detail), nameof(DetailVisibility), nameof(Note), nameof(NoteTip), nameof(NoteVisibility),
            nameof(IsIgnored), nameof(RowOpacity),
        })
        {
            PropertyChanged?.Invoke(this, new PropertyChangedEventArgs(property));
        }
    }

    /// Which of its commands apply: a login that signs in another way has no password.
    public Visibility PasswordVisibility => Shown(Item.SignIn.Length == 0);
    public Visibility UsernameVisibility => Shown(Item.Username.Length > 0);
    public Visibility CodeVisibility => Shown(Item.HasOneTimeCode);
    public Visibility WebsiteVisibility => Shown(Item.Url.Length > 0);

    /// Which of its menu's changes apply: none for one you can only view.
    public Visibility ChangeVisibility => Shown(AppModel.CanChange(Item));
    /// Any login but the new one, before it's saved.
    public Visibility DuplicateVisibility => Shown(Item.Id != LoginEditor.NewLoginId);
    public Visibility MoveVisibility => Shown(AppModel.CanMove(Item));
    public Visibility ArchiveVisibility => Shown(AppModel.CanChange(Item) && Item.ArchivedAt is null);
    public Visibility UnarchiveVisibility => Shown(AppModel.CanChange(Item) && Item.ArchivedAt is not null);
    /// Share… for its managers; Access… for everyone else, to see who has it.
    public string ShareHeader => AppModel.Manages(Item) ? "Share…" : "Access…";
    public string ShareGlyph => AppModel.Manages(Item) ? MenuIcons.Share : MenuIcons.Access;

    private static Visibility Shown(bool shown) => shown ? Visibility.Visible : Visibility.Collapsed;

    public Visibility DetailVisibility => Shown(Detail.Length > 0);

    public Brush TileFill { get; private set; }
    public string TileText { get; private set; }
    public FontFamily TileFont { get; private set; }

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
    /// The login holding the mailbox or account it signs in with.
    Linked,
}

/// One row of the selected login's details. Secret ones show dots until shown, and are
/// decrypted only then.
internal sealed class DetailRow(DetailKind kind, string label, string text, bool secret = false) : INotifyPropertyChanged
{
    public event PropertyChangedEventHandler? PropertyChanged;

    public DetailKind Kind { get; } = kind;
    public string Label { get; } = label;
    /// A symbol before the value, such as a folder's.
    public string ValueGlyph { get; init; } = "";
    public bool IsSecret { get; } = secret;
    /// A custom field's name, for decrypting it.
    public string? FieldName { get; init; }

    /// A custom field's name, whole, for its label's tooltip: a long one ends in … on its line.
    public string? LabelTip => FieldName;
    public bool ShowsDivider { get; set; } = true;
    public bool CanCopy { get; init; }
    public bool CanOpen { get; init; }
    public bool IsMultiline { get; init; }
    /// The login a row links to, which its button shows.
    public string? LinkedLogin { get; init; }
    /// It's the folder the login is in, which a click goes to.
    public bool GoesToFolder { get; init; }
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

    public override string ToString() => IsSecret ? Label : Spoken.Join(Label, Value, Note);
    public TextWrapping Wrapping => IsMultiline ? TextWrapping.Wrap : TextWrapping.NoWrap;
    public TextTrimming Trimming => IsMultiline ? TextTrimming.None : TextTrimming.CharacterEllipsis;
    public Thickness DividerThickness => ShowsDivider ? new Thickness(0, 1, 0, 0) : new Thickness(0);
    public Visibility RevealVisibility => IsSecret ? Visibility.Visible : Visibility.Collapsed;
    public Visibility CopyVisibility => CanCopy ? Visibility.Visible : Visibility.Collapsed;
    public Visibility OpenVisibility => CanOpen ? Visibility.Visible : Visibility.Collapsed;
    public Visibility ShowLoginVisibility => LinkedLogin is null ? Visibility.Collapsed : Visibility.Visible;
    public string ShowLoginTip => $"Show “{Value}”";
    public string SpokenText => ToString();
    public Visibility ValueGlyphVisibility => ValueGlyph.Length > 0 ? Visibility.Visible : Visibility.Collapsed;
    public Visibility NoteVisibility => Note.Length > 0 ? Visibility.Visible : Visibility.Collapsed;
    public string RevealGlyph => Shown ? "\uED1A" : "\uE890";
    public string RevealTip => Shown ? $"Hide {Label.ToLowerInvariant()}" : $"Show {Label.ToLowerInvariant()}";
    public string CopyTip => Kind switch
    {
        DetailKind.Password => "Copy password (Ctrl+C)",
        DetailKind.Username => "Copy username (Ctrl+B)",
        DetailKind.OneTimeCode => "Copy one-time code (Ctrl+T)",
        DetailKind.Website => "Copy website (Ctrl+Shift+U)",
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

/// Which template a row of the details has: the folder a login is in is a button across the
/// card, as a related login is; the others have buttons of their own.
internal sealed class DetailRowTemplates : DataTemplateSelector
{
    public DataTemplate? Row { get; set; }
    public DataTemplate? Folder { get; set; }

    public override DataTemplate? SelectTemplate(object item, DependencyObject container) =>
        item is DetailRow { GoesToFolder: true } ? Folder : Row;
}

/// A login the selected one goes with, or one of yours that links to it, with its label and
/// username, which tells apart two accounts at the same place: a click shows it. Its tile is
/// the list's, website icon or picture and all.
internal sealed class RelatedRow(string id, string label, ItemSummary? target, LoginRow? row)
{
    public string Id { get; } = id;
    /// What its tile shows: the login's row in the list, or a question mark for one not shared with you.
    public object Tile => (object?)row ?? this;
    public ImageSource? Image => null;
    public Visibility ImageVisibility => Visibility.Collapsed;
    public bool CanShow => target is not null;
    /// Shared with you without the login it goes with: named by its label.
    public string Title => target?.Name ?? (label.Length > 0 ? label : "Related login");
    public string Detail => target is null ? "Not shared with you"
        : string.Join(" · ", new[] { label, target.Username, target.ArchivedAt is null ? "" : "Archived" }.Where(part => part.Length > 0));
    public Visibility DetailVisibility => Detail.Length > 0 ? Visibility.Visible : Visibility.Collapsed;
    public Visibility ChevronVisibility => CanShow ? Visibility.Visible : Visibility.Collapsed;
    public string Tip => target is null ? "Shared with you without the login it goes with" : $"Show “{target.Name}”";

    public override string ToString() => Spoken.Join(Title, Detail);
    public Brush TileFill => target is not null ? Tiles.Fill(target) : Tiles.Fill(Unknown);
    public string TileText => target is not null ? Tiles.Face(target).Text : "?";
    public FontFamily TileFont => target is not null ? Tiles.Face(target).Font : Tiles.LetterFont;
    public double Opacity => target is null || target.ArchivedAt is not null ? 0.6 : 1;

    private static readonly ItemSummary Unknown = new(
        Id: "", Folder: null, Name: "?", Username: "", Url: "", Owner: null, SharedWith: [], SharedWithGroups: [],
        SharedWithMe: true, Role: Role.View, HasOneTimeCode: false, Fields: [], Description: "", PasswordLabel: "",
        TileColor: "gray", TileIcon: "", TileImageId: "", SignIn: "", SignInName: "", SignInLogin: "",
        ArchivedAt: null, ArchiveReason: "", ArchivedWith: null, Related: []);
}

/// A login in Recently deleted, grey as an archived one is: what it was, who deleted it and
/// when, and its folder.
internal sealed class DeletedRow(DeletedLogin login)
{
    public DeletedLogin Login { get; } = login;
    public string Id => Login.ItemId;
    public string Name => Login.Name;
    public string Deleted => $"Deleted by {Login.DeletedBy} on {AppModel.Day(Login.DeletedAt)}";
    public string Detail => Login.Folder is { } folder ? $"{Deleted} · {folder}" : Deleted;

    public override string ToString() => Spoken.Join(Name, Detail);
    public Visibility DetailVisibility => Visibility.Visible;
    public Brush TileFill => Tiles.Gray;
    public string TileText => Tiles.Initial(Login.Name);
    public FontFamily TileFont => Tiles.LetterFont;
    public ImageSource? Image => null;
    public Visibility ImageVisibility => Visibility.Collapsed;
}
