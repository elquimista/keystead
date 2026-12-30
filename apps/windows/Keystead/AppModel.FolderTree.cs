using System.Globalization;
using Keystead.Core;

namespace Keystead;

/// Folders inside folders, as the Mac's sidebar shows them: "Production / Staging" inside
/// Production, each level in the navigation pane with its chevron. They start closed, as
/// Finder's and File Explorer's do, so a new team's or an import's many folders don't fill
/// the pane; those you open stay open after locking and restarting, kept by folder ID, never
/// by name, as names are encrypted. Showing a folder opens the folders above it. A level an
/// older import left without a folder of its own ("Clients" above "Clients / Acme") still
/// shows and opens, with New folder inside….
internal sealed partial class AppModel
{
    public const string FolderSeparator = " / ";

    /// The folders and levels shown open, by name.
    private readonly HashSet<string> expandedFolders = [];
    /// Each folder's fold, by name: the same object each time the pane is built.
    private readonly Dictionary<string, NavFold> folds = [];
    /// Whether those kept open were read once the folders' names were known; until then,
    /// nothing is saved, which would forget them.
    private bool restoredExpanded;

    /// The folder a folder or level is inside, or null at the top.
    public static string? ParentFolder(string name)
    {
        var at = name.LastIndexOf(FolderSeparator, StringComparison.Ordinal);
        return at < 0 ? null : name[..at];
    }

    /// The last part of a folder's name: "Staging" for "Production / Staging".
    public static string LastPart(string name)
    {
        var at = name.LastIndexOf(FolderSeparator, StringComparison.Ordinal);
        return at < 0 ? name : name[(at + FolderSeparator.Length)..];
    }

    /// Levels shown that aren't folders: "Clients" when only "Clients / Acme" is one; among
    /// archived folders, only those inside one.
    private static HashSet<string> Levels(HashSet<string> names, Func<string, string?> parentOf)
    {
        var levels = new HashSet<string>();
        foreach (var name in names)
        {
            for (var above = parentOf(name); above is not null && !names.Contains(above); above = parentOf(above))
            {
                levels.Add(above);
            }
        }
        return levels;
    }

    /// The pane's folders in use, each after the one it's inside, those inside a closed one
    /// left out.
    private List<NavEntry> FolderEntries()
    {
        if (!restoredExpanded && folderList.Length > 0)
        {
            RestoreExpanded();
        }
        var names = folderList.Select(folder => folder.Name).Where(name => ArchivedFolderContaining(name) is null).ToHashSet();
        var entries = new List<NavEntry>();
        AddTree(entries, names, ParentFolder, depth: 0, archived: false);
        return entries;
    }

    /// The archived folders, under Archive: each with the folders inside it, named from it,
    /// "Old Agency" for "Clients / Old Agency".
    private List<NavEntry> ArchivedEntries()
    {
        var roots = ArchivedRoots.ToHashSet();
        var names = folderList.Select(folder => folder.Name).Where(name => ArchivedFolderContaining(name) is not null).ToHashSet();
        var entries = new List<NavEntry>();
        AddTree(entries, names, name => roots.Contains(name) ? null : ParentFolder(name), depth: 1, archived: true);
        return entries;
    }

    private void AddTree(List<NavEntry> entries, HashSet<string> names, Func<string, string?> parentOf, int depth, bool archived)
    {
        var all = names.Concat(Levels(names, parentOf)).ToList();
        var inside = all.ToLookup(parentOf);
        var order = StringComparer.Create(CultureInfo.CurrentCulture, CompareOptions.IgnoreCase | CompareOptions.NumericOrdering);
        void Add(string? parent, int level)
        {
            foreach (var name in inside[parent].OrderBy(LastPart, order))
            {
                var open = expandedFolders.Contains(name);
                NavFold? fold = null;
                if (inside.Contains(name))
                {
                    fold = Fold(name);
                    fold.Expanded = open;
                }
                entries.Add(new NavEntry(NavKind.Folder, LastPart(name), "\uE8B7", name, Depth: level, Fold: fold,
                    IsLevel: !names.Contains(name), Archived: archived, Moving: archived ? null : MovingRow(name)));
                if (fold is not null && open)
                {
                    Add(name, level + 1);
                }
            }
        }
        Add(null, depth);
    }

    private NavFold Fold(string name)
    {
        if (!folds.TryGetValue(name, out var fold))
        {
            fold = folds[name] = new NavFold();
        }
        return fold;
    }

