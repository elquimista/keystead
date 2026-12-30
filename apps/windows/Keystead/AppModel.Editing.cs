using System.IO;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using Keystead.Core;

namespace Keystead;

/// What to do once the question about a login's unsaved changes is answered: `Then` after
/// saving them or not, `Back` on Cancel, to undo the click that asked.
internal sealed record Leaving(Action Then, Action Back);

/// How the question about unsaved changes was answered.
internal enum LeavingAnswer
{
    Save,
    DontSave,
    Cancel,
}

/// Adding, editing, moving, archiving and deleting logins, as the Mac does: a login is
/// edited in place, its rows becoming fields, and a new one is added the same way, at the
/// top of the list. Leaving one with changes asks first, as a document's window does.
internal sealed partial class AppModel
{
    private LoginEditor? editor;
    /// The login being edited or added, if one is.
    public LoginEditor? Editor
    {
        get => editor;
        private set
        {
            Set(ref editor, value);
            Notify(nameof(IsEditing));
            // Back and forward wait while it's edited.
            NoteVisitSoon();
        }
    }

    public bool IsEditing => editor is not null;

    /// The new login's row, at the top of the list while it's added.
    private LoginRow? newRow;
    /// What was selected before a new login was started, put back if it's dropped.
    private string? selectedBeforeNew;
    private bool nonePickedBeforeNew;
    /// A login to select after the next reload, such as one just added.
    private string? selectAfterReload;

    private Leaving? leaving;
    /// Set while the window asks whether to save the changes to the login being edited.
    public Leaving? LeavingAsked
    {
        get => leaving;
        private set
        {
            Set(ref leaving, value);
            // Answered: what's shown now is a step.
            NoteVisitSoon();
        }
    }

    private ServerAbilities? abilities;
    private bool abilitiesVerified;
    private bool? keepsDeleted;

    /// The login whose changes the question is about, as it reads in it.
    public string LeavingTitle => editor is not { } editing ? ""
        : editing.IsNew
            ? editing.Name.Trim().Length == 0 ? "Do you want to save this new login?" : $"Do you want to save the new login “{editing.Name.Trim()}”?"
            : $"Do you want to save the changes you made to “{editing.Item.Name}”?";

    public string LeavingText => editor?.IsNew == true
        ? "It will be lost if you don't save it."
        : "Your changes will be lost if you don't save them.";

    // MARK: What you can do

    /// You can change it: not one you can only view.
    public static bool CanChange(ItemSummary item) => item.Role != Role.View && item.Id != LoginEditor.NewLoginId;

    public bool CanEditSelected => selected?.Item is { } item && CanChange(item) && editor is null;

    /// You can change it, and it's in a folder or yours.
    public static bool CanMove(ItemSummary item) =>
        CanChange(item) && item.Owner is null && !(item.Folder is null && item.SharedWithMe);

    public bool ServerTakesArchive => abilities?.Archive ?? true;

    internal ItemSummary? FindItem(string id) => itemById.GetValueOrDefault(id);

    private ItemSummary? Find(string id) => itemById.GetValueOrDefault(id);

    private async Task<ServerAbilities> AbilitiesAsync()
    {
        if ((abilitiesVerified && abilities is not null) || source is not { } from)
        {
            return abilities ?? ServerAbilities.All;
        }
        try
        {
            abilities = await Task.Run(from.Abilities);
            abilitiesVerified = true;
        }
        catch (Exception)
        {
            // Keep local snapshot's cached abilities while offline.
        }
        return abilities ?? ServerAbilities.All;
    }

    private async Task VerifyAbilitiesAsync(ILoginSource from)
    {
        try
        {
            var (fetched, takesAvatars) = await Task.Run(() => (from.Abilities(), from.ServerTakesAvatars()));
            if (source == from)
            {
                abilities = fetched;
                abilitiesVerified = true;
                ServerTakesAvatars = takesAvatars;
            }
        }
        catch (Exception)
        {
            // Retried after the next sync.
        }
    }

