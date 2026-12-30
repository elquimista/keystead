using System.Collections.ObjectModel;
using System.Diagnostics;
using System.IO;
using System.Windows;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using System.Windows.Threading;
using Keystead.Core;

namespace Keystead;

/// The unlocked window: where you are in the navigation pane, the list it shows, the
/// selected login's details, and copying. Secrets are decrypted only when shown or copied,
/// and dropped when the login is left or Keystead locks.
internal sealed partial class AppModel
{
    private ILoginSource? source;
    private ItemSummary[] items = [];
    private Dictionary<string, ItemSummary> itemById = [];
    private Dictionary<string, List<(ItemSummary Item, string Label)>> linkingById = [];
    private HashSet<string> nonEmptyFolders = [];
    private FolderSummary[] folderList = [];
    private Dictionary<string, Role> folderRoles = [];
    private readonly SecureClipboard clipboard = new();
    /// Website icons by their id, while unlocked.
    private const int MaxCachedTileImages = 1024;
    private readonly Dictionary<string, Task<ImageSource?>> images = [];
    private readonly DispatcherTimer codeTimer = new() { Interval = TimeSpan.FromSeconds(1) };
    private readonly DispatcherTimer noticeTimer = new();
    private DetailRow? codeRow;
    private ulong codeLeft;
    private DateTime lastSynced = DateTime.MinValue;

    public ObservableCollection<NavEntry> Sections { get; } = [];
    public ObservableCollection<DetailRow> Details { get; } = [];
    public ObservableCollection<DetailRow> Sharing { get; } = [];
    /// The logins the selected one goes with, then those of yours that link to it.
    public ObservableCollection<RelatedRow> RelatedRows { get; } = [];

    private string relatedNote = "";
    public string RelatedNote
    {
        get => relatedNote;
        private set => Set(ref relatedNote, value);
    }

    private NavEntry? section;
    /// Where the navigation pane is.
    public NavEntry? Section
    {
        get => section;
        set
        {
            // Null when the list can't show the place, as for the account page.
            if (value is null or { IsHeader: true } or { Kind: NavKind.NewFolder } || Equals(section, value))
            {
                return;
            }
            // Leaving a login being edited: asked first if it has changes.
            if (editor is not null)
            {
                var place = value;
                AfterEditing(() => Section = place, () => Notify(nameof(Section)));
                return;
            }
            // Going to another place alone.
            using (BatchChanges())
            {
                NoteSelectionLeft();
                nonePicked = false;
                ForgetSeveralFolders();
                Set(ref section, value);
                PlaceChanged(value);
                Notify(nameof(IsAccountPage));
                Refilter();
            }
            NoteVisitSoon();
            if (IsDeletedPage)
            {
                _ = ReloadDeletedAsync();
            }
            else if (IsPeoplePage || IsGroupsPage)
            {
                // Groups name their people, and New group offers them: the team comes too.
                _ = ReloadPeopleAsync();
            }
            else if (IsHealthPage)
            {
                // Shown at once from the last check; a fresh one follows behind it. With none
                // yet, the list says it's checking, and only then are failures shown.
                _ = CheckHealthAsync(quietly: health is not null);
            }
        }
    }

    public bool IsAccountPage => section?.Kind == NavKind.Account;

    private bool navExpanded = true;
    /// The navigation pane shows its labels; collapsed, only its icons.
    public bool NavExpanded
    {
        get => navExpanded;
        set
        {
            Set(ref navExpanded, value);
            Notify(nameof(NavLabelVisibility));
            Notify(nameof(NavDividerVisibility));
        }
    }

    public Visibility NavLabelVisibility => navExpanded ? Visibility.Visible : Visibility.Collapsed;
    public Visibility NavDividerVisibility => navExpanded ? Visibility.Collapsed : Visibility.Visible;

    private string search = "";
    public string Search
    {
        get => search;
        set
        {
            var before = search;
            Set(ref search, value);
            nonePicked = false;
            PickedFound = null;
            Searched(before);
        }
    }

    private IReadOnlyList<LoginRow> rows = [];
    public IReadOnlyList<LoginRow> Rows
    {
        get => rows;
        private set
        {
            Set(ref rows, value);
            ShowListRows();
        }
    }

    /// What the list shows: the rows, after the people or groups a search found, each under a
    /// heading, and with Password health's ignored logins at the end after
    /// a row that folds them, left out while it's folded. One flat list rather than a group,
    /// which would have the window make every row, not only those in view: half a second to
    /// show 500 there.
    public IReadOnlyList<object> ListRows { get; private set; } = [];

    private void ShowListRows()
    {
        var ignored = rows.Where(row => row.IsIgnored).ToList();
        var shown = new List<object>(rows.Count + found.Count + 2);
        if (found.Count > 0)
        {
            // Few at most, so first: a long list of logins can't push them out of sight.
            shown.Add(new FoundHeading(found[0].Group is null ? "People" : "Groups"));
            shown.AddRange(found);
            if (rows.Count > 0)
            {
                shown.Add(new FoundHeading("Logins"));
            }
        }
        shown.AddRange(ignored.Count == 0 ? rows : rows.Where(row => !row.IsIgnored));
        if (ignored.Count > 0)
        {
            shown.Add(new IgnoredFold(ignored.Count));
            if (ShowsIgnoredHealth)
            {
                shown.AddRange(ignored);
            }
        }
        ListRows = shown;
        Notify(nameof(ListRows));
    }

    private LoginRow? selected;
    public LoginRow? Selected
    {
        get => selected;
        set
        {
            if (selected == value)
            {
                return;
            }
            // Another login clicked while one is edited: editing ends, or with changes, the
            // question comes up and the edited one stays selected until it's answered.
            if (editor is { } editing && value?.Id != editing.Item.Id)
            {
                if (editing.Changed || editing.Saving)
                {
                    // By id: saving reloads the list, with rows of its own.
                    var target = value?.Id;
                    AfterEditing(() => Selected = rows.FirstOrDefault(row => row.Id == target), () => Notify(nameof(Selected)));
                    // The list put its selection back once this click is done with.
                    System.Windows.Application.Current?.Dispatcher.BeginInvoke(() => Notify(nameof(Selected)));
                    return;
                }
                var wasNew = editing.IsNew;
                EndEditing();
                if (wasNew)
                {
                    // Once the list is done with this click: its row goes.
                    System.Windows.Application.Current?.Dispatcher.BeginInvoke(() =>
                    {
                        if (newRow is null)
                        {
                            Rows = rows.Where(row => row.Id != LoginEditor.NewLoginId).ToList();
                        }
                    });
                }
            }
            if (value is not null && ShowsLogins)
            {
                nonePicked = false;
                PickedFound = null;
            }
            pickedFirst = false;
            // The details first, so the window shows the new login with them.
            selected = value;
            ShowDetails();
            Notify(nameof(Selected));
            // A login shown is a step of back and forward's history.
            NoteVisitSoon();
        }
    }

