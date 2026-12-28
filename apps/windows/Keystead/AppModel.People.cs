using System.Windows;
using System.Windows.Media;
using Keystead.Core;

namespace Keystead;

/// People and Groups, as on the Mac. People lists the team and the invites nobody has used:
/// the owner invites, approves people once they read out their fingerprint, helps someone
/// recover or approves their new Recovery Kit, and removes people; anyone sees who could see
/// which passwords before losing access. Groups lists the team's groups: the owner makes
/// them, and their managers add and remove people, rename and delete them.
internal sealed partial class AppModel
{
    public bool IsPeoplePage => section?.Kind == NavKind.People;
    public bool IsGroupsPage => section?.Kind == NavKind.Groups;
    public bool IsOwner => me?.IsOwner == true;

    private User[] users = [];
    private PendingInvitation[] invites = [];
    private GroupSummary[] groups = [];
    private string peopleProblem = "";
    /// How many wait for your approval, beside People in the navigation pane as the Mac's
    /// sidebar counts them: for the owner, who approves.
    private readonly NavCount peopleCount = new();

    private IReadOnlyList<PersonRow> peopleRows = [];
    public IReadOnlyList<PersonRow> PeopleRows
    {
        get => peopleRows;
        private set => Set(ref peopleRows, value);
    }

    private PersonRow? selectedPerson;
    public PersonRow? SelectedPerson
    {
        get => selectedPerson;
        set
        {
            if (value is not null && IsPeoplePage)
            {
                nonePicked = false;
            }
            Set(ref selectedPerson, value);
        }
    }

    private string peopleSearch = "";
    public string PeopleSearch
    {
        get => peopleSearch;
        set
        {
            Set(ref peopleSearch, value);
            nonePicked = false;
            RefilterPeople();
        }
    }

    private string peopleEmptyText = "";
    public string PeopleEmptyText
    {
        get => peopleEmptyText;
        private set => Set(ref peopleEmptyText, value);
    }

    private IReadOnlyList<GroupRow> groupRows = [];
    public IReadOnlyList<GroupRow> GroupRows
    {
        get => groupRows;
        private set => Set(ref groupRows, value);
    }

    private GroupRow? selectedGroup;
    public GroupRow? SelectedGroup
    {
        get => selectedGroup;
        set
        {
            if (value is not null && IsGroupsPage)
            {
                nonePicked = false;
            }
            Set(ref selectedGroup, value);
        }
    }

    private string groupsSearch = "";
    public string GroupsSearch
    {
        get => groupsSearch;
        set
        {
            Set(ref groupsSearch, value);
            nonePicked = false;
            RefilterGroups();
        }
    }

    private string groupsEmptyText = "";
    public string GroupsEmptyText
    {
        get => groupsEmptyText;
        private set => Set(ref groupsEmptyText, value);
    }

    /// Approved people on the team, other than you: whom a group can take.
    public IReadOnlyList<User> Teammates =>
        [.. users.Where(user => user.Approved && !user.Removed && user.UserId != me?.UserId)
            .OrderBy(user => user.Name, StringComparer.CurrentCultureIgnoreCase)];

    // MARK: People

    /// Fetches the team, and the owner's open invites, fresh; what's shown stays if the
    /// server can't be asked, and an empty list says why.
    public async Task ReloadPeopleAsync()
    {
        if (source is not { } from)
        {
            return;
        }
        try
        {
            var owner = IsOwner;
            var (fetched, open, software) = await Task.Run(() => (from.Users(),
                owner ? from.PendingInvites() ?? [] : [], owner ? from.SoftwareDevices() : null));
            if (source != from)
            {
                return;
            }
            users = fetched;
            invites = open;
            ShowSoftwareDevices(software);
            peopleProblem = "";
            peopleCount.Value = owner ? fetched.Count(user => !user.Approved && !user.Removed) : 0;
        }
        catch (Exception error)
        {
            if (source != from)
            {
                return;
            }
            peopleProblem = Describe(error);
        }
        RefilterPeople();
        // Groups name their people, and Share offers them.
        await ReloadGroupsAsync();
    }