    // MARK: Editing

    /// Edits the selected login in place.
    public async Task EditAsync(bool focusPassword = false)
    {
        if (!CanEditSelected || changing || selected is not { } row || source is not { } from)
        {
            return;
        }
        try
        {
            var details = await Task.Run(() => from.Details(row.Id));
            var known = await AbilitiesAsync();
            if (selected != row || editor is not null || changing || source != from)
            {
                return;
            }
            var editing = new LoginEditor(row.Item, details, known, Find) { FocusPassword = focusPassword };
            Editor = editing;
            if (row.Item.TileImageId.Length > 0)
            {
                var png = await Task.Run(() => from.TileImage(row.Id));
                editing.LoadTileImage(png);
            }
        }
        catch (Exception error)
        {
            Message = Describe(error);
        }
    }

    /// The largest picture of a QR code read, as the core reads.
    private const long MaxQrImage = 64 * 1024 * 1024;

    /// Reads the one-time code secret from a screenshot or image of a site's QR code, as the
    /// Mac does: what's kept is the code's link, settings and all. The picture is read in
    /// memory, and nothing of it is kept.
    public async Task ReadOneTimeCodeQrAsync(LoginEditor editing, string file)
    {
        byte[]? image;
        try
        {
            image = await Task.Run(() => new FileInfo(file).Length > MaxQrImage ? null : File.ReadAllBytes(file));
        }
        catch (Exception error) when (error is IOException or UnauthorizedAccessException)
        {
            if (editor == editing)
            {
                editing.ShowOneTimeProblem($"Couldn't open that file ({error.Message}).");
            }
            return;
        }
        if (image is null)
        {
            if (editor == editing)
            {
                editing.ShowOneTimeProblem("That image is too big to read.");
            }
            return;
        }
        await ReadOneTimeCodeQrAsync(editing, image);
        Array.Clear(image);
    }

    /// Reads the one-time code secret from a picture of a site's QR code, in memory.
    public async Task ReadOneTimeCodeQrAsync(LoginEditor editing, byte[] image)
    {
        try
        {
            var link = await Task.Run(() => KeysteadFfiMethods.ReadOneTimeCodeQr(image));
            if (editor != editing)
            {
                return;
            }
            if (link is null)
            {
                editing.ShowOneTimeProblem("There's no one-time code QR code in that image.");
            }
            else
            {
                editing.UseOneTimeCodeLink(link);
            }
        }
        catch (Exception error)
        {
            if (editor == editing)
            {
                editing.ShowOneTimeProblem(Describe(error));
            }
        }
    }

    /// Starts a new login in the list shown, or with no folder in All logins where it
    /// wouldn't show there: Shared with me, the Archive, or a folder you can only view.
    public void NewLogin()
    {
        if (!changing)
        {
            AfterEditing(() => _ = StartNewLoginAsync());
        }
    }

    /// Duplicate, as the Mac's: a new login with everything the selected one has, from its
    /// password to its icon, named "… - Copy" as File Explorer names a copy, in its folder,
    /// or yours alone where you can't add to that folder. Nothing is saved until Save, as for
    /// New login, and it's shared only as its folder is: not with whoever the login was
    /// shared with directly. Even one you can only view, whose password you can copy anyway.
    public void Duplicate()
    {
        if (!changing && editor is null && selected?.Item is { } item && item.Id != LoginEditor.NewLoginId)
        {
            _ = StartNewLoginAsync(item);
        }
    }

    /// A copy's name, as File Explorer's: "Name - Copy", or "Name - Copy (2)" and on where a
    /// login in the same place has that one.
    private string CopyName(ItemSummary item, string? folder)
    {
        var taken = items.Where(other => other.Folder == folder).Select(other => other.Name).ToHashSet();
        var first = $"{item.Name} - Copy";
        if (!taken.Contains(first))
        {
            return first;
        }
        var number = 2;
        while (taken.Contains($"{first} ({number})"))
        {
            number++;
        }
        return $"{first} ({number})";
    }

