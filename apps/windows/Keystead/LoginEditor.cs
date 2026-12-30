using System.Collections.ObjectModel;
using System.ComponentModel;
using System.IO;
using System.Runtime.CompilerServices;
using System.Windows;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using Keystead.Core;

namespace Keystead;

/// Something the window binds to that says when it changes.
internal abstract class Observable : INotifyPropertyChanged
{
    public event PropertyChangedEventHandler? PropertyChanged;

    protected bool Set<T>(ref T field, T value, [CallerMemberName] string name = "")
    {
        if (EqualityComparer<T>.Default.Equals(field, value))
        {
            return false;
        }
        field = value;
        Notify(name);
        return true;
    }

    protected void Notify(string name) => PropertyChanged?.Invoke(this, new PropertyChangedEventArgs(name));
}

/// What a login added by Duplicate starts with: everything `From` has, its password, notes,
/// one-time code setup and custom fields in `Details`, and a name of its own.
internal sealed record LoginCopy(ItemSummary From, LoginDetails Details, string Name);

/// A login edited in place, or one being added, as the Mac's editor keeps it: its fields as
/// typed, against what it was. Its folder and who has it stay as they are (Move to folder
/// changes the first). The password, notes and the rest are here only while it's edited,
/// in memory, and go with it.
internal sealed class LoginEditor : Observable
{
    /// The id of a login being added, before it's saved: not one a saved login can have.
    public const string NewLoginId = "new-login";
    /// What a login may call its password in one click; Custom… takes any other name.
    public static readonly string[] CommonPasswordNames = ["Password", "Passcode", "Passphrase", "PIN"];
    /// The longest such a name, or another account's, may be (the client's limits).
    public const int LongestName = 40;
    /// The most related logins one login can have.
    public const int MostRelated = 20;

    private readonly LoginDetails original;
    private readonly Func<string, ItemSummary?> find;

    /// Opened by Change password: the password takes the focus, not the name.
    public bool FocusPassword { get; init; }

    public LoginEditor(
        ItemSummary item, LoginDetails details, ServerAbilities abilities, Func<string, ItemSummary?> find,
        LoginCopy? copy = null)
    {
        Item = item;
        original = details;
        Abilities = abilities;
        this.find = find;
        // A copy starts with what its login has, and its own name; `item` and `details` stay
        // empty, so it all counts as changed, and Save adds it as it is.
        IsCopy = copy is not null;
        var from = copy?.From ?? item;
        var with = copy?.Details ?? details;
        copiedOneTimeCode = copy?.Details.OneTimeCode ?? "";
        name = copy?.Name ?? item.Name;
        url = from.Url;
        username = from.Username;
        description = from.Description;
        passwordName = from.PasswordLabel.Length > 0 ? from.PasswordLabel : "Password";
        tileColor = from.TileColor;
        tileIcon = from.TileIcon;
        signIn = from.SignIn;
        signInLogin = from.SignInLogin;
        password = with.Password;
        notes = with.Notes;
        oneTimeCode = with.OneTimeCode;
        oneTimeSecret = SecretOf(oneTimeCode);
        CheckOneTimeCode();
        foreach (var field in with.Fields)
        {
            AddField(new EditedField(field.Name, field.Value, field.Hidden));
        }
        foreach (var link in from.Related)
        {
            AddRelated(link.Login, link.Label);
        }
        descriptionOpen = description.Length > 0;
        notesOpen = notes.Length > 0;
        Fields.CollectionChanged += (_, _) => Edited();
        Related.CollectionChanged += (_, _) => Edited();
    }

    /// The login as it was, or the new one's placeholder.
    public ItemSummary Item { get; }
    public bool IsNew => Item.Id == NewLoginId;
    /// A new login that started as a copy of another, by Duplicate.
    public bool IsCopy { get; }
    /// The one-time code setup a copy started with, kept, settings and all, while its secret is.
    private readonly string copiedOneTimeCode;
    public ServerAbilities Abilities { get; }