    private string listTitle = "";
    public string ListTitle
    {
        get => listTitle;
        private set => Set(ref listTitle, value);
    }

    private bool listIsEmpty;
    /// Whether the list has no logins of its own, but for those folded under Ignored.
    public bool ListIsEmpty
    {
        get => listIsEmpty;
        private set => Set(ref listIsEmpty, value);
    }

    private string countText = "";
    public string CountText
    {
        get => countText;
        private set => Set(ref countText, value);
    }

    private string emptyText = "";
    /// What the list says when it's empty.
    /// The empty list's icon, its line on what goes there, and its way on.
    public string EmptyGlyph { get; private set; } = "";
    /// Password health's first check still running: a ring in place of the icon.
    public bool EmptyBusy { get; private set; }
    public string EmptyHint { get; private set; } = "";
    public EmptyActions EmptyAction { get; private set; }

    public string EmptyText
    {
        get => emptyText;
        private set => Set(ref emptyText, value);
    }

    /// The selected login's folder, or whose it is, under its name.
    private string selectedPlace = "";
    public string SelectedPlace
    {
        get => selectedPlace;
        private set => Set(ref selectedPlace, value);
    }

    /// Why the selected login is archived, if it is.
    private string archivedNote = "";
    public string ArchivedNote
    {
        get => archivedNote;
        private set => Set(ref archivedNote, value);
    }

    /// What was just done, as copying, floating over the window's foot while it lasts; or why
    /// a shortcut had nothing to copy.
    private string notice = "";
    public string Notice
    {
        get => notice;
        private set => Set(ref notice, value);
    }

    public NoticeKind NoticeKind { get; private set; }

    /// Counts what was noted, so the same again, as a password copied twice, shows again.
    public int NoticeCount { get; private set; }

    private string syncStatus = "";
    public string SyncStatus
    {
        get => syncStatus;
        private set => Set(ref syncStatus, value);
    }

    // MARK: Loading

    /// Reads the logins and folders again from the local copy in one snapshot, keeping your
    /// place and selection, without contacting the server.
    /// `foldersMoved` follows folders renamed or moved before the pane is made anew, so it
    /// changes once.
    private async Task ReloadAsync(bool afterUnlock = false, Action? foldersMoved = null)
    {
        if (source is not { } from)
        {
            return;
        }
        FolderMoving[] moving;
        LocalSnapshot snapshot;
        LoginIndex newIndex;
        do
        {
            moving = foldersMoving;
            (snapshot, newIndex) = await Task.Run(() =>
            {
                var snap = from.LocalSnapshot();
                // Folders on their way stay shown where they're going.
                foreach (var each in moving.Where(each => each.IsShown))
                {
                    snap = snap with { Items = WithNames(snap.Items, each.Names), Folders = WithNames(snap.Folders, each.Names) };
                }
                return (snap, LoginIndex.Of(snap.Items));
            });
            if (source != from)
            {
                return;
            }
        }
        // One set off, or got there, as this was read: it would jump back.
        while (moving != foldersMoving);
        var newRoles = new Dictionary<string, Role>(snapshot.Folders.Length);
        foreach (var folder in snapshot.Folders)
        {
            newRoles[folder.Name] = folder.Role;
        }
        var kitChangeJustEnded = KitChangeEnded is null && snapshot.KitChangeEnded is not null;
        using (BatchChanges())
        {
#if DEBUG
            if (!isDemo)
#endif
            {
                Me = snapshot.Identity;
                KitDevices = snapshot.KitDevices;
                KitChange = snapshot.KitChange;
                KitChangeEnded = snapshot.KitChangeEnded;
                OwnerChange = snapshot.OwnerChangeNotice;
            }
            ownerName = snapshot.KnownUsers.FirstOrDefault(user => user.IsOwner)?.Name;
            ServerTakesAvatars = snapshot.Abilities.Avatars;
            abilities ??= ServerAbilities.From(snapshot.Abilities);
            archivedFolders = [.. snapshot.ArchivedFolders];
            Take(snapshot.Items, newIndex);
            folderList = snapshot.Folders;
            folderRoles = newRoles;
            groups = snapshot.Groups;
            SetToChange(snapshot.ToChange);
            peopleCount.Value = IsOwner ? snapshot.KnownUsers.Count(user => !user.Approved && !user.Removed) : 0;
            if (rowCache.Count > 0)
            {
                foreach (var oldId in rowCache.Keys.Where(id => !newIndex.ById.ContainsKey(id)).ToList())
                {
                    rowCache.Remove(oldId);
                }
            }
            if (images.Count > 0)
            {
                foreach (var oldImageId in images.Keys.Where(id => !newIndex.Images.Contains(id)).ToList())
                {
                    images.Remove(oldImageId);
                }
            }
            EditedLoginGone();
            foldersMoved?.Invoke();
            BuildSections();
            Refilter();
            // The selected login may be the same, its warning not.
            ShowWarning();
        }
        if (kitChangeJustEnded && IsAccountPage)
        {
            // The device it was started on may be gone from the list that shows.
            _ = LoadDevicesAsync();
        }
        // On unlock, wait until the window shows and the first sync runs so an unreachable
        // server never delays unlocking or contends for the vault lock with sync.
        if (!afterUnlock)
        {
            _ = CheckHealthAsync(quietly: !IsHealthPage);
        }
        // And whose pictures changed, read locally without contacting the server.
        _ = LoadPicturesAsync(snapshot.KnownUsers);
    }