    /// Starts a new login, empty or as a copy of `copying`.
    private async Task StartNewLoginAsync(ItemSummary? copying = null)
    {
        if (source is not { } from)
        {
            return;
        }
        var known = await AbilitiesAsync();
        LoginDetails? copied = null;
        byte[] picture = [];
        if (copying is not null)
        {
            try
            {
                copied = await Task.Run(() => from.Details(copying.Id));
                if (copying.TileImageId.Length > 0)
                {
                    picture = await Task.Run(() => from.TileImage(copying.Id));
                }
            }
            catch (Exception error)
            {
                Message = Describe(error);
                return;
            }
        }
        // Locked, or another login opened for editing, meanwhile.
        if (source != from || editor is not null || changing)
        {
            return;
        }
        string? folder = null;
        if (copying is not null)
        {
            // In its login's folder, where you can add to it.
            if (copying.Folder is { } its && ArchivedFolderContaining(its) is null
                && folderList.Any(entry => entry.Name == its && entry.Role != Role.View))
            {
                folder = its;
            }
            // In the list shown if it has it, as All logins does; otherwise there.
            var listed = section?.Kind switch
            {
                NavKind.AllLogins => true,
                NavKind.NoFolder => folder is null,
                NavKind.Folder => section.Folder == folder,
                _ => false,
            };
            if (!listed)
            {
                section = Sections.FirstOrDefault();
                Notify(nameof(Section));
                Notify(nameof(IsAccountPage));
            }
        }
        else
        {
            switch (section?.Kind)
            {
                case NavKind.AllLogins or NavKind.NoFolder:
                    break;
                case NavKind.Folder when folderList.Any(entry => entry.Name == section.Folder && entry.Role != Role.View):
                    folder = section.Folder;
                    break;
                default:
                    // Shown where it goes.
                    section = Sections.FirstOrDefault();
                    Notify(nameof(Section));
                    Notify(nameof(IsAccountPage));
                    break;
            }
        }
        if (search.Length > 0)
        {
            search = "";
            ForgetSearchStart();
            Notify(nameof(Search));
        }
        selectedBeforeNew = selected?.Id;
        nonePickedBeforeNew = nonePicked;
        var item = new ItemSummary(
            Id: LoginEditor.NewLoginId, Folder: folder, Name: "", Username: "", Url: "", Owner: null,
            SharedWith: [], SharedWithGroups: [], SharedWithMe: false, Role: Role.Manage,
            HasOneTimeCode: false, Fields: [], Description: "", PasswordLabel: "", TileColor: "",
            TileIcon: "", TileImageId: "", SignIn: "", SignInName: "", SignInLogin: "",
            ArchivedAt: null, ArchiveReason: "", ArchivedWith: null, Related: [], ShownFields: []);
        var copy = copying is null || copied is null ? null : new LoginCopy(copying, copied, CopyName(copying, folder));
        var editing = new LoginEditor(item, new LoginDetails("", "", "", []), known, Find, copy);
        // A copy keeps its login's icon, saved with it as one chosen here is, and its row
        // shows it, loaded as its login's row loads it.
        if (picture.Length > 0)
        {
            editing.TileImage = picture;
        }
        newRow = copying is null
            ? new LoginRow(item, LoadImageAsync)
            : new LoginRow(item with { TileImageId = copying.TileImageId }, _ => LoadImageAsync(Row(copying)));
        // Its row follows its name and tile as they're typed, as Contacts' new card does.
        editing.PropertyChanged += (_, e) =>
        {
            if (e.PropertyName is nameof(LoginEditor.Name) or nameof(LoginEditor.TileFill) or nameof(LoginEditor.TileText))
            {
                newRow?.ShowAs(editing.Name.Trim().Length > 0 ? editing.Name.Trim() : "New login",
                    editing.TileFill, editing.TileText, editing.TileFont);
            }
        };
        newRow.ShowAs(editing.Name.Trim().Length > 0 ? editing.Name.Trim() : "New login",
            editing.TileFill, editing.TileText, editing.TileFont);
        Editor = editing;
        Refilter();
    }