    /// Archive's own fold, over the archived folders.
    private const string ArchiveFoldKey = "\u0001Archive";

    /// Opens or closes a folder or level in the pane, and remembers it. Closing the one that
    /// holds the folder shown shows it instead, as File Explorer does.
    public void SetFolderExpanded(string name, bool expanded)
    {
        if (expanded ? !expandedFolders.Add(name) : !expandedFolders.Remove(name))
        {
            return;
        }
        SaveExpanded();
        if (!expanded && section is { Kind: NavKind.Folder, Folder: { } shown }
            && shown.StartsWith(name + FolderSeparator, StringComparison.Ordinal)
            && Sections.FirstOrDefault(entry => entry.Kind == NavKind.Folder && entry.Folder == name) is { } closing)
        {
            Section = closing;
        }
        BuildSections();
    }

    /// Opens the levels a folder is inside, so its row shows. Returns whether any opened.
    private bool Reveal(string name)
    {
        var opened = false;
        for (var above = ParentFolder(name); above is not null; above = ParentFolder(above))
        {
            opened |= expandedFolders.Add(above);
        }
        if (ArchivedFolderContaining(name) is not null && !Settings.ShowsArchivedFolders)
        {
            Settings.ShowsArchivedFolders = true;
            opened = true;
        }
        if (opened)
        {
            SaveExpanded();
        }
        return opened;
    }

    /// The folder or level a folder or level is inside, shown: Left on a closed one.
    public void ShowParentFolder(string name)
    {
        if (ArchivedRoots.Contains(name))
        {
            Section = Sections.FirstOrDefault(entry => entry.Kind == NavKind.Archive) ?? Section;
            return;
        }
        if (ParentFolder(name) is { } parent
            && Sections.FirstOrDefault(entry => entry.Kind == NavKind.Folder && entry.Folder == parent) is { } entry)
        {
            Section = entry;
        }
    }

    /// How an open row is kept: "<folder ID>#<depth>", the ID of the folder itself or, for a
    /// level, of a folder inside it. Either follows renames, since IDs don't change.
    private string? ExpandedKey(string name)
    {
        var depth = name.Split(FolderSeparator).Length;
        var id = folderList.FirstOrDefault(folder => folder.Name == name)?.Id
            ?? folderList.Where(folder => folder.Name.StartsWith(name + FolderSeparator, StringComparison.Ordinal))
                .Select(folder => folder.Id).Order(StringComparer.Ordinal).FirstOrDefault();
        return id is null ? null : $"{id}#{depth}";
    }

    private void SaveExpanded()
    {
        if (restoredExpanded)
        {
            Settings.ExpandedFolders = [.. expandedFolders.Select(ExpandedKey).OfType<string>().Order(StringComparer.Ordinal)];
        }
    }

    /// Opens the rows kept open, once the folders' names are known after unlocking.
    private void RestoreExpanded()
    {
        restoredExpanded = true;
        var names = folderList.ToDictionary(folder => folder.Id, folder => folder.Name);
        foreach (var kept in Settings.ExpandedFolders)
        {
            var parts = kept.Split('#', 2);
            if (!names.TryGetValue(parts[0], out var name))
            {
                continue;
            }
            var path = name.Split(FolderSeparator);
            var depth = parts.Length == 2 && int.TryParse(parts[1], CultureInfo.InvariantCulture, out var keptDepth)
                ? keptDepth
                : path.Length;
            if (depth >= 1 && depth <= path.Length)
            {
                expandedFolders.Add(string.Join(FolderSeparator, path[..depth]));
            }
        }
        // Those opened before now, such as to show a folder, are kept too.
        SaveExpanded();
    }

    // MARK: Several folders at once

    /// Folders selected together in the pane, by name, as Mail's mailboxes: two or more, or
    /// none. The list then shows their logins together.
    private IReadOnlyList<string> severalFolders = [];

    public IReadOnlyList<string> SeveralFolders => severalFolders;