    /// What's worked out from the logins for the lists and searching, off the window's thread.
    private sealed record LoginIndex(Dictionary<string, ItemSummary> ById, HashSet<string> NonEmptyFolders, HashSet<string> Images,
        Dictionary<string, List<(ItemSummary Item, string Label)>> Linking, SearchIndex Search)
    {
        public static LoginIndex Of(ItemSummary[] logins)
        {
            var byId = new Dictionary<string, ItemSummary>(logins.Length);
            var nonEmpty = new HashSet<string>();
            var activeImages = new HashSet<string>();
            var reverseLinks = new Dictionary<string, List<(ItemSummary Item, string Label)>>();
            foreach (var item in logins)
            {
                byId[item.Id] = item;
                if (item.TileImageId.Length > 0)
                {
                    activeImages.Add(item.TileImageId);
                }
                if (item.Folder is { } folder)
                {
                    for (string? current = folder; current is not null; current = ParentFolder(current))
                    {
                        if (!nonEmpty.Add(current))
                        {
                            break;
                        }
                    }
                }
                if (item.Related.Length > 0)
                {
                    HashSet<string>? seenTargets = null;
                    foreach (var link in item.Related)
                    {
                        if (link.Login == item.Id)
                        {
                            continue;
                        }
                        seenTargets ??= [];
                        if (!seenTargets.Add(link.Login))
                        {
                            continue;
                        }
                        if (!reverseLinks.TryGetValue(link.Login, out var list))
                        {
                            list = [];
                            reverseLinks[link.Login] = list;
                        }
                        list.Add((item, link.Label));
                    }
                }
            }
            foreach (var list in reverseLinks.Values)
            {
                list.Sort(static (a, b) =>
                {
                    var archivedOrder = (a.Item.ArchivedAt is null ? 0 : 1).CompareTo(b.Item.ArchivedAt is null ? 0 : 1);
                    return archivedOrder != 0
                        ? archivedOrder
                        : StringComparer.CurrentCultureIgnoreCase.Compare(a.Item.Name, b.Item.Name);
                });
            }
            return new(byId, nonEmpty, activeImages, reverseLinks, new SearchIndex(logins, withArchived: true));
        }
    }

    private void Take(ItemSummary[] logins, LoginIndex index)
    {
        items = logins;
        itemById = index.ById;
        nonEmptyFolders = index.NonEmptyFolders;
        linkingById = index.Linking;
        allSearchIndex = index.Search;
        ItemsRevision++;
    }

    private void BuildSections()
    {
        // The folder shown stays shown, opening those it's inside if need be. The folders come
        // first here: listing them reads which were kept open, archived ones too.
        if (section is { Kind: NavKind.Folder, Folder: { } shownFolder })
        {
            Reveal(shownFolder);
        }
        var folderEntries = FolderEntries();
        // The Mac's rows, in its order: always all of them, empty or not, so none moves; an
        // empty one says so in its list.
        var entries = new List<NavEntry>
        {
            new(NavKind.AllLogins, "All logins", "\uE8FD"),
            new(NavKind.SharedWithMe, "Shared with me", "\uE716"),
            // With how many logins need something done.
            new(NavKind.ToChange, "To change", "\uE7BA", Count: toChangeCount),
            new(NavKind.RecentlyDeleted, "Recently deleted", "\uE74D"),
        };
        // With the archived folders under it, as Mail nests mailboxes.
        var archivedEntries = ArchivedEntries();
        NavFold? archiveFold = null;
        if (archivedEntries.Count > 0)
        {
            archiveFold = Fold(ArchiveFoldKey);
            archiveFold.Expanded = Settings.ShowsArchivedFolders;
        }
        entries.Add(new(NavKind.Archive, "Archive", "\uE7B8", Fold: archiveFold));
        if (archiveFold is { Expanded: true })
        {
            entries.AddRange(archivedEntries);
        }
        entries.Add(new(NavKind.Health, "Password health", "\uE95E", Count: healthCount));
        // With New folder's + beside it.
        entries.Add(new(NavKind.Header, "Folders", ""));
        entries.AddRange(folderEntries);
        entries.Add(new(NavKind.NoFolder, "No folder", "\uE8B7"));
        // The team, under its heading, as the Mac's sidebar ends.
        entries.Add(new(NavKind.Header, "Team", ""));
        entries.Add(new(NavKind.People, "People", "\uE716", Count: peopleCount));
        entries.Add(new(NavKind.Groups, "Groups", "\uE902"));

        var place = section;
        ShowSections(entries);
        // Several folders stay selected together while two or more are still shown.
        var stillShown = severalFolders.Where(name => entries.Any(entry => entry is { Kind: NavKind.Folder, IsLevel: false } && entry.Folder == name)).ToList();
        if (stillShown.Count != severalFolders.Count)
        {
            severalFolders = stillShown.Count > 1 ? stillShown : [];
            Notify(nameof(SeveralFolders));
        }
        // The same place if it's still there, as the same entry or, for a folder that gained or
        // lost folders inside it, the one with its name; the account page isn't in this list.
        section = place is { Kind: NavKind.Account } ? place
            : place is null ? entries[0]
            : entries.FirstOrDefault(entry => entry == place)
                ?? entries.FirstOrDefault(entry => !entry.IsHeader && entry.Kind == place.Kind && entry.Folder == place.Folder)
                ?? entries[0];
        Notify(nameof(Section));
        Notify(nameof(IsAccountPage));
    }

    /// Changes only the rows between those that stay at either end: a folder opening adds its
    /// own, and the rest keep the pointer's highlight and their tooltip as they move.
    private void ShowSections(List<NavEntry> entries)
    {
        ChangingSections = true;
        var fewer = Math.Min(entries.Count, Sections.Count);
        var before = 0;
        while (before < fewer && entries[before] == Sections[before])
        {
            before++;
        }
        var after = 0;
        while (after < fewer - before && entries[^(after + 1)] == Sections[^(after + 1)])
        {
            after++;
        }
        while (Sections.Count > before + after)
        {
            Sections.RemoveAt(Sections.Count - after - 1);
        }
        for (var index = before; index < entries.Count - after; index++)
        {
            Sections.Insert(index, entries[index]);
        }
        ChangingSections = false;
    }

    /// While rows come and go, which the pane's list tells as its selection changing: nobody
    /// picked another place, and the one shown is selected again once they're all there.
    public bool ChangingSections { get; private set; }