    /// Cancel: puts everything back as it was, or drops the new login and selects what was
    /// selected before it.
    public void StopEditing()
    {
        // Not while it's being saved: the save decides.
        if (editor?.Saving == true)
        {
            return;
        }
        var wasNew = editor?.IsNew == true;
        EndEditing();
        if (wasNew)
        {
            selectAfterReload = selectedBeforeNew;
            nonePicked = nonePickedBeforeNew;
            Refilter();
        }
        else
        {
            ShowDetails();
        }
    }

    /// Ends editing, leaving the list as it is.
    private void EndEditing()
    {
        Editor = null;
        LeavingAsked = null;
        newRow = null;
    }

    /// Does `next` once no login is edited: at once if none is, or the one that is has no
    /// changes (editing just ends); otherwise once the question about them is answered.
    public void AfterEditing(Action next, Action? back = null)
    {
        if (editor is not { } editing)
        {
            next();
            return;
        }
        // While it's saved, or already asked about: the click is undone.
        if (editing.Saving || LeavingAsked is not null)
        {
            back?.Invoke();
            return;
        }
        if (editing.Changed)
        {
            Notify(nameof(LeavingTitle));
            Notify(nameof(LeavingText));
            LeavingAsked = new Leaving(next, back ?? (() => { }));
            return;
        }
        StopEditing();
        next();
    }

    /// The answer to whether to save the changes: Save, then go on, or stay if it can't be
    /// saved; Don't save, and go on; or Cancel, staying, with the click undone.
    public async Task AnswerLeavingAsync(Leaving asked, LeavingAnswer answer)
    {
        // Only the question it answers.
        if (LeavingAsked != asked)
        {
            return;
        }
        LeavingAsked = null;
        switch (answer)
        {
            case LeavingAnswer.Save:
                if (editor?.CanSave == true && await SaveAsync())
                {
                    asked.Then();
                }
                else
                {
                    asked.Back();
                }
                break;
            case LeavingAnswer.DontSave:
                StopEditing();
                asked.Then();
                break;
            default:
                asked.Back();
                break;
        }
    }

    /// Saves the login being edited, or adds the new one. False, with why in the editor, if
    /// it couldn't be.
    public async Task<bool> SaveAsync()
    {
        if (editor is not { CanSave: true } editing || source is not { } from)
        {
            return false;
        }
        editing.Error = null;
        editing.Saving = true;
        var fields = editing.Saved();
        try
        {
            if (editing.IsNew)
            {
                var folder = editing.Item.Folder;
                var id = await Task.Run(() => from.AddLogin(folder, fields));
                if (editor != editing)
                {
                    // Locked meanwhile: there's no list to show it in.
                    return true;
                }
                EndEditing();
                // Shown, selected, in the list it was started in.
                selectAfterReload = id;
                await ReloadAsync();
                return true;
            }
            var outcome = await Task.Run(() => from.UpdateLogin(editing.Item.Id, fields));
            if (editor != editing)
            {
                return true;
            }
            EndEditing();
            await ReloadAsync();
            ShowDetails();
            // Someone else changed it first: theirs shows, with why, and nothing was saved.
            if (outcome is SaveOutcome.Conflict conflict)
            {
                Message = ConflictNote(conflict, "your changes weren't saved");
            }
            return true;
        }
        catch (Exception error)
        {
            if (editor == editing)
            {
                editing.Error = Describe(error);
                editing.Saving = false;
            }
            return false;
        }
    }

    private static string ConflictNote(SaveOutcome.Conflict conflict, string doing) =>
        $"{conflict.Author} changed this login first, so {doing}. You now have their version; look at it, "
        + "then try again if you still need to.";

