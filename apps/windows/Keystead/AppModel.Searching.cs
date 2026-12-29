using Keystead.Core;

namespace Keystead;

/// Searching from anywhere, as on the Mac: a search looks in All logins, wherever it's started,
/// and clearing it goes back there. Started in People or Groups, it finds those too, above the
/// logins. The Archive and Recently deleted search their own lists, whose logins All logins
/// doesn't have; both offer All logins when they find nothing.
internal sealed partial class AppModel
{
    /// Where a search that went to All logins was started: the place, or the folders selected
    /// together, and the login that was selected there.
    private sealed record SearchStart(NavEntry Place, IReadOnlyList<string> Folders, string? Login);

    private SearchStart? searchStart;
    /// The place is changing for a search, to All logins or back, not picked in the pane.
    private bool switchingForSearch;
    /// Another place was picked while searching: the search stays in it until it's cleared.
    private bool placePickedWhileSearching;

    /// The people, invites or groups found, above the logins; none unless the search started
    /// in People or Groups.
    private IReadOnlyList<FoundRow> found = [];
    public bool HasFound => found.Count > 0;

    private FoundRow? pickedFound;
    /// The one found that the arrow keys are on; Enter or a click opens it.
    public FoundRow? PickedFound
    {
        get => pickedFound;
        private set => Set(ref pickedFound, value);
    }

    /// Whether the place is the Archive or an archived folder, whose logins the others leave out.
    private bool ListsArchived => section is { Kind: NavKind.Archive } or { Archived: true };

    private static bool IsTyped(string text) => text.Trim().Length > 0;

    /// What the search box shows until something's typed.
    public string SearchHint => IsPeoplePage ? "Search logins and people"
        : IsGroupsPage ? "Search logins and groups"
        // Those in the folders under it too, more than its list counts.
        : section is { Kind: NavKind.Archive } ? "Search archived logins"
        : CountText.Length > 0 ? $"Search {CountText}" : "Search";

    /// What's typed in the search box changed from `before`.
    private void Searched(string before)
    {
        // A login being edited keeps its place, and the list with it.
        // The Archive searches its own logins, which All logins leaves out.
        if (editor is null && IsTyped(search) && !IsTyped(before) && !placePickedWhileSearching
            && section is { Kind: not NavKind.AllLogins } && !ListsArchived)
        {
            SearchFromHere();
        }
        else if (!IsTyped(search) && IsTyped(before))
        {
            GoBackAfterSearch();
        }
        else
        {
            Refilter();
        }
    }

    /// Takes the search to All logins, noting where it started.
    private void SearchFromHere()
    {
        if (section is not { } from || Sections.FirstOrDefault(entry => entry.Kind == NavKind.AllLogins) is not { } all)
        {
            return;
        }
        using var _ = BatchChanges();
        // Your account isn't a place to go back to: its page has no search box.
        searchStart = IsAccountPage ? null : new SearchStart(from, severalFolders, ShowsLogins ? selected?.Id : null);
        if (!ShowsLogins)
        {
            // The first login found, not the one last shown elsewhere.
            Several = [];
            Selected = null;
        }
        switchingForSearch = true;
        Section = all;
        switchingForSearch = false;
    }

    /// Back where a cleared search started, as it was, unless another place was picked since or
    /// a login is being edited.
    private void GoBackAfterSearch()
    {
        var start = searchStart;
        ForgetSearchStart();
        if (start is null || editor is not null || section is not { Kind: NavKind.AllLogins }
            || EntryFor(start.Place) is not { } place)
        {
            Refilter();
            return;
        }
        using var _ = BatchChanges();
        selectAfterReload = start.Login;
        switchingForSearch = true;
        List<NavEntry> folders = [.. Sections.Where(entry => entry is { Kind: NavKind.Folder, IsLevel: false, Folder: { } name }
            && start.Folders.Contains(name))];
        if (folders.Count > 1)
        {
            ShowPlaces(folders, folders.Contains(place) ? place : folders[^1]);
        }
        else
        {
            Section = place;
        }
        switchingForSearch = false;
    }

    /// A place's entry in the pane now: the same one or, for a folder that gained or lost
    /// folders inside it, the one with its name.
    private NavEntry? EntryFor(NavEntry place) =>
        Sections.FirstOrDefault(entry => entry == place)
            ?? Sections.FirstOrDefault(entry => !entry.IsHeader && entry.Kind == place.Kind && entry.Folder == place.Folder);