    /// Shows the logins in the current place that match the search, keeping the selected
    /// one if it's still there, else selecting the first.
    private void Refilter()
    {
        using var _ = BatchChanges();
        var kind = section?.Kind ?? NavKind.AllLogins;
        var words = Words(search);
        var selectedFolders = kind == NavKind.Folder && severalFolders.Count > 1 ? severalFolders.ToHashSet() : null;
        IEnumerable<ItemSummary> shown = selectedFolders is not null
            ? items.Where(item => item.Folder is { } folder
                && selectedFolders.Contains(folder) && (item.ArchivedAt is null || ArchivedFolderContaining(folder) is not null))
            // A search of the Archive finds those in the folders under it too.
            : kind == NavKind.Archive && words.Length > 0 ? items.Where(item => item.ArchivedAt is not null)
            : items.Where(item => Lists(item, section));
        FindTeam();
        // Found as quick search finds them, and in its order while something's typed: every
        // word as typed, or letters spread out, the best first.
        Dictionary<string, (int Tier, int Score, int Rank)>? places = null;
        if (words.Length > 0)
        {
            var hits = EnsureSearchIndex().Hits(search, includeArchived: true);
            places = new Dictionary<string, (int Tier, int Score, int Rank)>(hits.Count);
            foreach (var hit in hits)
            {
                places[hit.Item.Id] = (hit.Tier, hit.Score, hit.Rank);
            }
        }
        // The login being edited stays, whatever's searched, after those found; a new one, at
        // the top.
        (int Tier, int Score, int Rank) Place(ItemSummary item) =>
            places is null ? default : places.TryGetValue(item.Id, out var place) ? place : (4, 0, 0);
        var editing = editor?.Item.Id;
        var asked = editing ?? selectAfterReload;
        selectAfterReload = null;
        // In another place than before, or one whose logins have only now come.
        var place = PlaceKey();
        var arrived = place != listedPlace || (selected is null && several.Count == 0 && !nonePicked && words.Length == 0);
        if (place != listedPlace)
        {
            NoteSelectionLeft();
        }
        listedPlace = place;
        var severalIds = several.Select(row => row.Id).ToHashSet();
        // On Password health, logins whose every problem you ignore go at the end, in their
        // folded group, as the Mac keeps them.
        bool Ignored(ItemSummary item) => kind == NavKind.Health
            && healthByItem.TryGetValue(item.Id, out var entry) && Unignored(entry).Length == 0;
        var newRows = shown
            .Where(item => item.Id == editing || places is null || places.ContainsKey(item.Id))
            .OrderBy(Ignored)
            .ThenBy(Place)
            .ThenBy(item => item.Name, StringComparer.CurrentCultureIgnoreCase)
            .ThenBy(item => item.Username, StringComparer.CurrentCultureIgnoreCase)
            .Select(Row)
            .ToList();
        foreach (var row in newRows)
        {
            ShowRowFor(row, kind);
        }
        if (newRow is not null)
        {
            newRows.Insert(0, newRow);
        }
        Rows = newRows;
        // A folder by its whole name, as two inside different ones may share the last part.
        ListTitle = severalFolders.Count > 1 ? $"{severalFolders.Count} folders" : section?.Folder ?? section?.Title ?? "All logins";
        // The logins in the list itself, outside Ignored.
        var count = newRows.Count(row => !row.IsIgnored) - (newRow is null ? 0 : 1);
        ListIsEmpty = count == 0 && newRow is null && found.Count == 0;
        // Password health has no count until its first check is done.
        CountText = kind == NavKind.Health && health is null ? ""
            : count == 1 ? "1 login" : $"{count:N0} logins";
        var (empty, about) = HealthTexts(kind);
        EmptyText = words.Length > 0 ? searchStart?.Place.Kind switch
            {
                NavKind.People => $"No logins or people match “{search.Trim()}”",
                NavKind.Groups => $"No logins or groups match “{search.Trim()}”",
                _ => ListsArchived ? $"No archived logins match “{search.Trim()}”" : $"No logins match “{search.Trim()}”",
            }
            : kind == NavKind.Archive ? "No archived logins"
            : empty.Length > 0 ? empty
            : "No logins here yet";
        // With an icon, a line on what goes here, and a way on, as Windows 11's own apps show
        // an empty list.
        var addsHere = kind is NavKind.AllLogins or NavKind.NoFolder
            || (kind == NavKind.Folder && section is { Archived: false, IsLevel: false, Folder: { } here } && severalFolders.Count < 2
                && folderRoles.TryGetValue(here, out var hereRole) && hereRole != Role.View);
        (EmptyGlyph, EmptyHint, EmptyAction) = words.Length > 0
            ? ("\uE721", "Check the spelling, or try fewer letters.", ListsArchived ? EmptyActions.SearchAll : EmptyActions.ClearSearch)
            : kind == NavKind.Archive ? ("\uE7B8", "Logins whose accounts are no longer in use go here, out of your lists.", EmptyActions.None)
            : empty.Length > 0 ? (kind == NavKind.Health && health is null ? "\uE7BA" : "\uE73E", "", EmptyActions.None)
            : kind == NavKind.SharedWithMe ? ("\uE716", "Logins people share with you one by one show up here.", EmptyActions.None)
            // With no logins at all, how to add the first says more.
            : kind == NavKind.NoFolder && items.Length > 0
                ? ("\uE8B7", "Logins you add outside folders show up here, yours alone until you share one.", EmptyActions.NewLogin)
            : kind == NavKind.Folder ? ("\uE8B7", addsHere ? "Add a login here, or drag logins onto the folder." : "", addsHere ? EmptyActions.NewLogin : EmptyActions.None)
            : ("\uE8D7", addsHere ? "Add your first, or import them from a KeePass file on your account page." : "",
                addsHere ? EmptyActions.NewLogin : EmptyActions.None);
        EmptyBusy = words.Length == 0 && kind == NavKind.Health && health is null && !healthFailed;
        Notify(nameof(EmptyGlyph));
        ListAbout = ListIsEmpty ? "" : about;
        // Several selected stay selected, those still listed, unless a login is edited.
        var still = editing is null && severalIds.Count > 1 ? newRows.Where(row => severalIds.Contains(row.Id)).ToList() : [];
        LoginRow? Listed(string? id) => id is null ? null : newRows.FirstOrDefault(row => row.Id == id);
        // Arriving in a place, the login you had stays selected if it's listed there; otherwise
        // what that place last had selected comes back, as on the Mac. Not among a search's
        // results, and always on going back from one, or on unlocking.
        if (arrived && editing is null && place is not null && Listed(asked) is null
            && !(switchingForSearch && kind == NavKind.AllLogins)
            && (switchingForSearch || returningToPlace || pickedFirst || (still.Count == 0 && Listed(selected?.Id) is null))
            && keptSelections.TryGetValue(place, out var last))
        {
            var back = newRows.Where(row => last.Logins.Contains(row.Id)).ToList();
            var none = last.Logins.Count == 0 && words.Length == 0;
            if (back.Count > 0 || none)
            {
                keptSelections.Remove(place);
                nonePicked = none;
                ShowSeveral(back);
                pickedFirst = last.First;
                return;
            }
        }
        // The list has its own from here on, noted when it's left.
        if (place is not null && newRows.Count > 0 && words.Length == 0)
        {
            keptSelections.Remove(place);
        }
        if (still.Count > 1)
        {
            ShowSeveral(still);
            return;
        }
        if (several.Count > 0)
        {
            Several = [];
        }
        var wasFirst = pickedFirst && asked is null;
        var kept = Listed(still.FirstOrDefault()?.Id ?? asked ?? selected?.Id);
        Selected = kept ?? (nonePicked && ShowsLogins ? null : newRows.FirstOrDefault());
        // Otherwise the first, until you pick one.
        pickedFirst = kept is null || wasFirst;
    }