    /// After a reload: the login being edited went, deleted or no longer shared with you,
    /// so editing ends.
    private void EditedLoginGone()
    {
        if (editor is { IsNew: false } editing && Find(editing.Item.Id) is null)
        {
            EndEditing();
            Message = $"“{editing.Item.Name}” was deleted, or is no longer shared with you, so your changes weren't saved.";
        }
    }

    /// Copies part of a secret typed or shown in the editor, as the login's page copies
    /// one: out of Windows' clipboard history, cleared after 30 seconds.
    /// False, saying why, if it couldn't be.
    public async Task<bool> CopyTypedSecretAsync(string text)
    {
        if (await clipboard.CopyAsync(text) is { } problem)
        {
            Message = problem;
            return false;
        }
        Noted("Copied.", secret: true);
        return true;
    }

    // MARK: Signing in, icons

    /// The logins that may hold the mailbox or account a login signs in with.
    public async Task<string[]> SignInCandidatesAsync(string with, string username, string itemId)
    {
        if (source is not { } from || with.Length == 0)
        {
            return [];
        }
        try
        {
            var id = itemId == LoginEditor.NewLoginId ? "" : itemId;
            return await Task.Run(() => from.SignInCandidates(with, username, id));
        }
        catch (Exception)
        {
            return [];
        }
    }

    /// The icon of the website `url` is on: one another login keeps for that site, or else
    /// fetched from the site itself, once; with `fresh`, from the site even so.
    public async Task<byte[]> WebsiteIconAsync(string url, bool fresh)
    {
        if (fresh)
        {
            return await Task.Run(() => KeysteadFfiMethods.FetchWebsiteIcon(url));
        }
        if (source is not { } from)
        {
            return [];
        }
        return await Task.Run(() => from.WebsiteIcon(url));
    }

    /// A picture of your own, from a file or the clipboard, drawn as a login keeps it:
    /// made a PNG here, no bigger than 512 pixels, then drawn by the core.
    public static async Task<byte[]> TilePictureAsync(BitmapSource picture)
    {
        var scale = Math.Min(1, 512.0 / Math.Max(picture.PixelWidth, picture.PixelHeight));
        BitmapSource sized = scale < 1 ? new TransformedBitmap(picture, new ScaleTransform(scale, scale)) : picture;
        var png = new PngBitmapEncoder();
        png.Frames.Add(BitmapFrame.Create(sized));
        using var stream = new MemoryStream();
        png.Save(stream);
        var bytes = stream.ToArray();
        return await Task.Run(() => KeysteadFfiMethods.TilePicture(bytes));
    }

    // MARK: Deleting, archiving, moving

    /// Whether the server keeps deleted logins for 30 days, asked once per unlock.
    public async Task<bool> KeepsDeletedAsync()
    {
        if (keepsDeleted is { } known || source is not { } from)
        {
            return keepsDeleted ?? false;
        }
        try
        {
            keepsDeleted = await Task.Run(from.KeepsDeleted);
        }
        catch (Exception)
        {
            // Unknown: said as if it can't come back, which is never wrong to warn.
            return false;
        }
        return keepsDeleted.Value;
    }

    /// Who loses the login, and whether it can come back, in a sentence or two.
    public static string DeleteConsequence(ItemSummary item, bool keeps)
    {
        var shared = item.SharedWith.Concat(item.SharedWithGroups.Select(group => $"everyone in {group}")).ToList();
        var people = Joined(shared);
        const string back = " Recently deleted can bring it back for 30 days.";
        string whoLoses;
        if (item.Folder is { } folder)
        {
            whoLoses = shared.Count == 0 ? $"everyone in “{folder}”" : $"everyone in “{folder}” and for {people}";
        }
        else if (item.SharedWithMe)
        {
            var others = (item.Owner is { } owner ? new[] { owner } : []).Concat(shared).ToList();
            whoLoses = (others.Count == 0 ? "everyone it's shared with" : Joined(others)) + " as well as for you";
        }
        else if (shared.Count == 0)
        {
            return keeps ? "Only you have this login." + back : "Only you have this login. Once deleted, it can't be brought back.";
        }
        else
        {
            whoLoses = $"you and for {people}";
        }
        return keeps ? $"It's deleted for {whoLoses}." + back : $"It's deleted for {whoLoses}, and can't be brought back.";
    }