    private string name;
    public string Name
    {
        get => name;
        set => Change(ref name, value);
    }

    private string url;
    public string Url
    {
        get => url;
        set => Change(ref url, value);
    }

    private string username;
    public string Username
    {
        get => username;
        set => Change(ref username, value);
    }

    private string description;
    public string Description
    {
        get => description;
        set => Change(ref description, value);
    }

    private string passwordName;
    /// What the login calls its password: "Password", or a name of its own.
    public string PasswordName
    {
        get => passwordName;
        set => Change(ref passwordName, value);
    }

    private string password;
    public string Password
    {
        get => password;
        set => Change(ref password, value);
    }

    private string notes;
    public string Notes
    {
        get => notes;
        set => Change(ref notes, value);
    }

    private bool descriptionOpen;
    /// The description has its box: it says something, or one was asked for. It stays once
    /// it's there, emptied or not, so nothing moves while typing.
    public bool DescriptionOpen
    {
        get => descriptionOpen;
        set => Set(ref descriptionOpen, value);
    }

    private bool notesOpen;
    /// The notes have their box, as the description does.
    public bool NotesOpen
    {
        get => notesOpen;
        private set => Set(ref notesOpen, value);
    }

    /// Notes for a login without any: nothing to hide yet, so ready to type.
    public void OpenNotes()
    {
        NotesOpen = true;
        NotesShown = true;
    }

    private bool notesShown;
    /// The notes show, to change them; hidden like the password until then.
    public bool NotesShown
    {
        get => notesShown;
        set => Set(ref notesShown, value);
    }

    // MARK: Signing in

    private string signIn;
    /// How it signs in: empty for its password, `email`, an account such as `google`, or
    /// `other:` and a name.
    public string SignIn
    {
        get => signIn;
        set => Change(ref signIn, value);
    }

    private string signInLogin;
    /// The login holding the mailbox or account it signs in with, by id, or empty.
    public string SignInLogin
    {
        get => signInLogin;
        set => Change(ref signInLogin, value);
    }

    public bool SignsIn => signIn.Length > 0;

    /// The address the code goes to, or the account to pick, for one that signs in another way.
    public string UsernameLabel => signIn.Length == 0 ? "Username" : signIn == "email" ? "Code or link sent to" : "Account";

    /// The row naming the login of that mailbox or account.
    public string SignInLoginLabel => signIn == "email" ? "Mailbox login" : $"{SignInName(signIn)} login";

    public static string SignInName(string with) => with.Length == 0 ? "Password" : KeysteadFfiMethods.SignInName(with);

    // MARK: One-time codes

    private string oneTimeCode;
    private string oneTimeSecret;
    /// The secret alone, as it's typed or shown. What's kept is the link the core makes of
    /// it, or the one the login has, settings and all, while its secret stays the same.
    public string OneTimeSecret
    {
        get => oneTimeSecret;
        set
        {
            if (!Set(ref oneTimeSecret, value))
            {
                return;
            }
            var typed = value.Trim();
            if (typed == SecretOf(oneTimeCode))
            {
                return;
            }
            var kept = original.OneTimeCode.Length > 0 ? original.OneTimeCode : copiedOneTimeCode;
            oneTimeCode = typed.Length > 0 && kept.Length > 0 && typed == SecretOf(kept)
                ? kept
                : value;
            CheckOneTimeCode();
            Edited();
        }
    }

    private string? oneTimeProblem;
    /// Why what's typed won't make one-time codes, said as it's typed.
    public string? OneTimeProblem
    {
        get => oneTimeProblem;
        private set
        {
            Set(ref oneTimeProblem, value);
            Notify(nameof(OneTimeProblemVisibility));
        }
    }

    public Visibility OneTimeProblemVisibility => oneTimeProblem is null ? Visibility.Collapsed : Visibility.Visible;

