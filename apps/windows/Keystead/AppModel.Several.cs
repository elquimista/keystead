using System.Windows.Media.Imaging;
using Keystead.Core;

namespace Keystead;

/// Several logins selected at once, as on the Mac: Ctrl- and Shift-clicks in the list pick
/// them, and the pane beside it changes them all: Share…, Move to folder…, Archive… (or
/// Unarchive), their icons, and Delete…. Each acts on those it can and says which stayed.
internal sealed partial class AppModel
{
    private IReadOnlyList<LoginRow> several = [];
    /// The logins selected together, in the list's order: none, or two or more.
    public IReadOnlyList<LoginRow> Several
    {
        get => several;
        private set
        {
            Set(ref several, value);
            Notify(nameof(HasSeveral));
            Notify(nameof(SeveralTitle));
            // Several aren't a step: Back goes to the login last shown alone.
            NoteVisitSoon();
        }
    }

    public bool HasSeveral => several.Count > 1;

    private List<ItemSummary> SeveralItems => [.. several.Select(row => row.Item)];

    /// What the list has selected: one login shows on its own; several, what can be done to
    /// them all.
    public void SelectRows(IReadOnlyList<LoginRow> picked)
    {
        if (picked.Count < 2)
        {
            if (several.Count > 0)
            {
                Several = [];
            }
            Selected = picked.Count == 1 ? picked[0] : null;
            return;
        }
        if (editor is not null)
        {
            // As clicking another login: asked first if the one edited has changes.
            var ids = picked.Select(row => row.Id).ToHashSet();
            AfterEditing(() => ShowSeveral([.. rows.Where(row => ids.Contains(row.Id))]), () => Notify(nameof(Selected)));
            return;
        }
        ShowSeveral(picked);
    }

    /// None is selected in the list shown because you clicked below its last row: it then stays
    /// so as it reloads, rather than picking its first, until you pick one, search or go
    /// elsewhere. The lists of logins, Recently deleted, People and Groups share it, as only
    /// one of them shows.
    private bool nonePicked;

    /// Selects none in the list shown, as a click below its last row does. A login being
    /// edited is left as by clicking another: asked first if it has changes.
    public void Deselect()
    {
        if (editor is not null)
        {
            AfterEditing(Deselect, () => Notify(nameof(Selected)));
            // Meanwhile the list shows the one edited as selected.
            Notify(nameof(Selected));
            return;
        }
        nonePicked = true;
        if (IsDeletedPage)
        {
            SelectDeletedRows([]);
            return;
        }
        if (IsPeoplePage)
        {
            SelectedPerson = null;
            return;
        }
        if (IsGroupsPage)
        {
            SelectedGroup = null;
            return;
        }
        if (several.Count > 0)
        {
            Several = [];
        }
        Selected = null;
    }

    /// What a place's list had selected when it was left: a login or several, or none if you
    /// let them go. `First` when it was only shown for being the list's first.
    private sealed record KeptSelection(IReadOnlyList<string> Logins, bool First);

    /// By place, to bring back on returning to it, as on the Mac. IDs only, never a name, so
    /// they're kept while locked; gone on signing out.
    private readonly Dictionary<string, KeptSelection> keptSelections = [];
    /// The place whose logins the list shows, until what it has selected is noted on leaving.
    private string? listedPlace;
    /// The login selected is only the list's first, shown as nothing else was: it gives way to
    /// what the next place last had selected, as a login you picked doesn't.
    private bool pickedFirst;

    /// The login shown is being used, its row or page clicked or its password copied: from now
    /// on it's one you picked.
    public void KeepSelected() => pickedFirst = false;

    /// A key for the place shown: a folder's ID, or several's; null where no logins are listed.
    private string? PlaceKey()
    {
        if (section is not { } place || !ShowsLogins)
        {
            return null;
        }
        if (place.Kind != NavKind.Folder)
        {
            return place.Kind.ToString();
        }
        IReadOnlyList<string> names = severalFolders.Count > 1 ? severalFolders : [place.Folder ?? ""];
        var ids = folderList.Where(folder => names.Contains(folder.Name)).Select(folder => folder.Id).Order(StringComparer.Ordinal).ToList();
        return ids.Count > 0 ? string.Join(' ', ids) : null;
    }