    /// "Mo, Ana and everyone in Ops".
    internal static string Joined(IReadOnlyList<string> names) => names.Count switch
    {
        0 => "",
        1 => names[0],
        _ => string.Join(", ", names.Take(names.Count - 1)) + " and " + names[^1],
    };

    /// Deletes the selected login for everyone who can open it, then selects the next.
    public Task DeleteSelectedAsync() =>
        ChangeSelectedAsync(CanChange, leavesList: true, from => (item) =>
            from.DeleteLogin(item.Id) is SaveOutcome.Conflict conflict ? ConflictNote(conflict, "it wasn't deleted") : null,
            item => $"Deleted “{item.Name}”.");

    /// What archiving does, said before it's done.
    public const string ArchiveConsequence =
        "It leaves your lists and search for everyone who has it, and stays in Archive as it is: fields, "
        + "folder, sharing and history. Unarchive brings it back.";

    /// Archives the selected login: its account is no longer in use, for everyone who has it.
    public Task ArchiveSelectedAsync(string reason) =>
        ChangeSelectedAsync(item => CanChange(item) && item.ArchivedAt is null, leavesList: true, from => item =>
            // None archived: someone changed it first, and this copy now has their version.
            from.ArchiveLogins([item.Id], reason.Trim()) == 0 ? ChangedFirst(item, "it wasn't archived") : null,
            item => $"Archived “{item.Name}”.");

    /// Brings the selected login back into use, for everyone who has it, in its folder.
    public Task UnarchiveSelectedAsync() =>
        ChangeSelectedAsync(item => CanChange(item) && item.ArchivedAt is not null, leavesList: true, from => item =>
            from.UnarchiveLogins([item.Id]) == 0 ? ChangedFirst(item, "it wasn't brought back") : null,
            item => $"“{item.Name}” is back in use.");

    private static string ChangedFirst(ItemSummary item, string doing) =>
        $"Someone changed “{item.Name}” first, so {doing}. You now have their version; look at it, then try "
        + "again if you still need to.";

    /// A change to a login under way with the server: editing, adding and other changes
    /// wait until it's done.
    private bool changing;

    /// Makes a change to the selected login with the server, then shows the list again: the
    /// login after it selected if it leaves the list, or it, still selected, with why, if
    /// the change didn't take. `change` says why not, or nothing once it's done.
    private async Task ChangeSelectedAsync(
        Func<ItemSummary, bool> can, bool leavesList, Func<ILoginSource, Func<ItemSummary, string?>> change,
        Func<ItemSummary, string> done)
    {
        if (changing || editor is not null || selected?.Item is not { } item || source is not { } from || !can(item))
        {
            return;
        }
        changing = true;
        var next = leavesList ? NextAfter(item.Id) : item.Id;
        try
        {
            var problem = await Task.Run(() => change(from)(item));
            if (source != from)
            {
                return;
            }
            // Unless another login was clicked meanwhile.
            if (selected?.Id == item.Id)
            {
                selectAfterReload = problem is null ? next : item.Id;
            }
            await ReloadAsync();
            if (problem is null)
            {
                Noted(done(item), secret: false);
            }
            else
            {
                Message = problem;
            }
        }
        catch (Exception error)
        {
            Message = Describe(error);
        }
        finally
        {
            changing = false;
        }
    }