    /// Shows the entries picked in the pane: several folders together, or one place alone.
    /// Any other row goes alone, as in Mail; so does a level, which is no folder.
    public void ShowPlaces(IReadOnlyList<NavEntry> picked, NavEntry clicked)
    {
        var folders = picked.Where(entry => entry is { Kind: NavKind.Folder, IsLevel: false, Folder: not null }).ToList();
        if (folders.Count > 1 && folders.Count == picked.Count)
        {
            if (editor is not null)
            {
                AfterEditing(() => ShowPlaces(picked, clicked), () => Notify(nameof(Section)));
                return;
            }
            using (BatchChanges())
            {
                NoteSelectionLeft();
                severalFolders = [.. folders.Select(entry => entry.Folder!)];
                nonePicked = false;
                if (!folders.Contains(section!))
                {
                    Set(ref section, folders.Contains(clicked) ? clicked : folders[^1], nameof(Section));
                    PlaceChanged(section!);
                    Notify(nameof(IsAccountPage));
                }
                Refilter();
                Notify(nameof(SeveralFolders));
                Notify(nameof(Section));
            }
            return;
        }
        var alone = severalFolders.Count > 0 && Equals(section, clicked);
        if (severalFolders.Count > 0 && editor is null)
        {
            NoteSelectionLeft();
        }
        ForgetSeveralFolders();
        Section = clicked;
        // The same place, now on its own: listed again for it alone.
        if (alone)
        {
            nonePicked = false;
            Refilter();
        }
    }

    private void ForgetSeveralFolders()
    {
        if (severalFolders.Count > 0)
        {
            severalFolders = [];
            Notify(nameof(SeveralFolders));
        }
    }

    // MARK: Dragging logins onto folders

    /// What a drag from a login's row carries, by ID: the logins selected with it that can
    /// move, or it alone; none when it can't move.
    public IReadOnlyList<string> DraggedLogins(string id)
    {
        if (several.Any(row => row.Id == id))
        {
            return [.. several.Where(row => CanMove(row.Item)).Select(row => row.Id)];
        }
        return Find(id) is { } item && CanMove(item) ? [id] : [];
    }

    /// Resolves dragged login IDs once when a drag begins so hovering across folders in the
    /// navigation pane checks each drop target in O(1) without re-scanning logins.
    public IReadOnlyList<ItemSummary> MovableLogins(IReadOnlyCollection<string> ids)
    {
        var moving = new List<ItemSummary>(ids.Count);
        foreach (var id in ids)
        {
            if (Find(id) is { } item && CanMove(item))
            {
                moving.Add(item);
            }
        }
        return moving;
    }

    /// Whether a pane entry takes logins dropped on it: a folder you can do more in than
    /// view that some aren't in already, or No folder for those in one. Not a level, which
    /// is no folder.
    public bool TakesLogins(NavEntry entry, IReadOnlyCollection<string> ids) =>
        TakesMovableLogins(entry, MovableLogins(ids));

    public bool TakesMovableLogins(NavEntry entry, IReadOnlyList<ItemSummary> moving) =>
        moving.Count > 0 && entry switch
        {
            { Kind: NavKind.Folder, IsLevel: false, Archived: false, Folder: { } folder } =>
                !IsMoving(folder) && folderRoles.TryGetValue(folder, out var role) && role != Role.View
                && moving.Any(item => item.Folder != folder),
            { Kind: NavKind.NoFolder } => moving.Any(item => item.Folder is not null),
            _ => false,
        };

    // MARK: Dragging folders

    /// Whether a folder's row drags, to move it: one you manage, or a level, which becomes
    /// yours, as on the Mac; not one in Archive, nor one on its way or that holds one, until
    /// the server has it there.
    public bool CanDragFolder(NavEntry entry) =>
        entry is { Kind: NavKind.Folder, Archived: false, Folder: { } folder } && (entry.IsLevel || ManagesFolder(folder))
        && !IsMoving(folder) && !foldersMoving.Any(moving => IsInside(moving.ShownAs, folder));

    /// Whether a pane entry takes a folder dropped on it: a folder or level to go inside, not
    /// the folder itself or one inside it, nor the one it's in already, nor one in Archive or
    /// on its way itself;
    /// or the Folders heading, to go out to the top. A folder there with its name is found
    /// out when it's dropped.
    public bool TakesFolder(NavEntry entry, string folder) => entry switch
    {
        { Kind: NavKind.Folder, Archived: false, Folder: { } parent } =>
            !IsInside(parent, folder) && ParentFolder(folder) != parent && !IsMoving(parent),
        { HasAdd: true } => ParentFolder(folder) is not null,
        _ => false,
    };

    /// Forgotten on locking, and read again after unlocking: names are known only then.
    private void ForgetFolderTree()
    {
        expandedFolders.Clear();
        folds.Clear();
        restoredExpanded = false;
        // Those on their way get there, or not, on the server; unlocking shows which.
        foldersMoving = [];
        movingRows.Clear();
    }
}