    /// Sets up one-time codes with a QR code's link, settings and all, as the Mac does; the
    /// field shows its secret.
    public void UseOneTimeCodeLink(string link)
    {
        oneTimeCode = link;
        Set(ref oneTimeSecret, SecretOf(link), nameof(OneTimeSecret));
        CheckOneTimeCode();
        Edited();
    }

    /// Says under the field why a picture gave no one-time codes.
    public void ShowOneTimeProblem(string problem) => OneTimeProblem = problem;

    private static string SecretOf(string setup)
    {
        var trimmed = setup.Trim();
        if (trimmed.Length == 0)
        {
            return "";
        }
        try
        {
            return KeysteadFfiMethods.OneTimeCodeSecret(trimmed);
        }
        catch (Exception)
        {
            return trimmed;
        }
    }

    private void CheckOneTimeCode()
    {
        if (oneTimeCode.Trim().Length == 0)
        {
            OneTimeProblem = null;
            return;
        }
        try
        {
            KeysteadFfiMethods.DescribeOneTimeCode(oneTimeCode);
            OneTimeProblem = null;
        }
        catch (Exception error)
        {
            OneTimeProblem = AppModel.Describe(error);
        }
    }

    // MARK: The tile

    private string tileColor;
    /// One of the core's colours, or empty for the one picked from its website.
    public string TileColor
    {
        get => tileColor;
        set
        {
            Change(ref tileColor, value);
        }
    }

    private string tileIcon;
    /// `symbol:` and a symbol's name, `emoji:` and an emoji, or empty for its letter.
    public string TileIcon
    {
        get => tileIcon;
        set => Change(ref tileIcon, value);
    }

    private byte[]? tileImage;
    /// Its website's icon or a picture, a PNG as the login keeps it, shown in place of the rest.
    public byte[]? TileImage
    {
        get => tileImage;
        set
        {
            tileImage = value is { Length: > 0 } ? value : null;
            TileImageChanged = true;
            tileImageSource = Picture(tileImage);
            Edited();
        }
    }

    /// The picture the login keeps, once loaded, without counting as a change.
    public void LoadTileImage(byte[] png)
    {
        if (TileImageChanged || png.Length == 0)
        {
            return;
        }
        tileImage = png;
        tileImageSource = Picture(png);
        Notify(nameof(TileImageSource));
        Notify(nameof(TileImageVisibility));
    }

    /// Changed here: fetched, chosen or taken away.
    public bool TileImageChanged { get; private set; }

    private ImageSource? tileImageSource;
    public ImageSource? TileImageSource => tileImageSource;
    public Visibility TileImageVisibility => tileImageSource is null ? Visibility.Collapsed : Visibility.Visible;
    public bool HasTileImage => tileImage is not null;

    /// The tile as it will look, for the header and the picker.
    private ItemSummary Look => Item with
    {
        Name = name.Trim().Length > 0 ? name : (IsNew ? "New login" : Item.Name),
        Url = url,
        TileColor = tileColor,
        TileIcon = tileIcon,
    };

    public Brush TileFill => Tiles.Fill(Look);
    public string TileText => Tiles.Face(Look).Text;
    public FontFamily TileFont => Tiles.Face(Look).Font;
    public string Initial => Tiles.Initial(Look.Name);

    private static ImageSource? Picture(byte[]? png)
    {
        if (png is null)
        {
            return null;
        }
        try
        {
            var image = new BitmapImage();
            image.BeginInit();
            image.CacheOption = BitmapCacheOption.OnLoad;
            image.StreamSource = new MemoryStream(png);
            image.EndInit();
            image.Freeze();
            return image;
        }
        catch (Exception)
        {
            return null;
        }
    }

    // MARK: Custom fields and related logins

    public ObservableCollection<EditedField> Fields { get; } = [];

    public void AddField(EditedField field)
    {
        field.CanShow = Abilities.Related;
        field.PropertyChanged += (_, _) => Edited();
        Fields.Add(field);
    }