    /// Notes what the list being left has selected: before anything about the place changes.
    private void NoteSelectionLeft()
    {
        // All logins, gone through by a search started elsewhere, keeps what it had before.
        var passing = section is { Kind: NavKind.AllLogins } && (switchingForSearch || searchStart is not null);
        // A new login being added leaves what was selected before it.
        var one = selected?.Id == LoginEditor.NewLoginId ? selectedBeforeNew : selected?.Id;
        if (listedPlace is { } place && !passing && (several.Count > 1 || one is not null || nonePicked))
        {
            keptSelections[place] = new KeptSelection(
                several.Count > 1 ? [.. several.Select(row => row.Id)] : one is not null ? [one] : [], pickedFirst);
        }
        listedPlace = null;
    }

    private void ForgetSelections()
    {
        keptSelections.Clear();
        listedPlace = null;
    }

    private void ShowSeveral(IReadOnlyList<LoginRow> picked)
    {
        using var _ = BatchChanges();
        pickedFirst = false;
        if (picked.Count < 2)
        {
            Several = [];
            Selected = picked.FirstOrDefault();
            return;
        }
        Several = picked;
        if (selected is not null)
        {
            selected = null;
            ShowDetails();
            Notify(nameof(Selected));
        }
    }

    // MARK: What can be done to them

    /// "3 logins selected".
    public string SeveralTitle => $"{several.Count:N0} logins selected";

    public bool CanShareSeveral => several.Any(row => Manages(row.Item));
    public bool CanMoveSeveral => several.Any(row => CanMove(row.Item));
    /// They're all archived, so Archive is Unarchive, as on the Mac.
    public bool UnarchivesSeveral => several.Count > 0 && several.All(row => row.Item.ArchivedAt is not null);
    public bool CanArchiveSeveral
    {
        get
        {
            var unarchives = UnarchivesSeveral;
            return several.Any(row => CanChange(row.Item) && (row.Item.ArchivedAt is not null) == unarchives);
        }
    }
    public bool CanDeleteSeveral => several.Any(row => CanChange(row.Item));
    public bool CanChangeSeveralIcons => several.Any(row => CanChange(row.Item));

    /// "Delete 3 logins…": those you can change, the others staying.
    public string DeleteSeveralTitle(string ending = "…")
    {
        var count = several.Count(row => CanChange(row.Item));
        return (count == 1 ? "Delete 1 login" : $"Delete {count:N0} logins") + ending;
    }

    /// Who loses them, whether they can come back, and which stay, before deleting them.
    public string DeleteSeveralConsequence(bool keeps)
    {
        var logins = SeveralItems;
        var deletable = logins.Where(CanChange).ToList();
        var shared = deletable.Any(item => item.Folder is not null || item.SharedWithMe
            || item.SharedWith.Length > 0 || item.SharedWithGroups.Length > 0);
        var text = shared ? "They're deleted for everyone who can open them, not just for you." : "Only you have them.";
        text += keeps ? " Recently deleted can bring each back for 30 days." : " Once deleted, they can't be brought back.";
        var viewed = logins.Where(item => !CanChange(item)).ToList();
        if (viewed.Count == 1)
        {
            text += $" “{viewed[0].Name}” stays: you can only view it.";
        }
        else if (viewed.Count > 1)
        {
            text += $" The {viewed.Count} you can only view stay.";
        }
        return text;
    }

    /// What archiving them does, and which stay as they are.
    public string ArchiveSeveralConsequence()
    {
        var archivable = several.Count(row => CanChange(row.Item) && row.Item.ArchivedAt is null);
        var text = archivable == 1
            ? ArchiveConsequence
            : "They leave your lists and search for everyone who has them, and stay in Archive as they are: fields, "
                + "folders, sharing and history. Unarchive brings them back.";
        var left = several.Count - archivable;
        if (left == 1)
        {
            text += " One you can only view, or already archived, stays as it is.";
        }
        else if (left > 1)
        {
            text += $" {left} you can only view, or already archived, stay as they are.";
        }
        return text;
    }

    public int ArchivableCount => several.Count(row => CanChange(row.Item) && row.Item.ArchivedAt is null);

    // MARK: Deleting, archiving and moving them

