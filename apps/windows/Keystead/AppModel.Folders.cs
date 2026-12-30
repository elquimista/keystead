using Keystead.Core;

namespace Keystead;

/// Folders, as on the Mac: a new one, or one inside another that starts out shared like it;
/// renaming one, with the folders inside it you manage; deleting one, and those inside it if
/// asked, its logins going to Recently deleted; and who's in one, with their roles, which
/// its managers change.
internal sealed partial class AppModel
{
    /// You manage the folder: you can share, rename and delete it.
    public bool ManagesFolder(string folder) => folderList.Any(each => each.Name == folder && each.Role == Role.Manage);

    public bool FolderExists(string name) => folderList.Any(each => each.Name == name.Trim());

    /// Your folders, by name.
    public IEnumerable<string> FolderNames => folderList.Select(each => each.Name);

    /// How many folders are inside this one, "Folder / …".
    public int FoldersInside(string folder) => folderList.Count(each => each.Name.StartsWith(folder + " / ", StringComparison.Ordinal));

    /// The folder the list shows, if it shows one.
    public string? ShownFolder => section is { Kind: NavKind.Folder } shown ? shown.Folder : null;

    /// Goes to a folder in the navigation pane, opening those it's inside.
    private void ShowFolder(string name)
    {
        if (Reveal(name))
        {
            BuildSections();
        }
        if (Sections.FirstOrDefault(entry => entry.Kind == NavKind.Folder && entry.Folder == name) is { } entry)
        {
            Section = entry;
        }
    }

    /// Creates a folder, or one inside `parent` shared like it if asked, then shows it.
    /// Returns why it couldn't be, or null.
    public async Task<string?> CreateFolderAsync(string name, string? parent, bool shareLikeParent)
    {
        if (source is not { } from)
        {
            return null;
        }
        name = name.Trim();
        try
        {
            // Inside a level that's no folder, there's nothing to share it like.
            var level = parent is not null && !FolderExists(parent);
            var created = await Task.Run(() =>
            {
                if (parent is not null && !level)
                {
                    return from.CreateFolderInside(parent, name, shareLikeParent);
                }
                var full = parent is null ? name : parent + FolderSeparator + name;
                from.CreateFolder(full);
                return new FolderCreated(full, [], []);
            });
            if (source != from)
            {
                return null;
            }
            await ReloadAsync();
            ShowFolder(created.Name);
            if (created.Problems.Length > 0)
            {
                Message = $"Created “{created.Name}”, but couldn't share it with {Joined(created.Problems)}.";
            }
            else
            {
                Noted(created.SharedWith.Length > 0
                    ? $"Created “{created.Name}”, shared with {Joined(created.SharedWith)}."
                    : $"Created “{created.Name}”.", secret: false);
            }
            return null;
        }
        catch (Exception error)
        {
            return Describe(error);
        }
    }

    /// Who's in `parent` besides you, with their roles, as a new folder inside it would
    /// start out shared: "Mo Chen (can edit) and On-call (group, can view)"; empty for no
    /// one, null if it can't be found out.
    public async Task<string?> FolderOthersTextAsync(string parent)
    {
        if (source is not { } from)
        {
            return null;
        }
        try
        {
            var sharing = await Task.Run(() => from.FolderSharing(parent));
            return Joined([
                .. sharing.People.Where(person => !person.IsMe)
                    .Select(person => $"{person.Name} ({MainWindow.RoleLabel(person.Role).ToLowerInvariant()})"),
                .. sharing.Groups.Select(group => $"{group.Name} (group, {MainWindow.RoleLabel(group.Role).ToLowerInvariant()})"),
            ]);
        }
        catch (Exception)
        {
            return null;
        }
    }