    /// Moves a field to another place among them, where its handle was let go or as Alt+Up and
    /// Alt+Down move it; the order is saved with the login.
    public void MoveField(EditedField field, int to)
    {
        var from = Fields.IndexOf(field);
        if (from >= 0 && to >= 0 && to < Fields.Count && to != from)
        {
            Fields.Move(from, to);
        }
    }

    public ObservableCollection<EditedRelated> Related { get; } = [];

    public EditedRelated AddRelated(string login, string label = "")
    {
        var link = new EditedRelated(login, label, find(login));
        link.PropertyChanged += (_, _) => Edited();
        Related.Add(link);
        return link;
    }

    /// Points a related row at another login.
    public void Relink(EditedRelated link, string login)
    {
        var index = Related.IndexOf(link);
        if (index < 0)
        {
            return;
        }
        var replaced = new EditedRelated(login, link.Label, find(login));
        replaced.PropertyChanged += (_, _) => Edited();
        Related[index] = replaced;
    }

    public bool CanAddRelated => Abilities.Related && Related.Count < MostRelated;

    // MARK: Saving

    private bool saving;
    public bool Saving
    {
        get => saving;
        set
        {
            Set(ref saving, value);
            Edited();
        }
    }

    private string? error;
    /// What went wrong saving it.
    public string? Error
    {
        get => error;
        set
        {
            Set(ref error, value);
            Edited();
        }
    }

    private IEnumerable<LoginField> SavedFields => Fields
        .Where(entry => entry.Name.Trim().Length > 0 || entry.Value.Length > 0)
        .Select(entry => entry.Saved);

    public bool Changed =>
        name.Trim() != Item.Name || username.Trim() != Item.Username || url.Trim() != Item.Url
        || description.Trim() != Item.Description
        || (passwordName == "Password" ? "" : passwordName) != Item.PasswordLabel
        || tileColor != Item.TileColor || tileIcon != Item.TileIcon || TileImageChanged
        || signIn != Item.SignIn || (signIn.Length == 0 ? "" : signInLogin) != (Item.SignIn.Length == 0 ? "" : Item.SignInLogin)
        || !Related.Select(link => link.Saved).SequenceEqual(Item.Related)
        || password != original.Password || notes != original.Notes
        || oneTimeCode.Trim() != original.OneTimeCode
        || !SavedFields.SequenceEqual(original.Fields);

    /// Why Save can't be used yet; a login needs only a name. Not a password: some sign-ins
    /// have none, such as with an emailed code.
    public string? Missing =>
        name.Trim().Length == 0 ? "A login needs a name."
        : Fields.Any(entry => entry.Name.Trim().Length == 0 && entry.Value.Length > 0) ? "Each custom field needs a name."
        : null;

    public bool CanSave => Changed && !saving && Missing is null;

    /// What to know while editing: what went wrong, what's missing for Save, or the website
    /// for a new password.
    public string? Footnote =>
        error
        // A new login says what's missing once something's typed, not while it's empty.
        ?? (Missing is { } missing && (!IsNew || Changed) ? missing : null)
        ?? (!IsNew && password != original.Password ? "Change it on the website or service too, if you haven't already." : null);

    public Visibility FootnoteVisibility => Footnote is null ? Visibility.Collapsed : Visibility.Visible;
    public bool FootnoteWarns => error is not null || (Missing is not null && (!IsNew || Changed));

    /// The fields as they're saved.
    public LoginFields Saved() => new(
        Name: name.Trim(), Username: username.Trim(), Url: url.Trim(),
        Password: password, Notes: notes, OneTimeCode: oneTimeCode.Trim(),
        Fields: SavedFields.ToArray(), Description: description.Trim(),
        PasswordLabel: passwordName == "Password" ? "" : passwordName,
        TileColor: tileColor, TileIcon: tileIcon,
        // Only what changed here: the picture the login keeps stays otherwise, loaded or not.
        TileImage: TileImageChanged ? (tileImage ?? []) : null,
        // With a way to sign in, the password and its name are left out.
        SignIn: signIn, SignInLogin: signIn.Length == 0 ? "" : signInLogin,
        Related: Related.Select(link => link.Saved).ToArray());