    /// Where the selected login can move: your folders you can do more in than view, and no
    /// folder, apart from where it is.
    public IReadOnlyList<MoveTarget> MoveTargets()
    {
        if (selected?.Item is not { } item || !CanMove(item))
        {
            return [];
        }
        var targets = folderList
            .Where(folder => folder.Role != Role.View && folder.Name != item.Folder)
            .Select(folder => folder.Name)
            .Order(StringComparer.CurrentCultureIgnoreCase)
            .Select(name => new MoveTarget(name))
            .ToList();
        if (item.Folder is not null)
        {
            targets.Add(new MoveTarget(null));
        }
        return targets;
    }

    /// What moving the selected login to `folder` changes for others, to ask about first;
    /// null when nobody but you gains or loses it.
    public async Task<string?> MoveQuestionAsync(string? folder)
    {
        if (selected?.Item is not { } item || source is not { } from)
        {
            return null;
        }
        try
        {
            var before = item.Folder is { } old ? await Task.Run(() => from.FolderOthers(old)) : [];
            var after = folder is not null ? await Task.Run(() => from.FolderOthers(folder)) : [];
            if (before.SetEquals(after))
            {
                return null;
            }
        }
        catch (Exception)
        {
            // Who's in them can't be found out: asked, to be safe.
        }
        var lines = new List<string>();
        if (item.Folder is { } current)
        {
            lines.Add($"Whoever has it only through “{current}” loses it, and its password goes on their To Change list.");
        }
        lines.Add(folder is not null
            ? $"Everyone in “{folder}” gets it. People and groups it's shared with directly keep it."
            : "Then only you have it, and the people and groups it's shared with directly.");
        return string.Join(" ", lines);
    }

    /// Moves the selected login to `folder`, or out of folders as yours (null). It stays
    /// selected if the list shown still has it, as in All logins.
    public Task MoveSelectedAsync(string? folder) =>
        ChangeSelectedAsync(CanMove, leavesList: section?.Kind is NavKind.Folder or NavKind.NoFolder, from => item =>
            from.MoveLogin(item.Id, folder) is SaveOutcome.Conflict conflict ? ConflictNote(conflict, "it wasn't moved") : null,
            item => $"Moved “{item.Name}” to {(folder is null ? "No folder" : $"“{folder}”")}.");

    /// The login after this one in the list, or else the one before, to select once it
    /// leaves, as Mail selects the next message.
    private string? NextAfter(string id)
    {
        var index = rows.ToList().FindIndex(row => row.Id == id);
        return index < 0 ? null : index + 1 < rows.Count ? rows[index + 1].Id : index > 0 ? rows[index - 1].Id : null;
    }

    // MARK: Related logins

    /// Shows another login, from a related one or the one it signs in with, or one just
    /// recovered: in the list shown if it's there, else where it lives, as the Mac goes and
    /// File Explorer's Open file location: its folder, opened in the pane; No folder for one
    /// of yours outside folders, Shared with me for one shared with you directly; the Archive
    /// for an archived one, unless its folder is archived, which shows it.
    public void ShowLogin(string id)
    {
        if (Find(id) is not { } item)
        {
            return;
        }
        AfterEditing(() =>
        {
            NoteSelectionLeft();
            // On its own, rather than among several.
            Several = [];
            if (!ShowsLogins || !rows.Any(row => row.Id == id))
            {
                GoTo(HomeOf(item));
            }
            selectAfterReload = id;
            Refilter();
        });
    }

    /// Changes to a place in the pane alone, or All logins, with nothing searched for; the
    /// list is then filtered for it.
    private void GoTo(NavEntry? place)
    {
        ForgetSeveralFolders();
        section = place ?? Sections.FirstOrDefault(entry => entry.Kind == NavKind.AllLogins) ?? Sections.FirstOrDefault();
        search = "";
        ForgetSearchStart();
        Notify(nameof(Search));
        Notify(nameof(Section));
        Notify(nameof(IsAccountPage));
    }