    /// Renames a folder, and the folders inside it you manage, and keeps showing it. Says
    /// which ones inside kept their names or couldn't be renamed. Returns why it couldn't
    /// be renamed, or null.
    public async Task<string?> RenameFolderAsync(string folder, string name)
    {
        if (source is not { } from)
        {
            return null;
        }
        try
        {
            var renamed = await Task.Run(() => from.RenameFolder(folder, name.Trim()));
            if (source != from)
            {
                return null;
            }
            await ReloadAsync(foldersMoved: () => Follow(folder, renamed.Name));
            SayFollowed(folder, renamed, moved: false);
            return null;
        }
        catch (Exception error)
        {
            return Describe(error);
        }
    }

    /// What a folder, or one inside it, is called once that's called `to`; null for any other.
    internal static string? Went(string name, string folder, string to) =>
        IsInside(name, folder) ? to + name[folder.Length..] : null;

    /// As the pane is made anew after a folder is renamed or moved: it and those inside it stay
    /// open and shown under their new names, as on the Mac, and those it's inside open. Not
    /// one that stayed, as you don't manage it.
    private void Follow(string folder, string to)
    {
        string Now(string name) => Went(name, folder, to) is { } went
            && folderList.Any(each => each.Name == went || each.Name.StartsWith(went + FolderSeparator, StringComparison.Ordinal)) ? went : name;
        var open = expandedFolders.Select(Now).ToList();
        expandedFolders.Clear();
        expandedFolders.UnionWith(open);
        if (section is { Kind: NavKind.Folder, Folder: { } shown })
        {
            section = section with { Folder = Now(shown) };
        }
        severalFolders = [.. severalFolders.Select(Now)];
        Reveal(to);
        SaveExpanded();
    }

    /// Says which folders inside one renamed or moved stayed, or couldn't go with it.
    private void SayFollowed(string folder, FolderRenamed renamed, bool moved)
    {
        var notes = new List<string>();
        if (renamed.Kept.Length > 0)
        {
            var one = renamed.Kept.Length == 1;
            var stayed = moved ? (one ? "stayed where it was" : "stayed where they were") : (one ? "kept its name" : "kept their names");
            notes.Add($"{Joined([.. renamed.Kept.Select(kept => $"“{kept}”")])} {stayed}: you don't manage {(one ? "it" : "them")}.");
        }
        if (renamed.Problems.Length > 0)
        {
            notes.Add($"Couldn't {(moved ? "move" : "rename")} {Joined(renamed.Problems)}.");
        }
        if (notes.Count > 0)
        {
            Message = string.Join(" ", notes);
        }
        else
        {
            Noted(moved ? $"Moved “{folder}” to “{renamed.Name}”." : $"Renamed “{folder}” to “{renamed.Name}”.", secret: false);
        }
    }

    /// The question before moving a folder anyone else can open, as the Mac asks it: that
    /// they see it move, and who that is stays the same.
    public static (string Title, string Text) FolderMoveWords(string folder, string? parent, FolderMove plan)
    {
        var name = $"“{LastPart(folder)}”";
        var title = parent is null ? $"Move {name} out of “{ParentFolder(folder)}”?" : $"Move {name} into “{parent}”?";
        List<string> lines =
        [
            "Everyone who can open it will see it there.",
            parent is null
                ? "Who can open it stays the same."
                : $"Who can open it stays the same: moving it doesn't share it with the people in “{parent}”.",
        ];
        if (plan.Inside == 1)
        {
            lines.Add("The folder inside it goes with it.");
        }
        else if (plan.Inside > 1)
        {
            lines.Add($"The {plan.Inside} folders inside it go with it.");
        }
        if (plan.Kept == 1)
        {
            lines.Add("One folder inside it stays where it is, as you don't manage it.");
        }
        else if (plan.Kept > 1)
        {
            lines.Add($"{plan.Kept} folders inside it stay where they are, as you don't manage them.");
        }
        return (title, string.Join(" ", lines));
    }