    /// Deletes them for everyone who can open each, under a dialog with how far it's got,
    /// then selects the login after them. Ones you can only view, and ones someone changed
    /// first, stay, and it says so.
    public async Task DeleteSeveralAsync()
    {
        if (changing || job is not null || !HasSeveral || source is not { } from)
        {
            return;
        }
        string[] ids = [.. several.Select(row => row.Id)];
        var deletable = several.Count(row => CanChange(row.Item));
        var next = NextAfterAll(ids);
        var (ran, result) = await RunJobAsync(from, $"Deleting {Logins((ulong)deletable)}", "Deleted", deletable,
            relay => from.DeleteLogins(ids, relay));
        if (source != from)
        {
            return;
        }
        Several = [];
        selectAfterReload = next;
        await ReloadAsync();
        if (!ran)
        {
            return;
        }
        var stayed = new List<string>();
        if (result.ViewOnly > 0)
        {
            stayed.Add(result.ViewOnly == 1 ? "The one you can only view stayed." : $"The {result.ViewOnly} you can only view stayed.");
        }
        if (result.ChangedFirst > 0)
        {
            stayed.Add($"{result.ChangedFirst} stayed because someone saved a newer version first; check "
                + $"{(result.ChangedFirst == 1 ? "it" : "them")}, then delete again.");
        }
        var deleted = $"Deleted {Logins(result.Deleted)}.";
        if (stayed.Count > 0)
        {
            Message = deleted + " " + string.Join(" ", stayed);
        }
        else
        {
            Noted(deleted, secret: false);
        }
    }

    /// Archives those you can change that aren't archived yet, with why in a few words, for
    /// everyone who has them.
    public async Task ArchiveSeveralAsync(string reason)
    {
        string[] ids = [.. several.Where(row => CanChange(row.Item) && row.Item.ArchivedAt is null).Select(row => row.Id)];
        await ChangeSeveralAsync(ids, leavesList: section?.Kind != NavKind.Archive,
            from => from.ArchiveLogins(ids, reason.Trim()), count => $"Archived {Logins(count)}.", "weren't archived");
    }

    /// Brings those you can change back into use, for everyone who has them.
    public async Task UnarchiveSeveralAsync()
    {
        string[] ids = [.. several.Where(row => CanChange(row.Item) && row.Item.ArchivedAt is not null).Select(row => row.Id)];
        await ChangeSeveralAsync(ids, leavesList: section?.Kind == NavKind.Archive,
            from => from.UnarchiveLogins(ids), count => $"{Logins(count)} back in use.", "weren't brought back");
    }