    /// Goes to the folder a login is in, opened in the pane, with the login still selected
    /// there, unless it's archived and its folder isn't: that one is only in the Archive.
    public void ShowFolderOf(string id)
    {
        if (Find(id) is not { Folder: { } folder })
        {
            return;
        }
        AfterEditing(() =>
        {
            NoteSelectionLeft();
            Several = [];
            if (Reveal(folder))
            {
                BuildSections();
            }
            GoTo(Sections.FirstOrDefault(entry => entry.Kind == NavKind.Folder && entry.Folder == folder));
            selectAfterReload = id;
            Refilter();
            NoteVisitSoon();
        });
    }

    /// Where a login lives in the navigation pane, its folder opened to show.
    private NavEntry? HomeOf(ItemSummary item)
    {
        var inArchivedFolder = item.Folder is { } folder && ArchivedFolderContaining(folder) is not null;
        if (item.Folder is { } home && (item.ArchivedAt is null || inArchivedFolder))
        {
            if (Reveal(home))
            {
                BuildSections();
            }
            return Sections.FirstOrDefault(entry => entry.Kind == NavKind.Folder && entry.Folder == home);
        }
        var kind = item.ArchivedAt is not null ? NavKind.Archive
            : item.Folder is null && item.SharedWithMe ? NavKind.SharedWithMe
            : NavKind.NoFolder;
        return Sections.FirstOrDefault(entry => entry.Kind == kind);
    }

    /// The logins a list of related ones could pick from: all yours but this one and those
    /// already chosen, archived ones last.
    public IReadOnlyList<ItemSummary> LoginsToChoose(string except, IEnumerable<string> leavingOut)
    {
        var left = leavingOut.ToHashSet();
        return items
            .Where(item => item.Id != except && !left.Contains(item.Id))
            .OrderBy(item => item.ArchivedAt is null ? 0 : 1)
            .ThenBy(item => item.Name, StringComparer.CurrentCultureIgnoreCase)
            .ThenBy(item => item.Username, StringComparer.CurrentCultureIgnoreCase)
            .ToList();
    }

    /// Those of them found for what's typed, as quick search finds them: every word, or each
    /// word's letters in order ("dreg" for Domain registrar), the best first; all of them by
    /// name when nothing is. Archived ones still last.
    public IReadOnlyList<ItemSummary> LoginsToChoose(
        string except, IEnumerable<string> leavingOut, string query, int limit = int.MaxValue)
    {
        if (limit <= 0)
        {
            return [];
        }
        var index = EnsureSearchIndex();
        var left = leavingOut.ToHashSet();
        var words = FuzzyMatch.Words(query);
        if (words.Length == 0 && limit < int.MaxValue)
        {
            // Fast path for bounded empty-query login pickers: take live items in pre-sorted
            // name order first, only falling back to archived ones if fewer than `limit` exist.
            var live = new List<ItemSummary>(Math.Min(limit, items.Length));
            foreach (var item in index.Search("", limit + left.Count + 1, includeArchived: false))
            {
                if (item.Id != except && !left.Contains(item.Id))
                {
                    live.Add(item);
                    if (live.Count == limit)
                    {
                        return live;
                    }
                }
            }
            foreach (var item in index.Search("", int.MaxValue, includeArchived: true))
            {
                if (item.ArchivedAt is not null && item.Id != except && !left.Contains(item.Id))
                {
                    live.Add(item);
                    if (live.Count == limit)
                    {
                        break;
                    }
                }
            }
            return live;
        }
        return [.. index.Search(query, int.MaxValue, includeArchived: true)
            .Where(item => item.Id != except && !left.Contains(item.Id))
            .OrderBy(item => item.ArchivedAt is null ? 0 : 1)
            .Take(limit)];
    }
}

/// A place a login can move to: a folder, or none.
internal sealed record MoveTarget(string? Folder)
{
    public string Name => Folder ?? "No folder";
    public string Glyph => Folder is null ? "\uE8B7" : "\uE8B7";
    public override string ToString() => Name;
}