    private void RefilterPeople()
    {
        var words = peopleSearch.Split(' ', StringSplitOptions.RemoveEmptyEntries | StringSplitOptions.TrimEntries);
        bool Matches(PersonRow row) => words.All(word =>
            row.Name.Contains(word, StringComparison.CurrentCultureIgnoreCase)
            || row.Status.Contains(word, StringComparison.CurrentCultureIgnoreCase));
        var meId = me?.UserId;
        var rows = users
            .OrderBy(user => user.Removed ? 1 : 0)
            .ThenBy(user => user.Name, StringComparer.CurrentCultureIgnoreCase)
            .Select(user => new PersonRow(user, null, user.UserId == meId) { Picture = PictureOf(user.UserId) })
            .Concat(invites.Select(invite => new PersonRow(null, invite, false)))
            .Where(Matches)
            .ToList();
        var keep = selectedPerson?.Key;
        PeopleRows = rows;
        PeopleEmptyText = words.Length > 0 ? $"No one matches “{peopleSearch.Trim()}”"
            : peopleProblem.Length > 0 ? $"Couldn't get the team from the server ({peopleProblem})."
            : "";
        SelectedPerson = rows.FirstOrDefault(row => row.Key == keep)
            ?? (nonePicked && IsPeoplePage ? null : rows.FirstOrDefault());
    }

    /// A single-use invite for someone the team will see as `name`, to send them; null,
    /// saying why, if it can't be made.
    public async Task<Invitation?> InviteAsync(string name)
    {
        if (source is not { } from)
        {
            return null;
        }
        try
        {
            var invitation = await Task.Run(() => from.Invite(name.Trim()));
            await ReloadPeopleAsync();
            return invitation;
        }
        catch (Exception error)
        {
            Message = Describe(error);
            return null;
        }
    }

    /// Copies an invite's or a recovery's line, out of Windows' clipboard history and
    /// cleared after 30 seconds: whoever has it can use it. Returns what went wrong, if
    /// something did.
    public async Task<string?> CopyLineAsync(string line, string what)
    {
        var problem = await clipboard.CopyAsync(line);
        if (problem is null)
        {
            Noted($"Copied {what}.", secret: true);
        }
        return problem;
    }

    /// Stops an invite working; a problem, or null.
    public Task<string?> RevokeInviteAsync(PendingInvitation invite) =>
        PeopleChangeAsync(from => from.RevokeInvite(invite.Id), $"The invite for {invite.Name} no longer works.");

    /// Approves someone once the fingerprint they read out matches; a problem, or null.
    public Task<string?> ApproveAsync(User user, string fingerprint) =>
        PeopleChangeAsync(from => from.Approve(user.UserId, fingerprint.Trim()), $"Approved {user.Name}.");

    /// Removes someone from the team, then says how many of the passwords they could see
    /// you can change.
    public async Task<string?> RemoveUserAsync(User user)
    {
        var problem = await PeopleChangeAsync(from => from.RemoveUser(user.UserId), $"Removed {user.Name} from the team.");
        if (problem is null && ToChangeCountFor(user.UserId) is var count and > 0)
        {
            Message = $"{user.Name} could see {(count == 1 ? "1 password" : $"{count} passwords")} you can change. "
                + "They're listed under To change.";
        }
        return problem;
    }

    /// Takes everything someone could see off To change, as when they only moved teams.
    public Task<string?> KeepAllToChangeAsync(User user) =>
        PeopleChangeAsync(from => from.DismissAllToChange(user.UserId), $"Kept the passwords {user.Name} could see.");

    /// How many logins you can change someone could see before losing access, and since when.
    public int ToChangeCountFor(long userId) => toChangeByItem.Count(pair => pair.Value.Any(entry => entry.UserId == userId));

    public long? ToChangeSince(long userId) =>
        toChangeByItem.Values.SelectMany(entries => entries).Where(entry => entry.UserId == userId)
            .Select(entry => (long?)entry.Since).Max();

    /// Goes to To change.
    public void ShowToChange()
    {
        if (Sections.FirstOrDefault(entry => entry.Kind == NavKind.ToChange) is { } entry)
        {
            Section = entry;
        }
    }

