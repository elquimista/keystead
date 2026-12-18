using Keystead.Core;

namespace Keystead;

/// Who has a login, or who's in a folder, and whom it could go to, as the Share dialog shows
/// it: `Problem` when the server couldn't say who has it.
internal sealed record ShareState(
    ItemSummary? Item, string? Folder, Sharing Sharing, IReadOnlyList<ShareTarget> Targets, bool AnyoneElse, string? Problem)
{
    /// The login's name, or the folder's.
    public string Name => Item?.Name ?? Folder ?? "";
}

/// Someone or a group a login can be shared with.
internal sealed record ShareTarget(ShareWith With, string Name, bool IsGroup)
{
    public override string ToString() => Spoken.Join(Name, IsGroup ? "group" : null);
}

/// Sharing a login, as the Mac's Share sheet does: with an approved person or a group, with a
/// role, without the rest of its folder. Who has it directly is listed below, where its
/// managers change roles and take people and groups off.
internal sealed partial class AppModel
{
    /// You manage it: you can share it and change who has it.
    public static bool Manages(ItemSummary item) => item.Role == Role.Manage && item.Id != LoginEditor.NewLoginId;

    /// Who has `item` directly, asked of the server, and whom it could go to: approved people
    /// other than you who don't have it directly yet, then the groups it isn't shared with.
    public async Task<ShareState?> SharingAsync(ItemSummary item)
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
            sharing = await Task.Run(() => from.LoginSharing(item.Id));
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
            .Where(person => person.UserId != meId && person.Name != item.Owner
                && !sharing.People.Any(has => has.UserId == person.UserId)
                && (problem is null || !item.SharedWith.Contains(person.Name)))
            .OrderBy(person => person.Name, StringComparer.CurrentCultureIgnoreCase)
            .Select(person => new ShareTarget(ShareWith.Person(person.UserId), person.Name, IsGroup: false));
        var groups = team.Groups
            .Where(group => !sharing.Groups.Any(has => has.GroupId == group.Id)
                && (problem is null || !item.SharedWithGroups.Contains(group.Name)))
            .OrderBy(group => group.Name, StringComparer.CurrentCultureIgnoreCase)
            .Select(group => new ShareTarget(ShareWith.GroupNamed(group.Name), group.Name, IsGroup: true));
        return new ShareState(
            item, null, sharing, [.. people, .. groups], team.People.Any(person => person.UserId != meId), problem);
    }

    /// Shares `item` with someone or a group; a problem to show, or null once it's shared.
    public async Task<string?> ShareAsync(ItemSummary item, ShareTarget target, Role role)
    {
        if (source is not { } from)
        {
            return null;
        }
        try
        {
            var name = await Task.Run(() => from.ShareLogin(item.Id, target.With, role));
            if (source != from)
            {
                return null;
            }
            await ReloadAsync();
            Noted($"Shared “{item.Name}” with {name}.", secret: false);
            return null;
        }
        catch (Exception error)
        {
            return Describe(error);
        }
    }

    /// Changes the role of someone or a group that has `item` directly; a problem, or null.
    public async Task<string?> SetShareRoleAsync(ItemSummary item, ShareWith with, Role role)
    {
        if (source is not { } from)
        {
            return null;
        }
        try
        {
            await Task.Run(() => from.SetLoginRole(item.Id, with, role));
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

    /// Takes someone's or a group's copy of `item` away; a problem, or null.
    public async Task<string?> UnshareAsync(ItemSummary item, ShareWith with)
    {
        if (source is not { } from)
        {
            return null;
        }
        try
        {
            var name = await Task.Run(() => from.UnshareLogin(item.Id, with));
            if (source != from)
            {
                return null;
            }
            await ReloadAsync();
            Noted($"“{item.Name}” is no longer shared with {name}.", secret: false);
            return null;
        }
        catch (Exception error)
        {
            return Describe(error);
        }
    }
}