    /// Rows by login, kept while the login stays the same: a sync or a search then keeps the
    /// selected login's shown password and notes.
    private Dictionary<string, LoginRow> rowCache = [];

    /// A login's row, for its tile in quick search and the panel.
    public LoginRow RowFor(ItemSummary item) => Row(item);

    private LoginRow Row(ItemSummary item)
    {
        if (!rowCache.TryGetValue(item.Id, out var row) || !Same(row.Item, item))
        {
            row = new LoginRow(item, LoadImageAsync);
            rowCache[item.Id] = row;
        }
        return row;
    }

    private static bool Same(ItemSummary a, ItemSummary b) =>
        ReferenceEquals(a, b)
        || (a.Id == b.Id
            && a.Folder == b.Folder
            && a.Name == b.Name
            && a.Username == b.Username
            && a.Url == b.Url
            && a.Owner == b.Owner
            && a.SharedWithMe == b.SharedWithMe
            && a.Role == b.Role
            && a.HasOneTimeCode == b.HasOneTimeCode
            && a.Description == b.Description
            && a.PasswordLabel == b.PasswordLabel
            && a.TileColor == b.TileColor
            && a.TileIcon == b.TileIcon
            && a.TileImageId == b.TileImageId
            && a.SignIn == b.SignIn
            && a.SignInName == b.SignInName
            && a.SignInLogin == b.SignInLogin
            && a.ArchivedAt == b.ArchivedAt
            && a.ArchiveReason == b.ArchiveReason
            && a.ArchivedWith == b.ArchivedWith
            && a.SharedWith.AsSpan().SequenceEqual(b.SharedWith)
            && a.SharedWithGroups.AsSpan().SequenceEqual(b.SharedWithGroups)
            && a.Fields.AsSpan().SequenceEqual(b.Fields)
            && a.ShownFields.AsSpan().SequenceEqual(b.ShownFields)
            && a.Related.AsSpan().SequenceEqual(b.Related));

    private Task<ImageSource?> LoadImageAsync(LoginRow row)
    {
        var id = row.Item.TileImageId;
        if (!images.TryGetValue(id, out var loading))
        {
            if (images.Count >= MaxCachedTileImages)
            {
                images.Clear();
            }
            loading = LoadImageAsync(row.Id);
            images[id] = loading;
        }
        return loading;
    }

    private async Task<ImageSource?> LoadImageAsync(string itemId)
    {
        if (source is not { } from)
        {
            return null;
        }
        try
        {
            return await Task.Run(() =>
            {
                var png = from.TileImage(itemId);
                if (png.Length == 0)
                {
                    return null;
                }
                using var stream = new MemoryStream(png, writable: false);
                var image = new BitmapImage();
                image.BeginInit();
                image.CacheOption = BitmapCacheOption.OnLoad;
                image.StreamSource = stream;
                image.EndInit();
                image.Freeze();
                return (ImageSource?)image;
            });
        }
        catch (Exception)
        {
            // Drawn as its letter instead.
            return null;
        }
    }

    // MARK: The selected login

    private void ShowDetails()
    {
        codeTimer.Stop();
        codeRow = null;
        Details.Clear();
        Sharing.Clear();
        RelatedRows.Clear();
        RelatedNote = "";
        SelectedPlace = "";
        ArchivedNote = "";
        ShowWarning();
        if (selected?.Item is not { } item)
        {
            return;
        }

        void Add(ObservableCollection<DetailRow> list, DetailRow row)
        {
            row.ShowsDivider = list.Count > 0;
            list.Add(row);
        }

        if (item.SignIn.Length > 0)
        {
            Add(Details, new(DetailKind.SignIn, "Signs in with", item.SignInName));
            if (item.SignInLogin.Length > 0)
            {
                var linked = Find(item.SignInLogin);
                Add(Details, new(DetailKind.Linked, item.SignIn == "email" ? "Mailbox login" : $"{item.SignInName} login",
                    linked?.Name ?? "A login you can't open") { LinkedLogin = linked?.Id });
            }
            if (item.Username.Length > 0)
            {
                Add(Details, new(DetailKind.Username, item.SignIn == "email" ? "Email" : "Account", item.Username) { CanCopy = true });
            }
        }
        else
        {
            if (item.Username.Length > 0)
            {
                Add(Details, new(DetailKind.Username, "Username", item.Username) { CanCopy = true });
            }
            Add(Details, new(DetailKind.Password, PasswordWord(item, capital: true), "", secret: true) { CanCopy = true, IsMono = true });
        }
        if (item.HasOneTimeCode)
        {
            codeRow = new(DetailKind.OneTimeCode, "One-time code", "") { CanCopy = true, IsMono = true };
            Add(Details, codeRow);
            _ = RefreshCodeAsync();
        }
        if (item.Url.Length > 0)
        {
            Add(Details, new(DetailKind.Website, "Website", item.Url) { CanCopy = true, CanOpen = WebsiteUri(item.Url) is not null });
        }
        // Each hidden like the password, in its typewriter font when shown, as on the Mac, or
        // shown as the username is.
        foreach (var field in item.Fields)
        {
            Add(Details, item.ShownField(field) is { } value
                ? new(DetailKind.Field, field, value) { FieldName = field, CanCopy = true }
                : new(DetailKind.Field, field, "", secret: true) { FieldName = field, CanCopy = true, IsMono = true });
        }
        if (item.Description.Length > 0)
        {
            Add(Details, new(DetailKind.Description, "Description", item.Description) { IsMultiline = true });
        }
        Add(Details, new(DetailKind.Notes, "Notes", "", secret: true) { IsMultiline = true });

        // What it goes with, then what of yours links to it: what depends on it, such as
        // the logins whose phone number is on this account, to think of before closing it.
        HashSet<string>? outgoing = null;
        foreach (var link in item.Related)
        {
            outgoing ??= [];
            outgoing.Add(link.Login);
            var target = Find(link.Login);
            RelatedRows.Add(new RelatedRow(link.Login, link.Label, target, target is null ? null : Row(target)));
        }
        var linkingCount = 0;
        if (linkingById.TryGetValue(item.Id, out var candidates))
        {
            foreach (var (other, label) in candidates)
            {
                if (outgoing?.Contains(other.Id) == true)
                {
                    continue;
                }
                linkingCount++;
                RelatedRows.Add(new RelatedRow(other.Id, label, other, Row(other)));
            }
        }
        RelatedNote = item.Related.Length == 0
            ? "Logins of yours that link to this one: think of them before closing it. Others may link to it too."
            : linkingCount == 0 ? "Logins this one goes with. Click one to show it."
            : "Logins this one goes with, then logins of yours that link to it.";

        // Where it lives and who has it, as the Mac says. One shared with you may sit in a
        // folder of theirs you can't see.
        if (item.Folder is not null || !item.SharedWithMe)
        {
            Add(Sharing, new(DetailKind.Folder, "Folder", item.Folder ?? "None")
            {
                ValueGlyph = item.Folder is null ? "" : "\uE8B7",
                GoesToFolder = item.Folder is not null,
            });
        }
        if (item.Owner is { } owner)
        {
            Add(Sharing, new(DetailKind.Owner, "Owner", owner));
        }
        var with = item.SharedWith.Concat(item.SharedWithGroups.Select(group => $"{group} (group)")).ToList();
        if (item.Folder is null && item.Owner is null && !item.SharedWithMe)
        {
            Add(Sharing, new(DetailKind.SharedWith, "Shared with", with.Count == 0 ? "No one yet" : string.Join(", ", with)) { IsMultiline = true });
        }
        else if (with.Count > 0)
        {
            Add(Sharing, new(DetailKind.SharedWith, "Also shared with", string.Join(", ", with)) { IsMultiline = true });
        }
        if (item.Role != Role.Manage)
        {
            Add(Sharing, new(DetailKind.SharedWith, "Your access", item.Role == Role.View ? "Can view" : "Can edit"));
        }

        SelectedPlace = item.Folder ?? (item.Owner is { } whose ? $"Shared with you by {whose}" : "Yours alone, in no folder");
        if (item.ArchivedAt is { } at)
        {
            var when = DateTimeOffset.FromUnixTimeSeconds(at).LocalDateTime.ToString("d");
            ArchivedNote = item.ArchiveReason.Length > 0
                ? $"Archived on {when}: {item.ArchiveReason}"
                : $"Archived on {when}: its account is no longer in use.";
        }
    }