    /// Archives or unarchives several in one request, then shows the list again: the login
    /// after them selected if they leave it. Says which someone changed first.
    private async Task ChangeSeveralAsync(
        string[] ids, bool leavesList, Func<ILoginSource, uint> change, Func<ulong, string> done, string notDone)
    {
        if (changing || job is not null || ids.Length == 0 || source is not { } from)
        {
            return;
        }
        changing = true;
        var next = leavesList ? NextAfterAll([.. several.Select(row => row.Id)]) : null;
        try
        {
            var count = await Task.Run(() => change(from));
            if (source != from)
            {
                return;
            }
            if (leavesList)
            {
                Several = [];
                selectAfterReload = next;
            }
            await ReloadAsync();
            var left = ids.Length - (int)count;
            if (left > 0)
            {
                Message = done(count) + $" {left} {notDone}: someone changed {(left == 1 ? "it" : "them")} first. "
                    + "Look at them, then try again if you still need to.";
            }
            else
            {
                Noted(done(count), secret: false);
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

    /// Where they can move: your folders you can do more in than view, and no folder, apart
    /// from where all of those you can move are already.
    public IReadOnlyList<MoveTarget> SeveralMoveTargets()
    {
        var movable = SeveralItems.Where(CanMove).ToList();
        if (movable.Count == 0)
        {
            return [];
        }
        // Only exclude a folder when every movable login is already in that exact folder.
        string? soleFolder = movable[0].Folder;
        for (var i = 1; i < movable.Count; i++)
        {
            if (movable[i].Folder != soleFolder)
            {
                soleFolder = "\0";
                break;
            }
        }
        var targets = folderList
            .Where(folder => folder.Role != Role.View && folder.Name != soleFolder)
            .Select(folder => folder.Name)
            .Order(StringComparer.CurrentCultureIgnoreCase)
            .Select(name => new MoveTarget(name))
            .ToList();
        if (soleFolder is not null)
        {
            targets.Add(new MoveTarget(null));
        }
        return targets;
    }

    /// What moving them to `folder` changes for others, to ask about first; null when
    /// nobody but you gains or loses any of them.
    public async Task<string?> MoveSeveralQuestionAsync(string? folder)
    {
        if (source is not { } from)
        {
            return null;
        }
        var moving = SeveralItems.Where(item => CanMove(item) && item.Folder != folder).ToList();
        try
        {
            var after = folder is not null ? await Task.Run(() => from.FolderOthers(folder)) : [];
            var unchanged = true;
            foreach (var old in moving.Select(item => item.Folder).Distinct())
            {
                var before = old is not null ? await Task.Run(() => from.FolderOthers(old)) : [];
                unchanged &= before.SetEquals(after);
            }
            if (unchanged)
            {
                return null;
            }
        }
        catch (Exception)
        {
            // Who's in them can't be found out: asked, to be safe.
        }
        var lines = new List<string>();
        if (moving.Any(item => item.Folder is not null))
        {
            lines.Add("Whoever has them only through their folders loses them, and their passwords go on their To Change list.");
        }
        lines.Add(folder is not null
            ? $"Everyone in “{folder}” gets them. People and groups they're shared with directly keep them."
            : "Then only you have them, and the people and groups they're shared with directly.");
        return string.Join(" ", lines);
    }

    /// Moves those you can move to `folder`, or out of folders as yours (null), under a
    /// dialog with how far it's got. Those the list shown still has stay selected.
    public async Task MoveSeveralAsync(string? folder)
    {
        if (changing || job is not null || !HasSeveral || source is not { } from)
        {
            return;
        }
        var moving = SeveralItems.Where(item => CanMove(item) && item.Folder != folder).ToList();
        if (moving.Count == 0)
        {
            return;
        }
        var next = NextAfterAll([.. several.Select(row => row.Id)]);
        var (ran, summary) = await RunJobAsync(from, $"Moving {Logins((ulong)moving.Count)}", "Moved", moving.Count, relay =>
        {
            uint moved = 0, changedFirst = 0;
            ulong done = 0;
            foreach (var chunk in moving.Select(item => item.Id).Chunk(100))
            {
                var batch = from.MoveLogins(chunk, folder);
                moved += batch.Moved;
                changedFirst += batch.ChangedFirst;
                done += (ulong)chunk.Length;
                relay.Advanced(done, (ulong)moving.Count);
            }
            return (Moved: moved, ChangedFirst: changedFirst);
        });
        if (source != from)
        {
            return;
        }
        selectAfterReload = next;
        await ReloadAsync();
        if (!ran)
        {
            return;
        }
        var destination = folder is null ? "No folder" : $"“{folder}”";
        if (summary.ChangedFirst > 0)
        {
            var left = summary.ChangedFirst == 1 ? "1 wasn't" : $"{summary.ChangedFirst} weren't";
            var prefix = summary.Moved > 0 ? $"Moved {Logins(summary.Moved)} to {destination}. " : "";
            Message = $"{prefix}{left} moved: someone saved newer versions first; check "
                + $"{(summary.ChangedFirst == 1 ? "it" : "them")}, then move again.";
        }
        else
        {
            Noted($"Moved {Logins(summary.Moved > 0 ? summary.Moved : (ulong)moving.Count)} to {destination}.", secret: false);
        }
    }

    // MARK: Sharing them

    /// Whom they can go to: the team's approved people other than you, then its groups.
    public async Task<(IReadOnlyList<ShareTarget> Targets, bool AnyoneElse)> SeveralShareTargetsAsync()
    {
        if (source is not { } from)
        {
            return ([], false);
        }
        var team = await Task.Run(from.TeamMembers);
        var meId = me?.UserId;
        var people = team.People
            .Where(person => person.UserId != meId)
            .OrderBy(person => person.Name, StringComparer.CurrentCultureIgnoreCase)
            .Select(person => new ShareTarget(ShareWith.Person(person.UserId), person.Name, IsGroup: false));
        var groups = team.Groups
            .OrderBy(group => group.Name, StringComparer.CurrentCultureIgnoreCase)
            .Select(group => new ShareTarget(ShareWith.GroupNamed(group.Name), group.Name, IsGroup: true));
        return ([.. people, .. groups], team.People.Any(person => person.UserId != meId));
    }

    /// Why a login stays as it is when shared with `target`, if it does, as the core decides
    /// it: only its managers share it, and one they have directly already stays.
    public static string? ShareStays(ItemSummary item, ShareTarget? target)
    {
        if (item.Role == Role.View)
        {
            return "You can only view it";
        }
        if (item.Role == Role.Edit)
        {
            return "You can't share it";
        }
        if (target is null)
        {
            return null;
        }
        var has = target.IsGroup
            ? item.SharedWithGroups.Contains(target.Name)
            : item.Owner == target.Name || item.SharedWith.Contains(target.Name);
        return has ? "Already has it" : null;
    }

    /// The logins selected, each with why it stays as it is when shared with `target`.
    public IReadOnlyList<(LoginRow Row, string? Stays)> SeveralToShare(ShareTarget? target) =>
        [.. several.Select(row => (row, ShareStays(row.Item, target)))];

    /// Shares them with someone or a group, under a dialog with how far it's got. Ones you
    /// don't manage, or that they have already, stay as they are.
    public async Task ShareSeveralAsync(ShareTarget target, Role role)
    {
        if (changing || job is not null || !HasSeveral || source is not { } from)
        {
            return;
        }
        string[] ids = [.. several.Select(row => row.Id)];
        var shareable = several.Count(row => ShareStays(row.Item, target) is null);
        var (ran, result) = await RunJobAsync(from, $"Sharing {Logins((ulong)shareable)}", "Shared", shareable,
            relay => from.ShareLogins(ids, target.With, role, relay));
        if (source != from)
        {
            return;
        }
        await ReloadAsync();
        if (!ran)
        {
            return;
        }
        var shared = $"Shared {Logins(result.Shared)} with {target.Name}.";
        if (result.ChangedFirst > 0)
        {
            var left = result.ChangedFirst == 1 ? "1 wasn't" : $"{result.ChangedFirst} weren't";
            Message = $"{shared} {left} shared: others kept saving newer versions, so share "
                + $"{(result.ChangedFirst == 1 ? "it" : "them")} again.";
        }
        else
        {
            Noted(shared, secret: false);
        }
    }

    // MARK: Their icons

    private IconChange? iconChange;
    /// Their icons changing, from the Icon menu: what it's doing and how far it's got.
    public IconChange? IconChanging
    {
        get => iconChange;
        private set => Set(ref iconChange, value);
    }

    private CancellationTokenSource? iconStop;

    /// What Use site icons does, for its tooltip, as the Mac says it.
    public const string UseSiteIconsTip = "Uses the icon another of your logins keeps for each site, or else fetches it from the website";

    /// Whether a login can take its website's icon: you can change it, it has a website, and
    /// it doesn't keep a picture yet.
    public static bool CanUseSiteIcon(ItemSummary item) =>
        CanChange(item) && item.TileImageId.Length == 0 && item.Url.Trim().Length > 0;

    /// Whether a login's tile can go back to its letter: it has a colour, symbol, emoji or
    /// picture of its own.
    public static bool CanResetIcon(ItemSummary item) =>
        CanChange(item) && !(item.TileColor.Length == 0 && item.TileIcon.Length == 0 && item.TileImageId.Length == 0);

    public bool CanUseSeveralSiteIcons => several.Any(row => CanUseSiteIcon(row.Item));
    public bool CanResetSeveralIcons => several.Any(row => CanResetIcon(row.Item));

    /// Gives them their site's icon: each site fetched once, from the site only, four at a
    /// time, and each login saved as its icon arrives. One note at the end names any site
    /// that gave none.
    public async Task UseSiteIconsAsync()
    {
        if (iconStop is not null || source is not { } from || !await TakesPicturesAsync("Site icons"))
        {
            return;
        }
        string[] ids = [.. several.Where(row => CanUseSiteIcon(row.Item)).Select(row => row.Id)];
        if (ids.Length == 0)
        {
            return;
        }
        WebsiteIconJob[] jobs;
        try
        {
            jobs = await Task.Run(() => from.WebsiteIconJobs(ids));
        }
        catch (Exception error)
        {
            Message = Describe(error);
            return;
        }
        var total = jobs.Sum(each => each.ItemIds.Length);
        if (total == 0)
        {
            return;
        }
        var stop = iconStop = new CancellationTokenSource();
        IconChanging = new IconChange("Getting site icons", 0, total);
        var pending = new Queue<WebsiteIconJob>(jobs);
        var fetching = new Dictionary<Task<byte[]?>, WebsiteIconJob>();
        void Start()
        {
            while (fetching.Count < 4 && pending.TryDequeue(out var next))
            {
                var site = next;
                var icon = site.Saved is { Length: > 0 } saved ? Task.FromResult<byte[]?>(saved) : Task.Run(() =>
                {
                    try
                    {
                        return from.FetchWebsiteIcon(site.Url) is { Length: > 0 } png ? png : null;
                    }
                    catch (Exception)
                    {
                        return (byte[]?)null;
                    }
                });
                fetching[icon] = site;
            }
        }
        var got = 0;
        var changedFirst = 0;
        var without = new List<string>();
        string? problem = null;
        Start();
        while (fetching.Count > 0 && !stop.IsCancellationRequested && problem is null)
        {
            var arrived = await Task.WhenAny(fetching.Keys);
            var site = fetching[arrived];
            fetching.Remove(arrived);
            var icon = await arrived;
            if (source != from)
            {
                return;
            }
            if (icon is null)
            {
                without.Add(site.Site);
                AdvanceIcons(site.ItemIds.Length);
            }
            else
            {
                foreach (var chunk in site.ItemIds.Chunk(100))
                {
                    if (stop.IsCancellationRequested)
                    {
                        break;
                    }
                    try
                    {
                        var updates = chunk.Select(id => new TileImageUpdate(id, icon)).ToArray();
                        var outcome = await Task.Run(() => from.SetTileImages(updates));
                        got += (int)(outcome.Changed + outcome.Unchanged);
                        changedFirst += (int)outcome.ChangedFirst;
                    }
                    catch (Exception error)
                    {
                        problem = Describe(error);
                        break;
                    }
                    AdvanceIcons(chunk.Length);
                }
            }
            Start();
        }
        var notes = new List<string>();
        if (without.Count > 0)
        {
            var sites = Sites(without);
            notes.Add(got == 0
                ? $"Couldn't get {(without.Count == 1 ? "an icon" : "icons")} from {sites}."
                : $"Got {(got == 1 ? "a site icon for 1 login" : $"site icons for {got} logins")}, but none from {sites}.");
        }
        await IconsDoneAsync(from, changedFirst, problem, notes);
    }

    /// Puts one picture, pasted, on all their tiles, as for several logins of a site that
    /// won't give its icon: drawn once as a login keeps it, then saved in each.
    public async Task PutPictureAsync(BitmapSource picture)
    {
        if (iconStop is not null || source is not { } from || !await TakesPicturesAsync("Pictures on tiles"))
        {
            return;
        }
        string[] ids = [.. several.Where(row => CanChange(row.Item)).Select(row => row.Id)];
        if (ids.Length == 0)
        {
            return;
        }
        byte[] png;
        try
        {
            png = await TilePictureAsync(picture);
        }
        catch (Exception error)
        {
            Message = $"That picture can't be used: {Describe(error)}.";
            return;
        }
        await SaveTilesInBatchesAsync(from, ids, "Putting the picture on them",
            chunk => from.SetTileImages([.. chunk.Select(id => new TileImageUpdate(id, png))]));
    }

    /// Puts their tiles back to their letter on the automatic colour.
    public async Task ResetIconsAsync()
    {
        if (iconStop is not null || source is not { } from)
        {
            return;
        }
        string[] ids = [.. several.Where(row => CanResetIcon(row.Item)).Select(row => row.Id)];
        if (ids.Length > 0)
        {
            await SaveTilesInBatchesAsync(from, ids, "Resetting icons", from.ResetTiles);
        }
    }

    /// Stops changing icons: those already changed keep their new icon.
    public void StopChangingIcons()
    {
        if (iconStop is { } stop && iconChange is { Stopping: false } now)
        {
            stop.Cancel();
            IconChanging = now with { Stopping = true };
        }
    }

    private async Task SaveTilesInBatchesAsync(
        ILoginSource from, string[] ids, string doing, Func<string[], ChangedLogins> saveBatch)
    {
        var stop = iconStop = new CancellationTokenSource();
        IconChanging = new IconChange(doing, 0, ids.Length);
        var changedFirst = 0;
        string? problem = null;
        foreach (var chunk in ids.Chunk(100))
        {
            if (stop.IsCancellationRequested)
            {
                break;
            }
            try
            {
                var summary = await Task.Run(() => saveBatch(chunk));
                changedFirst += (int)summary.ChangedFirst;
            }
            catch (Exception error)
            {
                problem = Describe(error);
                break;
            }
            if (source != from)
            {
                return;
            }
            AdvanceIcons(chunk.Length);
        }
        await IconsDoneAsync(from, changedFirst, problem, []);
    }

    private void AdvanceIcons(int step = 1)
    {
        if (iconChange is { } now)
        {
            IconChanging = now with { Done = Math.Min(now.Total, now.Done + step) };
        }
    }

    /// Shows the list again with their new icons, and says what didn't change.
    private async Task IconsDoneAsync(ILoginSource from, int changedFirst, string? problem, List<string> notes)
    {
        iconStop = null;
        IconChanging = null;
        if (source != from)
        {
            return;
        }
        await ReloadAsync();
        if (changedFirst > 0)
        {
            notes.Add(changedFirst == 1
                ? "1 kept its icon: someone saved a newer version first."
                : $"{changedFirst} kept their icons: someone saved newer versions first.");
        }
        if (problem is not null)
        {
            notes.Add(problem);
        }
        if (notes.Count > 0)
        {
            Message = string.Join(" ", notes);
        }
    }

    /// Whether the server keeps pictures on tiles (0.27.0 and later); if not, says so.
    private async Task<bool> TakesPicturesAsync(string what)
    {
        if ((await AbilitiesAsync()).WebsiteIcons)
        {
            return true;
        }
        Message = $"{what} need your team's server on Keystead 0.27.0 or later. Ask whoever runs it to update it.";
        return false;
    }

    /// "github.com, gitlab.com and 3 others".
    private static string Sites(List<string> sites) => sites.Count <= 3
        ? Joined(sites)
        : string.Join(", ", sites.Take(2)) + $" and {sites.Count - 2} others";

    // MARK: Jobs

    /// Runs a job on several logins under its dialog, with how far it's got; it can't stop
    /// part way. Says what stopped it, if anything did: then it didn't run to the end.
    private async Task<(bool Ran, T Result)> RunJobAsync<T>(
        ILoginSource from, string title, string past, int total, Func<JobRelay, T> work)
    {
        var dispatcher = System.Windows.Application.Current.Dispatcher;
        var relay = new JobRelay((done, count) => dispatcher.BeginInvoke(() =>
        {
            // Not after it's over: the last report can arrive late.
            if (job is not null && source == from)
            {
                Job = job with { Done = done, Total = count };
            }
        }));
        changing = true;
        Job = new ProgressJob(title, past, 0, (ulong)total, CanStop: false);
        try
        {
            return (true, await Task.Run(() => work(relay)));
        }
        catch (Exception error)
        {
            if (source == from)
            {
                Message = Describe(error);
            }
            return (false, default!);
        }
        finally
        {
            Job = null;
            changing = false;
        }
    }

    /// The login after the last of these in the list that isn't one of them, or else the one
    /// before the first, to select once they leave it.
    private string? NextAfterAll(IReadOnlyCollection<string> ids)
    {
        var leaving = ids.ToHashSet();
        var indexes = rows.Select((row, index) => (row, index)).Where(pair => leaving.Contains(pair.row.Id))
            .Select(pair => pair.index).ToList();
        if (indexes.Count == 0)
        {
            return null;
        }
        var after = rows.Skip(indexes.Max() + 1).FirstOrDefault(row => !leaving.Contains(row.Id));
        return after?.Id ?? rows.Take(indexes.Min()).LastOrDefault(row => !leaving.Contains(row.Id))?.Id;
    }

    private void ForgetSeveral()
    {
        iconStop?.Cancel();
        iconStop = null;
        IconChanging = null;
        Several = [];
    }
}

#if DEBUG
internal sealed partial class AppModel
{
    /// Their icons changing part way, for a snapshot of the pane.
    public void ShowDemoIconChange() => IconChanging = new IconChange("Getting site icons", 2, 5);
}
#endif

/// Several logins' icons changing: what it's doing, `Done` of `Total`, and whether Stop was
/// clicked (what's under way finishes, then nothing more is saved).
internal sealed record IconChange(string Doing, int Done, int Total, bool Stopping = false);