    /// Starts a recovery with your help for someone who lost every device and their kit;
    /// the line to send them.
    public async Task<string> StartRecoveryAsync(User user, bool signOutDevices)
    {
        var from = source ?? throw new InvalidOperationException("Keystead is locked.");
        var line = await Task.Run(() => from.StartRecovery(user.UserId, signOutDevices));
        await ReloadPeopleAsync();
        return line;
    }

    public async Task<PendingRecovery?> RecoveryRequestAsync(User user)
    {
        var from = source ?? throw new InvalidOperationException("Keystead is locked.");
        return await Task.Run(() => from.RecoveryRequest(user.UserId));
    }

    /// Approves someone's new keys, from a recovery or a change of their kit.
    public async Task<RecoveryApproval> ApproveRecoveryAsync(User user, string fingerprint)
    {
        var from = source ?? throw new InvalidOperationException("Keystead is locked.");
        var approved = await Task.Run(() => from.ApproveRecovery(user.UserId, fingerprint.Trim()));
        await ReloadPeopleAsync();
        return approved;
    }

    /// Cancels someone's recovery, or change of kit, before it's approved.
    public async Task CancelRecoveryForAsync(User user)
    {
        var from = source ?? throw new InvalidOperationException("Keystead is locked.");
        await Task.Run(() => from.CancelRecovery(user.UserId));
        await ReloadPeopleAsync();
    }

    /// A change to the team with the server, then the team and the logins again; a problem
    /// to show, or null once it's done, as `done` says.
    private async Task<string?> PeopleChangeAsync(Action<ILoginSource> change, string done)
    {
        if (source is not { } from)
        {
            return null;
        }
        try
        {
            await Task.Run(() => change(from));
            if (source != from)
            {
                return null;
            }
            await ReloadAsync();
            await ReloadPeopleAsync();
            Noted(done, secret: false);
            return null;
        }
        catch (Exception error)
        {
            return Describe(error);
        }
    }

    // MARK: Groups

    /// The team's groups, from the last sync.
    public async Task ReloadGroupsAsync()
    {
        if (source is not { } from)
        {
            return;
        }
        try
        {
            var fetched = await Task.Run(from.Groups);
            if (source == from)
            {
                groups = fetched;
            }
        }
        catch (Exception error)
        {
            Message = Describe(error);
        }
        RefilterGroups();
    }

    private void RefilterGroups()
    {
        var words = groupsSearch.Split(' ', StringSplitOptions.RemoveEmptyEntries | StringSplitOptions.TrimEntries);
        var rows = groups
            .OrderBy(group => group.Name, StringComparer.CurrentCultureIgnoreCase)
            .Where(group => words.All(word => group.Name.Contains(word, StringComparison.CurrentCultureIgnoreCase)))
            .Select(group => new GroupRow(group))
            .ToList();
        var keep = selectedGroup?.Group.Id;
        GroupRows = rows;
        GroupsEmptyText = words.Length > 0 ? $"No groups match “{groupsSearch.Trim()}”"
            : groups.Length > 0 ? ""
            : IsOwner
                ? "No groups yet. Make one for a team or a role, like Engineering or Support, then share folders and "
                    + "logins with everyone in it at once. People added to it later get them too."
                : "No groups yet. The owner makes them.";
        SelectedGroup = rows.FirstOrDefault(row => row.Group.Id == keep)
            ?? (nonePicked && IsGroupsPage ? null : rows.FirstOrDefault());
    }

    public bool GroupExists(string name) => groups.Any(group => group.Name == name.Trim());

    /// Makes a group with you, its manager, and these people in it, then shows it.
    public async Task<string?> CreateGroupAsync(string name, long[] memberIds)
    {
        var problem = await GroupChangeAsync(from => from.CreateGroup(name.Trim(), memberIds), $"Made the group “{name.Trim()}”.");
        if (problem is null && groupRows.FirstOrDefault(row => row.Group.Name == name.Trim()) is { } made)
        {
            SelectedGroup = made;
        }
        return problem;
    }

    public Task<string?> AddToGroupAsync(GroupSummary group, User user) =>
        GroupChangeAsync(from => from.AddToGroup(group.Name, user.UserId), $"Added {user.Name} to “{group.Name}”.");