    /// Shows a secret row's value, decrypting it, or hides it again, forgetting it.
    public async Task RevealAsync(DetailRow row)
    {
        if (row.Shown)
        {
            row.Shown = false;
            row.Value = "";
            return;
        }
        if (selected is not { } login || source is not { } from)
        {
            return;
        }
        try
        {
            var value = row.Kind switch
            {
                DetailKind.Password => await Task.Run(() => from.Password(login.Id)),
                DetailKind.Field => await Task.Run(() => from.FieldValue(login.Id, row.FieldName!)),
                DetailKind.Notes => await Task.Run(() => from.Details(login.Id).Notes),
                _ => row.Value,
            };
            if (selected != login || !Details.Contains(row))
            {
                return;
            }
            row.Value = row.Kind == DetailKind.Notes && value.Length == 0 ? "No notes" : value;
            row.Shown = true;
        }
        catch (Exception error)
        {
            Message = Describe(error);
        }
    }

    private async Task RefreshCodeAsync()
    {
        if (selected is not { } login || source is not { } from || codeRow is not { } row)
        {
            return;
        }
        try
        {
            var code = await Task.Run(() => from.OneTimeCode(login.Id));
            if (codeRow != row)
            {
                return;
            }
            row.Value = code is null ? "" : Grouped(code.Code);
            codeLeft = code?.Remaining ?? 0;
            row.Note = code is null ? "" : $"{codeLeft} s";
            codeTimer.Start();
        }
        catch (Exception error)
        {
            Message = Describe(error);
        }
    }

    private void CodeTick()
    {
        if (codeRow is not { } row)
        {
            codeTimer.Stop();
            return;
        }
        if (codeLeft <= 1)
        {
            codeTimer.Stop();
            _ = RefreshCodeAsync();
            return;
        }
        codeLeft--;
        row.Note = $"{codeLeft} s";
    }

    /// "492 039", as authenticator apps show codes.
    private static string Grouped(string code) => code.Length switch
    {
        6 => $"{code[..3]} {code[3..]}",
        8 => $"{code[..4]} {code[4..]}",
        _ => code,
    };

    // MARK: Copying and opening

    /// Copies the selected login's password, cleared after 30 seconds. A login that signs in
    /// another way has none: its username, the address or account, is copied instead.
    public Task<string?> CopyPasswordAsync() => CopyAsync(DetailKind.Password);

    public Task<string?> CopyAsync(DetailRow row) => CopyAsync(row.Kind, row.FieldName);

    /// Copies what a shortcut asks for, of the selected login (see `CopyKeys`). Ctrl+Enter's
    /// is the field the search found it by.
    public Task<string?> CopyAsync(QuickCopy what)
    {
        if (what != QuickCopy.Field || selected is not { } login)
        {
            return CopyAsync(QuickCopies.Kind(what));
        }
        return new SearchHighlight(login.Item, Search).Field is { } field
            ? CopyAsync(DetailKind.Field, field)
            : Task.FromResult<string?>(Refused("Ctrl+Enter copies the field a search found a login by."));
    }

    /// Copies from the selected login; what went wrong, if something did.
    public async Task<string?> CopyAsync(DetailKind kind, string? field = null)
    {
        KeepSelected();
        return selected is { } login ? await CopyAsync(login.Item, kind, field)
            : Refused(HasSeveral ? "Several logins are selected. Select one to copy from it." : "Select a login to copy from it.");
    }

    /// Copies from any login, as quick search and the notification-area panel do: the
    /// selected one's are copied the same way. Returns why nothing was copied, if so, also
    /// shown in the window; empty if a newer copy went ahead of it, or Keystead locked.
    public async Task<string?> CopyAsync(ItemSummary item, DetailKind kind, string? field = null)
    {
        if (source is not { } from)
        {
            return "";
        }
        var turn = clipboard.TakeTurn();
        copyAsked = turn;
        var copying = CopyAsync(item, kind, field, from, turn);
        // A password can have to wait, as while a change is being saved: it's not there to paste
        // yet, so the window doesn't leave the last copy's notice up meanwhile.
        if (await Task.WhenAny(copying, Task.Delay(TimeSpan.FromMilliseconds(300))) != copying
            && copyAsked == turn && source == from)
        {
            Note($"Copying from {item.Name}…", NoticeKind.Busy, lasting: null);
        }
        return await copying;
    }