    private void Change<T>(ref T field, T value, [CallerMemberName] string name = "")
    {
        if (Set(ref field, value, name))
        {
            Edited();
        }
    }

    /// Something changed: what follows from it, too.
    private void Edited()
    {
        foreach (var derived in Derived)
        {
            Notify(derived);
        }
    }

    private static readonly string[] Derived =
    [
        nameof(Changed), nameof(Missing), nameof(CanSave), nameof(Footnote), nameof(FootnoteVisibility),
        nameof(FootnoteWarns), nameof(SignsIn), nameof(UsernameLabel), nameof(SignInLoginLabel),
        nameof(TileFill), nameof(TileText), nameof(TileFont), nameof(Initial), nameof(TileImageSource),
        nameof(TileImageVisibility), nameof(HasTileImage), nameof(CanAddRelated),
    ];
}

/// A custom field as it's edited. The value is as secret as the password, unless the field
/// is shown rather than hidden, as an account number can be.
internal sealed class EditedField(string name = "", string value = "", bool hidden = true) : Observable
{
    private string name = name;
    public string Name
    {
        get => name;
        set => Set(ref name, value);
    }

    private string value = value;
    public string Value
    {
        get => value;
        set
        {
            if (Set(ref this.value, value))
            {
                Notify(nameof(Multiline));
            }
        }
    }

    /// Backup codes one per line, or a value that came with line breaks: hidden, it can't
    /// be typed into, and shown, it's edited on its lines.
    public bool Multiline => value.Contains('\n') || value.Contains('\r');

    private bool hidden = hidden;
    /// Hidden like the password, as a new field is; or shown on the login's page and copied
    /// as the username is.
    public bool Hidden
    {
        get => hidden;
        set
        {
            if (Set(ref hidden, value))
            {
                Notify(nameof(HiddenVisibility));
                Notify(nameof(ShownVisibility));
                Notify(nameof(LockGlyph));
                Notify(nameof(LockTip));
                Notify(nameof(CanLock));
            }
        }
    }

    /// The server keeps fields shown rather than hidden (0.27.0 and later).
    public bool CanShow { get; set; } = true;

    /// The lock can be clicked: always to hide it again, and to show it if the server can.
    public bool CanLock => !hidden || CanShow;

    public Visibility HiddenVisibility => hidden ? Visibility.Visible : Visibility.Collapsed;
    public Visibility ShownVisibility => hidden ? Visibility.Collapsed : Visibility.Visible;

    /// Segoe Fluent Icons' Lock, or Unlock.
    public string LockGlyph => hidden ? "\uE72E" : "\uE785";

    public string LockTip => !hidden ? "Shown on the login's page and copied as the username is: click to hide it like the password"
        : CanShow ? "Hidden like the password: click to show it on the login's page"
        : "Fields that aren't hidden need your server on 0.27.0 or later";

    public LoginField Saved => new(name.Trim(), value, hidden);
}

/// Another login a login goes with, as it's edited: which, and what it is to this one.
internal sealed class EditedRelated(string login, string label, ItemSummary? target) : Observable
{
    public string Login { get; } = login;
    /// The login, if it's one you can open; shared with you without it, it isn't.
    public ItemSummary? Target { get; } = target;

    private string label = label;
    public string Label
    {
        get => label;
        set => Set(ref label, value);
    }

    public string Title => Target?.Name ?? "A login you can't open";
    public Brush? TileFill => Target is { } item ? Tiles.Fill(item) : null;
    public string TileText => Target is { } item ? Tiles.Face(item).Text : "?";
    public FontFamily TileFont => Target is { } item ? Tiles.Face(item).Font : Tiles.LetterFont;

    public RelatedLogin Saved => new(Login, label.Trim());
}