    public Task<string?> RemoveFromGroupAsync(GroupSummary group, GroupMember member) =>
        GroupChangeAsync(from => from.RemoveFromGroup(group.Name, member.UserId),
            member.IsMe ? $"You left “{group.Name}”." : $"{member.Name} is no longer in “{group.Name}”.");

    public Task<string?> SetGroupManagerAsync(GroupSummary group, GroupMember member, bool manager) =>
        GroupChangeAsync(from => from.SetGroupManager(group.Name, member.UserId, manager),
            manager ? $"{member.Name} manages “{group.Name}” now." : $"{member.Name} no longer manages “{group.Name}”.");

    public Task<string?> RenameGroupAsync(GroupSummary group, string name) =>
        GroupChangeAsync(from => from.RenameGroup(group.Name, name.Trim()), $"Renamed “{group.Name}” to “{name.Trim()}”.");

    public Task<string?> DeleteGroupAsync(GroupSummary group) =>
        GroupChangeAsync(from => from.DeleteGroup(group.Name), $"Deleted the group “{group.Name}”.");

    /// A change to a group with the server, then the groups and the logins again, as what
    /// you can open may have changed; a problem to show, or null.
    private async Task<string?> GroupChangeAsync(Action<ILoginSource> change, string done)
    {
        if (source is not { } from)
        {
            return null;
        }
        try
        {
            await Task.Run(() => change(from));
            if (source != from)
            {
                return null;
            }
            await ReloadAsync();
            await ReloadGroupsAsync();
            Noted(done, secret: false);
            return null;
        }
        catch (Exception error)
        {
            return Describe(error);
        }
    }

    private void ForgetPeople()
    {
        users = [];
        peopleCount.Value = 0;
        invites = [];
        groups = [];
        peopleProblem = "";
        peopleSearch = "";
        groupsSearch = "";
        Notify(nameof(PeopleSearch));
        Notify(nameof(GroupsSearch));
        SelectedPerson = null;
        SelectedGroup = null;
        PeopleRows = [];
        GroupRows = [];
        ShowSoftwareDevices(null);
    }

    /// "Owner", "Removed", "Changing Recovery Kit", "Recovering", "Approved" or "Waiting for
    /// approval", as the Mac says it.
    public static string StatusOf(User user) =>
        user.IsOwner ? "Owner"
        : user.Removed ? "Removed"
        : user.Recovering && user.KitChange ? "Changing Recovery Kit"
        : user.Recovering ? "Recovering"
        : user.Approved ? "Approved"
        : "Waiting for approval";
}

/// Someone on the team, or an invite nobody has used, as a row of People.
internal sealed class PersonRow(User? user, PendingInvitation? invite, bool isMe)
{
    public User? User { get; } = user;
    public PendingInvitation? Invite { get; } = invite;
    public bool IsMe { get; } = isMe;
    public string Key => User is { } person ? $"user {person.UserId}" : $"invite {Invite!.Id}";
    public string Name => User?.Name ?? Invite!.Name;
    public string Title => IsMe ? $"{Name} (you)" : Name;
    public string Status => User is { } person ? AppModel.StatusOf(person) : "Invited · hasn't joined yet";

    public override string ToString() => Spoken.Join(Title, Status);
    /// Joined, and waiting for the owner: said in the caution colour.
    public bool Waiting => User is { Approved: false, Removed: false };
    public string Initials => Tiles.Initials(Name);
    public double Opacity => User is null || User.Removed ? 0.5 : 1;
    /// Their picture, or null for their initials.
    public System.Windows.Media.ImageSource? Picture { get; init; }
}

/// One of the team's groups, as a row of Groups.
internal sealed class GroupRow(GroupSummary group)
{
    public GroupSummary Group { get; } = group;
    public string Name => Group.Name;
    /// "3 people · you manage it".
    public override string ToString() => Spoken.Join(Name, Summary);

    public string Summary
    {
        get
        {
            var count = Group.Members.Length == 1 ? "1 person" : $"{Group.Members.Length} people";
            return Group.Members.Any(member => member.IsMe && member.IsManager) ? $"{count} · you manage it"
                : Group.IsMember ? $"{count} · you're in it" : count;
        }
    }
}