    /// Where moving a folder into `parent` (null: out to the top) would put it, and whether
    /// anyone else would see it move, fetched fresh; or why it can't go there.
    public async Task<(FolderMove? Plan, string? Problem)> FolderMoveAsync(string folder, string? parent)
    {
        if (source is not { } from)
        {
            return (null, null);
        }
        try
        {
            var plan = await Task.Run(() => from.FolderMove(folder, parent));
            return source == from ? (plan, null) : (null, null);
        }
        catch (Exception error)
        {
            return (null, Describe(error));
        }
    }

    // MARK: A folder on its way

    /// A folder on its way into another, or out to the top. It's there in the pane from when
    /// it's dropped, as on the Mac, with a ring until the server has it there too: that takes a
    /// few requests for each folder going with it, seconds with a distant server and many.
    /// `Names` has each folder that goes, by the name it had, and the one it gets; empty if it
    /// isn't shown there yet, as another has its name.
    internal sealed class FolderMoving(string folder, string? parent, string name, IReadOnlyDictionary<string, string> names)
    {
        public string Folder => folder;
        public string? Parent => parent;
        public string Name => name;
        public IReadOnlyDictionary<string, string> Names => names;
        public bool IsShown => names.Count > 0;
        /// What it's called in the pane meanwhile.
        public string ShownAs => IsShown ? name : folder;
        /// Not while you're asked about it.
        public bool Asking { get; set; }
    }

    /// Replaced, never changed, so one read from the local copy knows whether it still holds.
    private FolderMoving[] foldersMoving = [];
    private readonly Dictionary<string, NavMoving> movingRows = [];

    private NavMoving MovingRow(string folder)
    {
        if (!movingRows.TryGetValue(folder, out var row))
        {
            row = movingRows[folder] = new NavMoving();
        }
        row.Shows = foldersMoving.Any(moving => moving.ShownAs == folder && !moving.Asking);
        return row;
    }

    private static bool IsInside(string name, string folder) =>
        name == folder || name.StartsWith(folder + FolderSeparator, StringComparison.Ordinal);

    /// Whether a folder, or the one it's inside, is on its way somewhere.
    public bool IsMoving(string folder) => foldersMoving.Any(moving => IsInside(folder, moving.ShownAs));

    public bool IsOnItsWay(FolderMoving moving) => foldersMoving.Contains(moving);

    private void SetMoving(FolderMoving[] moving)
    {
        foldersMoving = moving;
        foreach (var name in movingRows.Keys.ToList())
        {
            MovingRow(name);
        }
    }

    /// Asked whether to move it, its ring waits.
    public void SetAsking(FolderMoving moving, bool asking)
    {
        moving.Asking = asking;
        SetMoving(foldersMoving);
    }

    /// Moves a folder into another, or out to the top, with the folders inside it you
    /// manage, and shows it there: the folders it's inside open, and shown, it stays so.
    /// Returns why it couldn't be moved, or null.
    public async Task<string?> MoveFolderAsync(string folder, string? parent) =>
        await StartMovingAsync(folder, parent) is { } moving ? await FinishMovingAsync(moving) : null;

    /// Shows a folder where it's going. Not beside another with its name, where it can't go:
    /// the server's answer says so. `show` does what changes the pane, given the folder's name
    /// before and after, for the window to move the rows around it.
    public async Task<FolderMoving?> StartMovingAsync(string folder, string? parent, Action<string, string, Action>? show = null)
    {
        var name = parent is null ? LastPart(folder) : parent + FolderSeparator + LastPart(folder);
        var names = folderList.Any(each => IsInside(each.Name, name))
            ? []
            : folderList.Where(each => IsInside(each.Name, folder) && each.Role == Role.Manage)
                .ToDictionary(each => each.Name, each => name + each.Name[folder.Length..]);
        var moving = new FolderMoving(folder, parent, name, names);
        if (!moving.IsShown)
        {
            SetMoving([.. foldersMoving, moving]);
            return moving;
        }
        return await RenameShownAsync(names, folder, name, () => [.. foldersMoving, moving], show) ? moving : null;
    }

