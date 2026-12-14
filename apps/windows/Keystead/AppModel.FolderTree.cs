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

    /// Levels shown that aren't folders: "Clients" when only "Clients / Acme" is one.
    public IReadOnlySet<string> FolderLevels
    {
        get
        {
            var names = folderList.Select(folder => folder.Name).ToHashSet();
            var levels = new HashSet<string>();
            foreach (var name in names)
            {
                for (var above = ParentFolder(name); above is not null; above = ParentFolder(above))
                {
                    if (!names.Contains(above))
                    {
                        levels.Add(above);
                    }
                }
            }
            return levels;
        }
    }

    /// The pane's folders, each after the one it's inside, those inside a closed one left out.
    private List<NavEntry> FolderEntries()
    {
        if (!restoredExpanded && folderList.Length > 0)
        {
            RestoreExpanded();
        }
        var names = folderList.Select(folder => folder.Name).ToHashSet();
        var all = names.Concat(FolderLevels).ToList();
        var inside = all.ToLookup(ParentFolder);
        var order = StringComparer.Create(CultureInfo.CurrentCulture, CompareOptions.IgnoreCase | CompareOptions.NumericOrdering);
        var entries = new List<NavEntry>();
        void Add(string? parent, int depth)
        {
            foreach (var name in inside[parent].OrderBy(LastPart, order))
            {
                var open = expandedFolders.Contains(name);
                NavFold? fold = null;
                if (inside.Contains(name))
                {
                    if (!folds.TryGetValue(name, out fold))
                    {
                        fold = folds[name] = new NavFold();
                    }
                    fold.Expanded = open;
                }
                entries.Add(new NavEntry(NavKind.Folder, LastPart(name), "", name, Depth: depth, Fold: fold,
                    IsLevel: !names.Contains(name)));
                if (fold is not null && open)
                {
                    Add(name, depth + 1);
                }
            }
        }
        Add(null, 0);
        return entries;
    }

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
        if (opened)
        {
            SaveExpanded();
        }
        return opened;
    }

    /// The folder or level a folder or level is inside, shown: Left on a closed one.
    public void ShowParentFolder(string name)
    {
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

    /// Whether a pane entry takes logins dropped on it: a folder you can do more in than
    /// view that some aren't in already, or No folder for those in one. Not a level, which
    /// is no folder.
    public bool TakesLogins(NavEntry entry, IReadOnlyCollection<string> ids)
    {
        var moving = ids.Select(Find).OfType<ItemSummary>().Where(CanMove).ToList();
        return moving.Count > 0 && entry switch
        {
            { Kind: NavKind.Folder, IsLevel: false, Folder: { } folder } =>
                folderList.Any(each => each.Name == folder && each.Role != Role.View) && moving.Any(item => item.Folder != folder),
            { Kind: NavKind.NoFolder } => moving.Any(item => item.Folder is not null),
            _ => false,
        };
    }

    /// Forgotten on locking, and read again after unlocking: names are known only then.
    private void ForgetFolderTree()
    {
        expandedFolders.Clear();
        folds.Clear();
        restoredExpanded = false;
    }
}
