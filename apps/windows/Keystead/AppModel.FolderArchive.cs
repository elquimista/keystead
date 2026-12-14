using Keystead.Core;

namespace Keystead;

/// Archiving a folder as a whole, as on the Mac: its logins and those in the folders inside
/// it, with one reason, for everyone who has it. It then leaves Folders and shows under
/// Archive, as Mail nests mailboxes, with the folders inside it, listing its logins in grey;
/// Archive itself lists only the logins archived on their own. Logins you can only view
/// stay in use, and keep the folder in use; those already archived on their own keep when
/// and why. Unarchive folder brings it back with the logins archived with it.
internal sealed partial class AppModel
{
    /// The folders archived as a whole, by name, as the core works them out from the logins.
    private HashSet<string> archivedFolders = [];

    private void FindArchivedFolders() =>
        archivedFolders = [.. KeysteadFfiMethods.ArchivedFolders(
            [.. items.Select(item => new FolderLogin(item.Folder, item.ArchivedAt is not null, item.ArchivedWith))])];

    /// The archived folder `folder` is, or the nearest one it's inside, if any.
    public string? ArchivedFolderContaining(string folder) =>
        archivedFolders.Where(archived => folder == archived || folder.StartsWith(archived + FolderSeparator, StringComparison.Ordinal))
            .MaxBy(archived => archived.Length);

    /// The archived folders not inside another, as Archive lists them.
    private IEnumerable<string> ArchivedRoots =>
        archivedFolders.Where(folder => !archivedFolders.Any(other => folder.StartsWith(other + FolderSeparator, StringComparison.Ordinal)));

    /// The logins in `folder` and the folders inside it.
    public IReadOnlyList<ItemSummary> LoginsInside(string folder) =>
        [.. items.Where(item => item.Folder is { } name
            && (name == folder || name.StartsWith(folder + FolderSeparator, StringComparison.Ordinal)))];

    /// Whether Archive shows the archived folders under it. Kept across launches.
    public bool ShowsArchivedFolders
    {
        get => Settings.ShowsArchivedFolders;
        set
        {
            Settings.ShowsArchivedFolders = value;
            // Closing it while showing an archived folder shows Archive instead.
            if (!value && section is { Archived: true }
                && Sections.FirstOrDefault(entry => entry.Kind == NavKind.Archive) is { } archive)
            {
                Section = archive;
            }
            BuildSections();
        }
    }

    /// Something to archive, for one who manages it: an empty folder is for deleting.
    public bool CanArchiveFolder(string folder) =>
        ManagesFolder(folder) && ArchivedFolderContaining(folder) is null && LoginsInside(folder).Count > 0;

    /// What archiving a folder does: the logins it takes, where the folder goes, and what
    /// stays; and whether there's anything for a reason, and anything to do at all.
    public (string Text, bool TakesReason, bool Archives) ArchiveFolderText(string folder)
    {
        var logins = LoginsInside(folder);
        var archivable = logins.Count(item => item.ArchivedAt is null && item.Role != Role.View);
        var viewOnly = logins.Count(item => item.ArchivedAt is null && item.Role == Role.View);
        var onTheirOwn = logins.Count(item => item.ArchivedAt is not null);
        var foldersInside = FoldersInside(folder) > 0;
        var kept = foldersInside ? "who has access, the folders inside it, fields and history" : "who has access, fields and history";
        if (archivable == 0 && viewOnly == 0)
        {
            var oneLogin = logins.Count == 1;
            return ((oneLogin ? "Its one login is" : $"Its {logins.Count} logins are")
                + " already archived, one at a time. Archiving the folder moves it to Archive with "
                + (oneLogin ? "it" : "them") + $", as it is: {kept}. Each keeps when and why it was archived.", false, true);
        }
        if (archivable == 0)
        {
            return ("You can only view the logins in use here, so the folder stays in use.", false, false);
        }
        var one = archivable == 1;
        var these = foldersInside
            ? (one ? "The one login in it and the folders inside it" : $"The {archivable} logins in it and the folders inside it")
            : (one ? "Its one login" : $"Its {archivable} logins");
        var text = these + (one ? " leaves" : " leave") + " your lists, search and quick search for everyone who has "
            + (one ? "it" : "them");
        text += viewOnly == 0
            ? $", and the folder moves to Archive as it is: {kept}. Unarchive folder brings it all back."
            : ". " + (viewOnly == 1 ? "One you can only view stays" : $"{viewOnly} you can only view stay")
                + " in use, so the folder stays in Folders, and the rest go to Archive.";
        if (onTheirOwn > 0)
        {
            text += onTheirOwn == 1
                ? " One already archived on its own stays as it is."
                : $" {onTheirOwn} already archived on their own stay as they are.";
        }
        return (text, true, true);
    }

    /// Archives a folder as a whole, and shows it under Archive. Returns why it couldn't be,
    /// or null.
    public async Task<string?> ArchiveFolderAsync(string folder, string reason)
    {
        if (source is not { } from)
        {
            return null;
        }
        try
        {
            var archived = await Task.Run(() => from.ArchiveFolder(folder, reason));
            if (source != from)
            {
                return null;
            }
            Settings.ShowsArchivedFolders = true;
            Reveal(folder);
            await ReloadAsync();
            Noted(archivedFolders.Contains(folder)
                ? $"Archived “{folder}” with {Logins(archived)}."
                : $"Archived {Logins(archived)} in “{folder}”; it stays in use for the logins you can only view.", secret: false);
            return null;
        }
        catch (Exception error)
        {
            return Describe(error);
        }
    }

    /// Brings an archived folder back, with the logins archived with it; those archived on
    /// their own stay archived.
    public async Task UnarchiveFolderAsync(string folder)
    {
        if (source is not { } from)
        {
            return;
        }
        try
        {
            var back = await Task.Run(() => from.UnarchiveFolder(folder));
            if (source != from)
            {
                return;
            }
            Reveal(folder);
            await ReloadAsync();
            Noted($"Unarchived “{folder}” with {Logins(back)}.", secret: false);
        }
        catch (Exception error)
        {
            Message = Describe(error);
        }
    }
}