    /// Has the server move a folder that's shown where it's going, and says which inside it
    /// stayed; if it can't, it goes back. Returns why it couldn't, or null.
    public async Task<string?> FinishMovingAsync(FolderMoving moving, Action<string, string, Action>? show = null)
    {
        if (source is not { } from || !foldersMoving.Contains(moving))
        {
            return null;
        }
        try
        {
            var moved = await Task.Run(() => from.MoveFolder(moving.Folder, moving.Parent));
            // Locked meanwhile.
            if (source != from || !foldersMoving.Contains(moving))
            {
                return null;
            }
            SetMoving([.. foldersMoving.Where(each => each != moving)]);
            // Not shown there yet, it's followed there now.
            await ReloadAsync(foldersMoved: moving.IsShown ? null : () => Follow(moving.Folder, moved.Name));
            SayFollowed(moving.Folder, moved, moved: true);
            return null;
        }
        catch (Exception error)
        {
            await PutBackAsync(moving, show);
            return Describe(error);
        }
    }

    /// Shows a folder back where it was: it can't be moved, or you chose not to.
    public async Task PutBackAsync(FolderMoving moving, Action<string, string, Action>? show = null)
    {
        FolderMoving[] Others() => [.. foldersMoving.Where(each => each != moving)];
        if (!foldersMoving.Contains(moving))
        {
            return;
        }
        if (!moving.IsShown)
        {
            SetMoving(Others());
            return;
        }
        var back = moving.Names.ToDictionary(each => each.Value, each => each.Key);
        if (await RenameShownAsync(back, moving.Name, moving.Folder, Others, show))
        {
            await ReloadAsync();
        }
    }

    /// Gives folders other names in the pane and on their logins, `folder` being the one the
    /// others are inside, without the server or its local copy. False if it locked meanwhile.
    private async Task<bool> RenameShownAsync(IReadOnlyDictionary<string, string> names, string folder, string to,
        Func<FolderMoving[]> moving, Action<string, string, Action>? show)
    {
        while (source is { } from)
        {
            var (revision, renamed) = (ItemsRevision, WithNames(items, names));
            var index = ReferenceEquals(renamed, items) ? null : await Task.Run(() => LoginIndex.Of(renamed));
            if (source != from)
            {
                return false;
            }
            if (ItemsRevision != revision)
            {
                // Something changed them meanwhile, such as a sync.
                continue;
            }
            void Change()
            {
                using var _ = BatchChanges();
                foldersMoving = moving();
                if (index is not null)
                {
                    Take(renamed, index);
                }
                folderList = WithNames(folderList, names);
                folderRoles = folderList.ToDictionary(each => each.Name, each => each.Role);
                Follow(folder, to);
                BuildSections();
                Refilter();
            }
            if (show is null)
            {
                Change();
            }
            else
            {
                show(folder, to, Change);
            }
            return true;
        }
        return false;
    }

    private static ItemSummary[] WithNames(ItemSummary[] logins, IReadOnlyDictionary<string, string> names) =>
        logins.Any(login => login.Folder is { } old && names.ContainsKey(old))
            ? [.. logins.Select(login => login.Folder is { } old && names.TryGetValue(old, out var name) ? login with { Folder = name } : login)]
            : logins;

    private static FolderSummary[] WithNames(FolderSummary[] folders, IReadOnlyDictionary<string, string> names) =>
        [.. folders.Select(folder => names.TryGetValue(folder.Name, out var name) ? folder with { Name = name } : folder)];

    /// What deleting a folder would delete, fetched fresh; null, saying why, if it can't be.
    public async Task<FolderDeletion?> FolderDeletionAsync(params string[] folders)
    {
        if (source is not { } from)
        {
            return null;
        }
        try
        {
            return await Task.Run(() => from.FolderDeletion(folders));
        }
        catch (Exception error)
        {
            Message = Describe(error);
            return null;
        }
    }