    /// The turn of the last copy asked for.
    private int copyAsked;
    /// What the window's message says about a copy that failed, gone once one succeeds.
    private string? copyProblem;

    private async Task<string?> CopyAsync(ItemSummary item, DetailKind kind, string? field, ILoginSource from, int turn)
    {
        // In place of the last copy's notice, which would say this one had worked.
        string Problem(string text)
        {
            if (copyAsked == turn)
            {
                Notice = "";
            }
            copyProblem = Message = text;
            return text;
        }
        // Copies it, then says so; or returns what kept it from being copied.
        async Task<string?> PutAsync(string text, string what, bool secret, string the = "the ")
        {
            if (source != from)
            {
                // Keystead locked while it was being decrypted.
                return "";
            }
            if (text.Length == 0)
            {
                return Refused($"{item.Name} has no {what}.");
            }
            if (await (secret ? clipboard.CopyAsync(text, turn) : clipboard.CopyPlainAsync(text, turn)) is { } problem)
            {
                return problem.Length == 0 ? "" : Problem(problem);
            }
            if (copyProblem is not null && Message == copyProblem)
            {
                Message = null;
            }
            copyProblem = null;
            Noted($"Copied {the}{what} for {item.Name}.", secret);
            Copied(item, what, secret);
            return null;
        }
        try
        {
            switch (kind)
            {
                case DetailKind.Password when item.SignIn.Length > 0:
                case DetailKind.Username:
                    return await PutAsync(item.Username, "username", secret: false);
                case DetailKind.Password:
                    return await PutAsync(await Task.Run(() => from.Password(item.Id)), PasswordWord(item), secret: true);
                case DetailKind.OneTimeCode:
                    return await Task.Run(() => from.OneTimeCode(item.Id)) is { } code
                        ? await PutAsync(code.Code, "one-time code", secret: true)
                        : Refused($"{item.Name} has no one-time codes.");
                case DetailKind.Website:
                    return await PutAsync(item.Url, "website", secret: false);
                case DetailKind.Field when field is not null && item.ShownField(field) is { } shown:
                    // Not secret: it stays, as a username does.
                    return await PutAsync(shown, field, secret: false, the: "");
                case DetailKind.Field when field is not null:
                    return await PutAsync(await Task.Run(() => from.FieldValue(item.Id, field)), field, secret: true, the: "");
            }
            return null;
        }
        catch (Exception error)
        {
            return source == from ? Problem(Describe(error)) : "";
        }
    }

    /// Says that a shortcut or a button had nothing to copy, where what's copied is said, so
    /// the last copy's notice doesn't stay and look like this one's.
    private string Refused(string text)
    {
        Note($"{text} Nothing was copied.", NoticeKind.Refusal, TimeSpan.FromSeconds(5));
        return text;
    }

    /// Opens the selected login's website in the default browser.
    public void OpenWebsite()
    {
        if (selected?.Item is not { } item)
        {
            return;
        }
        if (item.Url.Length == 0)
        {
            Note($"{item.Name} has no website.", NoticeKind.Refusal, TimeSpan.FromSeconds(5));
            return;
        }
        if (WebsiteUri(item.Url) is not { } uri)
        {
            Message = $"“{item.Url}” isn't a web address.";
            return;
        }
        try
        {
            Process.Start(new ProcessStartInfo(uri.AbsoluteUri) { UseShellExecute = true });
        }
        catch (Exception error)
        {
            Message = $"Couldn't open the website ({error.Message}).";
        }
    }

    /// The login's website as an http or https address, adding https:// when it has none.
    private static Uri? WebsiteUri(string url)
    {
        var trimmed = url.Trim();
        if (trimmed.Length == 0)
        {
            return null;
        }
        var full = trimmed.Contains("://") ? trimmed : "https://" + trimmed;
        return Uri.TryCreate(full, UriKind.Absolute, out var uri)
            && (uri.Scheme == Uri.UriSchemeHttps || uri.Scheme == Uri.UriSchemeHttp)
            ? uri
            : null;
    }

    /// What the login calls its password, such as "passcode".
    private static string PasswordWord(ItemSummary item, bool capital = false)
    {
        var word = item.PasswordLabel.Length > 0 ? item.PasswordLabel : "Password";
        return capital ? word : word.ToLower(System.Globalization.CultureInfo.CurrentCulture);
    }

#if DEBUG
    /// `--snapshot … notice=<text>`: what was just done, as after copying.
    public void ShowDemoNotice(string text) => Noted(text, secret: false);
#endif

    private void Noted(string text, bool secret)
    {
        Note(secret ? $"{text} It clears in 30 seconds." : text, NoticeKind.Done,
            secret ? SecureClipboard.ClearAfter : TimeSpan.FromSeconds(5));
    }

    /// Shows a notice for as long as it says, or until the next one.
    private void Note(string text, NoticeKind kind, TimeSpan? lasting)
    {
        noticeTimer.Stop();
        NoticeKind = kind;
        NoticeCount++;
        notice = text;
        Notify(nameof(Notice));
        if (lasting is { } time)
        {
            noticeTimer.Interval = time;
            noticeTimer.Start();
        }
    }

    // MARK: Opening and closing

    private void StartLogins(ILoginSource from)
    {
        source = from;
        codeTimer.Tick -= CodeTicked;
        codeTimer.Tick += CodeTicked;
        noticeTimer.Tick -= NoticeEnded;
        noticeTimer.Tick += NoticeEnded;
    }

    private void CodeTicked(object? sender, EventArgs e) => CodeTick();

    private void NoticeEnded(object? sender, EventArgs e)
    {
        noticeTimer.Stop();
        Notice = "";
        KitCopied = false;
    }