    private void ForgetSearchStart()
    {
        searchStart = null;
        placePickedWhileSearching = false;
        found = [];
        PickedFound = null;
    }

    /// The place changed to `place`. Picked in the pane while searching, it keeps the search;
    /// People and Groups, which list everyone, end it.
    private void PlaceChanged(NavEntry place)
    {
        PickedFound = null;
        if (switchingForSearch)
        {
            return;
        }
        ForgetSearchStart();
        if (!IsTyped(search))
        {
            return;
        }
        if (place.Kind is NavKind.People or NavKind.Groups)
        {
            search = "";
            Notify(nameof(Search));
            return;
        }
        placePickedWhileSearching = true;
    }

    /// Who or which groups the search finds, if it started in People or Groups.
    private void FindTeam()
    {
        found = !IsTyped(search) || section is not { Kind: NavKind.AllLogins } ? []
            : searchStart?.Place.Kind switch
            {
                NavKind.People => [.. peopleRows.Where(Finds).Select(row => new FoundRow(row))],
                NavKind.Groups => [.. groupRows.Where(row => Words(search).All(word => Has(row.Name, word)))
                    .Select(row => new FoundRow(row))],
                _ => [],
            };
        PickedFound = pickedFound is { } picked ? found.FirstOrDefault(row => row.Key == picked.Key) : null;
    }

    /// The team was fetched again while a search shows who it found: found again from it.
    private void FoundTeamChanged(NavKind page)
    {
        if (searchStart?.Place.Kind == page && IsTyped(search))
        {
            FindTeam();
            ShowListRows();
        }
    }

    private static string[] Words(string text) =>
        text.Split(' ', StringSplitOptions.RemoveEmptyEntries | StringSplitOptions.TrimEntries);

    private static bool Has(string text, string word) => text.Contains(word, StringComparison.CurrentCultureIgnoreCase);

    /// Whether the search finds someone: each word in their name, or a whole word of their
    /// status. Part of one won't do: "app", for a login, would find everyone who's approved.
    private bool Finds(PersonRow row)
    {
        var said = Words(row.Invite is null ? row.Status : "Invited");
        return Words(search).All(word => Has(row.Name, word) || said.Contains(word, StringComparer.CurrentCultureIgnoreCase));
    }

    /// The arrow keys went to someone or a group found: no login is selected meanwhile.
    public void PickFound(FoundRow row)
    {
        Deselect();
        // Not while the question about an edited login's changes is up.
        if (editor is null)
        {
            PickedFound = row;
        }
    }

    /// Goes to a person or group found, selected on their own page, where the search started
    /// and which ending it goes back to.
    public void OpenFound(FoundRow row) => AfterEditing(() =>
    {
        using var _ = BatchChanges();
        Search = "";
        if (row.Person is { } person)
        {
            SelectedPerson = peopleRows.FirstOrDefault(other => other.Key == person.Key) ?? selectedPerson;
        }
        else if (row.Group is { } group)
        {
            SelectedGroup = groupRows.FirstOrDefault(other => other.Group.Id == group.Group.Id) ?? selectedGroup;
        }
    });

    /// Enter in the search box with no login found: the first person or group, if any.
    public bool OpenFirstFound()
    {
        if (rows.Count > 0 || found.Count == 0)
        {
            return false;
        }
        OpenFound(found[0]);
        return true;
    }

    /// What was typed in Recently deleted, the Archive or a folder under it, searched in All
    /// logins; clearing it goes back.
    public void SearchAllLogins()
    {
        if (ListsArchived && IsTyped(search) && editor is null)
        {
            ForgetSearchStart();
            SearchFromHere();
            return;
        }
        var typed = deletedSearch;
        if (!IsDeletedPage || !IsTyped(typed))
        {
            return;
        }
        using var _ = BatchChanges();
        DeletedSearch = "";
        // What was searched for before going there, if anything, ends here.
        search = "";
        ForgetSearchStart();
        Search = typed;
    }
}

/// A person, an invite or a group a search found, as a row above the logins.
internal sealed class FoundRow
{
    public FoundRow(PersonRow person) => Person = person;
    public FoundRow(GroupRow group) => Group = group;

    public PersonRow? Person { get; }
    public GroupRow? Group { get; }
    public string Key => Person?.Key ?? $"group {Group!.Group.Id}";

    public override string ToString() => (Person as object ?? Group)!.ToString()!;
}

/// "People", "Groups" or "Logins", over each in a search's results that has both.
internal sealed class FoundHeading(string text)
{
    public string Text { get; } = text;
    public override string ToString() => Text;
}