    /// What deleting a folder does, and its button: who loses it, where its logins go, and
    /// what of theirs is forgotten; with `withInside`, the folders inside it you manage too.
    public static (string Action, string Text) DeleteFolderWords(FolderDeletion plan, bool withInside)
    {
        var all = plan.Folders.Concat(withInside ? plan.Inside.Where(each => each.Manage) : []).ToList();
        var count = all.Count;
        var logins = all.Aggregate(0UL, (sum, each) => sum + each.Logins);
        var unreadable = all.Aggregate(0UL, (sum, each) => sum + each.Unreadable);
        var toChange = all.Aggregate(0UL, (sum, each) => sum + each.ToChange);
        var it = count == 1 ? "it" : "them";
        var parts = new List<string>
        {
            logins switch
            {
                0 => $"Everyone in {it} loses {it}. {(count == 1 ? "It has" : "They have")} no logins.",
                1 => $"Everyone in {it} loses {it}. The login in {it} is deleted for everyone, including anyone it's "
                    + "shared with directly. Recently deleted keeps it for 30 days; brought back, it's yours alone, "
                    + "without the folder or the people who had it.",
                _ => $"Everyone in {it} loses {it}. The {logins:N0} logins in {it} are deleted for everyone, including "
                    + "anyone they're shared with directly. Recently deleted keeps them for 30 days; brought back, each "
                    + "is yours alone, without the folder or the people who had it.",
            },
        };
        if (unreadable > 0)
        {
            parts.Add(unreadable == 1
                ? "One of them, saved by a newer Keystead, can't be opened here, so it goes for good."
                : $"{unreadable:N0} of them, saved by a newer Keystead, can't be opened here, so they go for good.");
        }
        if (toChange == 1)
        {
            parts.Add("One of their passwords is on To change, which deleting forgets: if the account stays, change "
                + "that password at its website first.");
        }
        else if (toChange > 1)
        {
            parts.Add($"{toChange:N0} of their passwords are on To change, which deleting forgets: if those accounts "
                + "stay, change their passwords first.");
        }
        var inside = plan.Inside.Length;
        // Inside "it", or "them" for several folders deleted at once.
        var parent = plan.Folders.Length > 1 ? "them" : "it";
        if (inside > 0 && !plan.Inside.Any(each => each.Manage))
        {
            parts.Add($"{(inside == 1 ? "The folder" : $"The {inside} folders")} inside {parent} stay, with their logins: "
                + $"you don't manage {(inside == 1 ? "it" : "them")}.");
        }
        else if (inside > 0 && !withInside)
        {
            parts.Add(inside == 1 ? $"The folder inside {parent} stays, with its logins." : $"The {inside} folders inside {parent} stay, with their logins.");
        }
        else if (withInside && plan.Inside.Any(each => !each.Manage))
        {
            parts.Add($"Those inside {parent} that you don't manage stay, with their logins.");
        }
        var what = count == 1 ? "Delete folder" : $"Delete {count} folders";
        var action = logins switch
        {
            0 => what,
            1 => $"{what} and 1 login",
            _ => $"{what} and {logins:N0} logins",
        };
        return (action, string.Join("\n\n", parts));
    }

    /// Deletes a folder for everyone, and with `withInside` the folders inside it you
    /// manage, under a dialog with how far it's got: their logins go to Recently deleted.
    public async Task DeleteFolderAsync(string folder, FolderDeletion plan, bool withInside)
    {
        if (changing || job is not null || source is not { } from)
        {
            return;
        }
        FolderToDelete[] chosen = [.. plan.Folders.Concat(withInside ? plan.Inside.Where(each => each.Manage) : [])
            .Select(each => new FolderToDelete(each.Name, each.Logins))];
        var total = chosen.Aggregate(0UL, (sum, each) => sum + each.Logins);
        var several = plan.Folders.Length > 1;
        var (ran, _) = await RunJobAsync(from, several ? $"Deleting {plan.Folders.Length} folders" : $"Deleting “{folder}”",
            "Deleted", (int)total, relay => from.DeleteFolders(chosen, relay));
        if (source != from)
        {
            return;
        }
        // Some may have gone before it stopped.
        await ReloadAsync();
        if (ran)
        {
            var inside = chosen.Length - plan.Folders.Length;
            Noted(several ? $"Deleted {plan.Folders.Length} folders{(inside > 0 ? $" and {inside} inside them" : "")}."
                : chosen.Length == 1 ? $"Deleted “{folder}”." : $"Deleted “{folder}” and {chosen.Length - 1} inside it.", secret: false);
        }
    }