    /// Forgets every login, decrypted value and picture, and clears our copy from the
    /// clipboard: on locking.
    private void ForgetLogins()
    {
        using var _ = BatchChanges();
        // A login's unsaved changes go too, as on the Mac.
        EndEditing();
        abilities = null;
        abilitiesVerified = false;
        keepsDeleted = null;
        selectAfterReload = null;
        nonePicked = false;
        listedPlace = null;
        ForgetVisits();
        clipboard.ClearNow();
        ForgetCopied();
        source = null;
        items = [];
        itemById = [];
        linkingById = [];
        nonEmptyFolders = [];
        archivedFolders = [];
        allSearchIndex = null;
        ItemsRevision++;
        folderList = [];
        folderRoles = [];
        images.Clear();
        rowCache = [];
        Selected = null;
        Rows = [];
        Sections.Clear();
        section = null;
        search = "";
        ForgetSearchStart();
        Notify(nameof(Search));
        Notify(nameof(Section));
        Notice = "";
        SyncStatus = "";
        lastSynced = DateTime.MinValue;
        // The words don't stay on screen once Keystead locks.
        Kit = null;
        KitCopied = false;
        KitCopyProblem = null;
        ForgetAddingDevice();
        ForgetDeleted();
        ForgetHealth();
        ForgetSeveral();
        ForgetPeople();
        ForgetFolderTree();
        ForgetSeveralFolders();
        ForgetPictures();
        Devices = [];
        KitDevices = [];
    }

    /// Quitting ends the timer that clears a copied password, so it's cleared now.
    public void ClearClipboardBeforeQuitting() => clipboard.ClearBeforeQuitting();

    /// Syncs when the window comes back to the front, if it's been a minute.
    public async Task SyncIfStaleAsync()
    {
        if (Phase == Phase.Unlocked && DateTime.Now - lastSynced > TimeSpan.FromMinutes(1))
        {
            await SyncAsync();
        }
    }

    /// Ends the waiting for changes when the vault closes.
    private CancellationTokenSource? autoSync;

    /// Keeps this PC's copy fresh without a button, as the Mac does. With a server that can
    /// (0.31.0 and later), it waits on the server and syncs as soon as anything you can see
    /// changes, such as a login someone shares with you, and at least every 15 minutes, or
    /// every five while waiting fails. With an older one, every five minutes, or every minute
    /// while the owner has invites out, so whoever joins with one is approved soon after.
    private void StartAutoSync(Vault open)
    {
        StopAutoSync();
        autoSync = new CancellationTokenSource();
        _ = AutoSyncAsync(open, autoSync.Token);
    }

    private void StopAutoSync()
    {
        autoSync?.Cancel();
        autoSync?.Dispose();
        autoSync = null;
    }

    private async Task AutoSyncAsync(Vault open, CancellationToken stop)
    {
        bool Going() => !stop.IsCancellationRequested && vault == open;
        // Waits and syncs that failed in a row: each waits longer before the next try.
        var failures = 0;
        try
        {
            while (Going())
            {
                var outcome = await WaitForChangesAsync(open);
                if (!Going())
                {
                    return;
                }
                switch (outcome)
                {
                    case WaitOutcome.Changed:
                        // At most every two seconds, while someone saves a lot at once.
                        var since = DateTime.Now - lastSynced;
                        if (since < TimeSpan.FromSeconds(2))
                        {
                            await Task.Delay(TimeSpan.FromSeconds(2) - since, stop);
                        }
                        await SyncAsync();
                        failures = lastSyncFailed ? failures + 1 : 0;
                        break;
                    case WaitOutcome.Quiet:
                        failures = 0;
                        if (DateTime.Now - lastSynced >= TimeSpan.FromMinutes(15))
                        {
                            await SyncAsync();
                        }
                        break;
                    case WaitOutcome.Unsupported:
                        failures = 0;
                        var invited = IsOwner && invites.Length > 0;
                        await Task.Delay(TimeSpan.FromSeconds(invited ? 60 : 300), stop);
                        await SyncAsync();
                        break;
                    default:
                        failures++;
                        // Waits keep failing, as when a proxy cuts them short: sync as before.
                        if (DateTime.Now - lastSynced >= TimeSpan.FromMinutes(5))
                        {
                            await SyncAsync();
                        }
                        break;
                }
                if (failures > 0)
                {
                    // 5 seconds, then 10, 20 and so on, up to five minutes.
                    var seconds = Math.Min(5 << Math.Min(failures - 1, 6), 300);
                    await Task.Delay(TimeSpan.FromSeconds(seconds), stop);
                }
            }
        }
        catch (OperationCanceledException)
        {
            // Locked or signed out.
        }
    }

    /// Waits on the server, up to about a minute, for anything a sync would bring, away from
    /// the window. The wait holds none of the vault's keys or its lock, so locking meanwhile
    /// frees them at once. Null if the server couldn't be reached.
    private static async Task<WaitOutcome?> WaitForChangesAsync(Vault open)
    {
        try
        {
            return await Task.Run(() =>
            {
                using var wait = open.BeginWait();
                return wait.Wait();
            });
        }
        catch (Exception)
        {
            return null;
        }
    }

    /// Shows your account, fetching your devices.
    public void ShowAccount()
    {
        Section = new NavEntry(NavKind.Account, "Account", "\uE77B");
        _ = LoadDevicesAsync();
    }

#if DEBUG
    /// Opens the window on a vault `--synctest` made, as unlocking does, saving no settings.
    /// It closes the vault and the key with it.
    internal Task OpenForCheckAsync(Vault opened, SignInKey keySigner)
    {
        Settings.Saves = false;
        return OpenedAsync(opened, keySigner);
    }

    internal void CloseForCheck() => CloseVault();

    /// As after a sync.
    internal Task ReloadForCheckAsync() => ReloadAsync();

    /// Whether the list has a login, for `--synctest`.
    internal bool Lists(string itemId) => itemById.ContainsKey(itemId);

    /// Showing made-up logins, without a server or Windows Hello.
    private bool isDemo;

    /// Opens the window on made-up logins, without a server or Windows Hello.
    public async Task ShowDemoAsync()
    {
        isDemo = true;
        Settings.Saves = false;
        StartLogins(new DemoLogins());
        Me = DemoLogins.Me;
        await ReloadAsync();
        lastSynced = DateTime.Now;
        SyncStatus = $"Synced at {lastSynced:t}";
        // Back where it was when it locked, as unlocking brings you back.
        ReturnToPlace();
        Phase = Phase.Unlocked;
    }

    /// For `--measure`: how many logins there are, and the list's work for a keystroke, done
    /// again for what's typed now.
    public int ItemCount => items.Length;

    public void RefilterForMeasure() => Refilter();
#endif
}

/// What an empty list offers: nothing, clearing the search, taking it from archived logins to
/// All logins, or adding a login.
internal enum EmptyActions
{
    None,
    ClearSearch,
    SearchAll,
    NewLogin,
}

internal static class ShownFields
{
    /// The value of a login's custom field shown rather than hidden, by name; null for a
    /// hidden one.
    public static string? ShownField(this ItemSummary item, string name) =>
        item.ShownFields.FirstOrDefault(field => field.Name == name)?.Value;
}