    // MARK: Who's in a folder

    /// Who's in `folder` and its groups, asked of the server, and whom it could go to:
    /// approved people other than you who aren't in it, then the groups it isn't shared with.
    public async Task<ShareState?> FolderSharingAsync(string folder)
    {
        if (source is not { } from)
        {
            return null;
        }
        var team = await Task.Run(from.TeamMembers);
        Sharing sharing;
        string? problem = null;
        try
        {
            sharing = await Task.Run(() => from.FolderSharing(folder));
        }
        catch (Exception error)
        {
            sharing = new Sharing([], []);
            problem = Describe(error);
        }
        if (source != from)
        {
            return null;
        }
        var meId = me?.UserId;
        var people = team.People
            .Where(person => person.UserId != meId && !sharing.People.Any(has => has.UserId == person.UserId))
            .OrderBy(person => person.Name, StringComparer.CurrentCultureIgnoreCase)
            .Select(person => new ShareTarget(ShareWith.Person(person.UserId), person.Name, IsGroup: false));
        var groups = team.Groups
            .Where(group => !sharing.Groups.Any(has => has.GroupId == group.Id))
            .OrderBy(group => group.Name, StringComparer.CurrentCultureIgnoreCase)
            .Select(group => new ShareTarget(ShareWith.GroupNamed(group.Name), group.Name, IsGroup: true));
        return new ShareState(
            null, folder, sharing, problem is null ? [.. people, .. groups] : [], team.People.Any(person => person.UserId != meId), problem);
    }

    /// Shares `folder` with someone or a group; a problem to show, or null once it's shared.
    public async Task<string?> ShareFolderAsync(string folder, ShareTarget target, Role role)
    {
        if (source is not { } from)
        {
            return null;
        }
        try
        {
            var name = await Task.Run(() => from.ShareFolder(folder, target.With, role));
            if (source == from)
            {
                await ReloadAsync();
                Noted($"Shared “{folder}” with {name}.", secret: false);
            }
            return null;
        }
        catch (Exception error)
        {
            return Describe(error);
        }
    }

    /// Changes the role of someone or a group in `folder`; a problem, or null.
    public async Task<string?> SetFolderShareRoleAsync(string folder, ShareWith with, Role role)
    {
        if (source is not { } from)
        {
            return null;
        }
        try
        {
            await Task.Run(() => from.SetFolderRole(folder, with, role));
            // Your own role may be what changed, and what you can do with it.
            if (source == from)
            {
                await ReloadAsync();
            }
            return null;
        }
        catch (Exception error)
        {
            return Describe(error);
        }
    }

    /// Takes someone or a group out of `folder`, or you, to leave it; a problem, or null.
    public async Task<string?> UnshareFolderAsync(string folder, ShareWith with, string name)
    {
        if (source is not { } from)
        {
            return null;
        }
        try
        {
            await Task.Run(() => from.UnshareFolder(folder, with));
            if (source == from)
            {
                await ReloadAsync();
                Noted(with.UserId is { } id && id == me?.UserId ? $"You left “{folder}”." : $"{name} is no longer in “{folder}”.",
                    secret: false);
            }
            return null;
        }
        catch (Exception error)
        {
            return Describe(error);
        }
    }
}
