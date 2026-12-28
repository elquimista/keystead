using System.Collections.ObjectModel;
using Keystead.Core;

namespace Keystead;

/// Recently deleted, as on the Mac: logins deleted in the last 30 days, fetched from the
/// server when it's shown and after a sync while it is. Recover brings one back for everyone
/// who had it, or several selected together; Delete… deletes it or them for good, and
/// Delete all… everything there.
internal sealed partial class AppModel
{
    private DeletedLogin[] deletedLogins = [];
    /// Recently deleted has been fetched since unlocking.
    private bool deletedLoaded;
    /// Why it couldn't be fetched the last time, if it couldn't.
    private string deletedProblem = "";
    private string? selectDeletedAfter;

    public bool IsDeletedPage => section?.Kind == NavKind.RecentlyDeleted;
    /// The list and the selected login are shown: not the account page or Recently deleted.
    public bool ShowsLogins => !IsAccountPage && !IsDeletedPage && !IsPeoplePage && !IsGroupsPage;

    public ObservableCollection<DetailRow> DeletedDetails { get; } = [];

    private IReadOnlyList<DeletedRow> deletedRows = [];
    public IReadOnlyList<DeletedRow> DeletedRows
    {
        get => deletedRows;
        private set => Set(ref deletedRows, value);
    }

    private DeletedRow? selectedDeleted;
    public DeletedRow? SelectedDeleted
    {
        get => selectedDeleted;
        set
        {
            if (selectedDeleted == value)
            {
                return;
            }
            if (value is not null && IsDeletedPage)
            {
                nonePicked = false;
            }
            selectedDeleted = value;
            ShowDeletedDetails();
            Notify(nameof(SelectedDeleted));
        }
    }

    private IReadOnlyList<DeletedRow> severalDeleted = [];
    /// The deleted logins selected together, in the list's order: none, or two or more.
    public IReadOnlyList<DeletedRow> SeveralDeleted
    {
        get => severalDeleted;
        private set => Set(ref severalDeleted, value);
    }

    /// What the list has selected: one shows on its own, several what can be done to them.
    public void SelectDeletedRows(IReadOnlyList<DeletedRow> picked)
    {
        if (picked.Count > 1)
        {
            nonePicked = false;
            SeveralDeleted = picked;
            SelectedDeleted = null;
            return;
        }
        SeveralDeleted = [];
        SelectedDeleted = picked.Count == 1 ? picked[0] : null;
    }

    private string deletedSearch = "";
    /// Recently deleted searches its own list, as on the Mac.
    public string DeletedSearch
    {
        get => deletedSearch;
        set
        {
            Set(ref deletedSearch, value);
            nonePicked = false;
            RefilterDeleted();
        }
    }

    private string deletedCountText = "";
    public string DeletedCountText
    {
        get => deletedCountText;
        private set => Set(ref deletedCountText, value);
    }

    private string deletedEmptyText = "";
    public string DeletedEmptyText
    {
        get => deletedEmptyText;
        private set => Set(ref deletedEmptyText, value);
    }

    private bool deletedBusy;
    /// Recovering a login or deleting one for good, with the server.
    public bool DeletedBusy
    {
        get => deletedBusy;
        private set => Set(ref deletedBusy, value);
    }

    private ProgressJob? job;
    /// A job on several logins under way, such as Delete all…: how far it's got, for its
    /// dialog.
    public ProgressJob? Job
    {
        get => job;
        private set => Set(ref job, value);
    }

    private JobRelay? running;

    /// Everything in Recently deleted, whatever's searched: what Delete all… deletes.
    public IReadOnlyList<DeletedLogin> AllDeleted => deletedLogins;
    public bool HasDeleted => deletedLogins.Length > 0;

    private bool fetchingDeleted;
    /// Recently deleted is shown and known to be empty, not still on its way from the server.
    public bool ShowsNoneDeleted => IsDeletedPage && !fetchingDeleted && !HasDeleted;

    /// "12/3/2026", in this PC's format, from seconds since 1970.
    public static string Day(long seconds) => DateTimeOffset.FromUnixTimeSeconds(seconds).LocalDateTime.ToString("d");

    /// Fetches Recently deleted again, keeping the selected login if it's still there. If the
    /// server can't be asked, what's shown stays, and an empty list says why.
    public async Task ReloadDeletedAsync()
    {
        // Delete all… takes logins off the list as they go; it fetches again when it's done.
        if (source is not { } from || job is not null)
        {
            return;
        }
        fetchingDeleted = true;
        try
        {
            var fetched = await Task.Run(from.DeletedLogins);
            if (source != from || job is not null)
            {
                return;
            }
            keepsDeleted = fetched is not null;
            deletedLogins = fetched ?? [];
            deletedProblem = "";
        }
        catch (Exception error)
        {
            if (source != from)
            {
                return;
            }
            deletedProblem = Describe(error);
        }
        finally
        {
            fetchingDeleted = false;
        }
        deletedLoaded = true;
        RefilterDeleted();
    }

    private void RefilterDeleted()
    {
        var words = deletedSearch.Split(' ', StringSplitOptions.RemoveEmptyEntries | StringSplitOptions.TrimEntries);
        var keep = selectDeletedAfter ?? selectedDeleted?.Id;
        selectDeletedAfter = null;
        var severalIds = severalDeleted.Select(row => row.Id).ToHashSet();
        var newRows = deletedLogins
            .Where(login => words.All(word => Matches(login, word)))
            .Select(login => new DeletedRow(login))
            .ToList();
        DeletedRows = newRows;
        DeletedCountText = !deletedLoaded ? "" : newRows.Count == 1 ? "1 login" : $"{newRows.Count:N0} logins";
        DeletedEmptyText = !deletedLoaded ? ""
            : words.Length > 0 ? $"No deleted logins match “{deletedSearch.Trim()}”"
            : deletedProblem.Length > 0 ? $"Couldn't get Recently deleted from the server ({deletedProblem})."
            : keepsDeleted == false
                ? "Your server keeps no deleted logins. Once it's on 0.9.0 or later, logins deleted from then on "
                    + "stay here for 30 days, ready to bring back."
            : "Logins deleted in the last 30 days show up here, ready to bring back.";
        // Several selected stay selected, those still listed.
        var still = severalIds.Count > 1 ? newRows.Where(row => severalIds.Contains(row.Id)).ToList() : [];
        if (still.Count > 1)
        {
            SelectDeletedRows(still);
            return;
        }
        SeveralDeleted = [];
        SelectedDeleted = newRows.FirstOrDefault(row => row.Id == (still.FirstOrDefault()?.Id ?? keep))
            ?? (nonePicked && IsDeletedPage ? null : newRows.FirstOrDefault());
    }

    private static bool Matches(DeletedLogin login, string word) =>
        login.Name.Contains(word, StringComparison.CurrentCultureIgnoreCase)
        || login.Username.Contains(word, StringComparison.CurrentCultureIgnoreCase)
        || (login.Folder ?? "").Contains(word, StringComparison.CurrentCultureIgnoreCase)
        || login.DeletedBy.Contains(word, StringComparison.CurrentCultureIgnoreCase);

    private void ShowDeletedDetails()
    {
        DeletedDetails.Clear();
        if (selectedDeleted?.Login is not { } login)
        {
            return;
        }
        // Without buttons: it can't be copied from until it's back.
        var rows = new List<DetailRow>();
        if (login.Username.Length > 0)
        {
            rows.Add(new(DetailKind.Username, "Username", login.Username));
        }
        rows.Add(new(DetailKind.Folder, "Folder", login.Folder ?? "None"));
        rows.Add(new(DetailKind.Description, "Kept until", Day(login.KeptUntil)));
        rows[0].ShowsDivider = false;
        foreach (var row in rows)
        {
            DeletedDetails.Add(row);
        }
    }

    /// Brings the selected login back for everyone who had it, as it was, and shows it where
    /// it is now. If someone saved a newer version first, nothing changes, and it says so.
    public async Task RecoverSelectedAsync()
    {
        if (deletedBusy || job is not null || selectedDeleted is not { } row || source is not { } from)
        {
            return;
        }
        DeletedBusy = true;
        try
        {
            var outcome = await Task.Run(() => from.UndeleteLogin(row.Id));
            if (source != from)
            {
                return;
            }
            await ReloadAsync();
            if (outcome is SaveOutcome.Conflict conflict)
            {
                Message = ConflictNote(conflict, "it wasn't brought back");
                await ReloadDeletedAsync();
                return;
            }
            deletedLogins = deletedLogins.Where(login => login.ItemId != row.Id).ToArray();
            RefilterDeleted();
            Noted($"Recovered “{row.Name}”.", secret: false);
            ShowLogin(row.Id);
        }
        catch (Exception error)
        {
            Message = Describe(error);
        }
        finally
        {
            DeletedBusy = false;
        }
    }

    /// Deletes the selected login for good, then selects the next, as Mail does.
    public async Task PurgeSelectedAsync()
    {
        if (deletedBusy || job is not null || selectedDeleted is not { } row || source is not { } from)
        {
            return;
        }
        DeletedBusy = true;
        var index = deletedRows.ToList().FindIndex(other => other.Id == row.Id);
        var next = index + 1 < deletedRows.Count ? deletedRows[index + 1].Id : index > 0 ? deletedRows[index - 1].Id : null;
        try
        {
            await Task.Run(() => from.PurgeLogin(row.Id));
            if (source != from)
            {
                return;
            }
            Noted($"Deleted “{row.Name}” for good.", secret: false);
            if (selectedDeleted?.Id == row.Id)
            {
                selectDeletedAfter = next;
            }
            deletedLogins = deletedLogins.Where(login => login.ItemId != row.Id).ToArray();
            RefilterDeleted();
        }
        catch (Exception error)
        {
            Message = Describe(error);
        }
        finally
        {
            DeletedBusy = false;
        }
        await ReloadDeletedAsync();
    }

    /// Deletes everything in Recently deleted for good, as Finder's Empty Trash does: those
    /// asked about, not one that came since.
    public Task PurgeAllAsync(IReadOnlyList<DeletedLogin> all) => PurgeManyAsync([.. all.Select(login => login.ItemId)]);

    /// Deletes the logins selected together for good.
    public Task PurgeSeveralAsync() => PurgeManyAsync([.. severalDeleted.Select(row => row.Id)]);

    /// Deletes these logins in Recently deleted for good: its dialog shows how far it's got,
    /// logins leave the list as they go, and Stop stops it after the request under way. Stops
    /// at the first that fails and says why; the ones before it are gone.
    private async Task PurgeManyAsync(string[] ids)
    {
        if (deletedBusy || job is not null || source is not { } from || ids.Length == 0)
        {
            return;
        }
        var (ran, count) = await RunDeletedJobAsync(from, ids, "Deleting logins for good", "Deleted",
            relay => from.PurgeLogins(ids, relay));
        if (ran && source == from)
        {
            Noted(count == 1 ? "Deleted 1 login for good." : $"Deleted {count:N0} logins for good.", secret: false);
        }
        await ReloadDeletedAsync();
    }

    /// Recovers the logins selected together for everyone who had them, as Recover does one,
    /// many to a request with a 0.19.0 server. They leave the list as they go, under a dialog
    /// with how far it's got and Stop; it says which stayed, and why.
    public async Task RecoverSeveralAsync()
    {
        string[] ids = [.. severalDeleted.Select(row => row.Id)];
        if (deletedBusy || job is not null || source is not { } from || ids.Length == 0)
        {
            return;
        }
        var (ran, result) = await RunDeletedJobAsync(from, ids, "Recovering logins", "Recovered",
            relay => from.UndeleteLogins(ids, relay));
        if (source != from)
        {
            return;
        }
        await ReloadAsync();
        await ReloadDeletedAsync();
        if (!ran)
        {
            return;
        }
        var stayed = new List<string>();
        if (result.ChangedFirst > 0)
        {
            stayed.Add($"{result.ChangedFirst} stayed as someone saved a newer version first.");
        }
        if (result.Gone > 0)
        {
            stayed.Add($"{result.Gone} weren't in Recently deleted any more: someone recovered them or deleted them for good.");
        }
        var recovered = $"Recovered {Logins(result.BroughtBack)}.";
        if (stayed.Count > 0)
        {
            Message = recovered + " " + string.Join(" ", stayed);
        }
        else
        {
            Noted(recovered, secret: false);
        }
    }

    /// Runs a job on logins in Recently deleted under its dialog, each leaving the list as
    /// it's done. Says what stopped it, if anything did: then it didn't run to the end.
    private async Task<(bool Ran, T Result)> RunDeletedJobAsync<T>(
        ILoginSource from, string[] ids, string title, string past, Func<JobRelay, T> work)
    {
        var dispatcher = System.Windows.Application.Current.Dispatcher;
        var relay = new JobRelay((done, total) => dispatcher.BeginInvoke(() =>
        {
            // Not after it's over: the last report can arrive late.
            if (job is null || source != from)
            {
                return;
            }
            Job = job with { Done = done, Total = total };
            var gone = ids.Take((int)Math.Min(done, (ulong)ids.Length)).ToHashSet();
            deletedLogins = deletedLogins.Where(login => !gone.Contains(login.ItemId)).ToArray();
            RefilterDeleted();
        }));
        running = relay;
        Job = new ProgressJob(title, past, 0, (ulong)ids.Length, CanStop: true);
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
            running = null;
            Job = null;
        }
    }

    /// "1 login", "3 logins".
    internal static string Logins(ulong count) => count == 1 ? "1 login" : $"{count:N0} logins";

    /// Stops the job under way after the request it's making, if it can stop part way.
    public void StopJob()
    {
        if (running is { } relay && job is { Stopping: false, CanStop: true } now)
        {
            relay.Stop();
            Job = now with { Stopping = true };
        }
    }

    /// Locking: Recently deleted is fetched again next time.
    private void ForgetDeleted()
    {
        running?.Stop();
        running = null;
        Job = null;
        deletedLogins = [];
        deletedLoaded = false;
        deletedProblem = "";
        selectDeletedAfter = null;
        deletedSearch = "";
        Notify(nameof(DeletedSearch));
        SeveralDeleted = [];
        SelectedDeleted = null;
        DeletedRows = [];
        DeletedCountText = "";
        DeletedEmptyText = "";
    }
}

#if DEBUG
internal sealed partial class AppModel
{
    /// Delete all… part way, for a snapshot of its dialog; or deleting several selected, which
    /// can't stop part way.
    public void ShowDemoJob(bool canStop = true) => Job = canStop
        ? new ProgressJob("Deleting logins for good", "Deleted", 2, 5, CanStop: true)
        : new ProgressJob("Deleting 3 logins", "Deleted", 1, 3, CanStop: false);
}
#endif

/// How far a job on several logins has got, for its dialog: what it's doing, `Done` of
/// `Total` logins, said as `Past` ("Deleted 2 of 5 logins"), and whether Stop can stop it.
internal sealed record ProgressJob(string Title, string Past, ulong Done, ulong Total, bool CanStop, bool Stopping = false);

/// Hears how far a job in the core has got, on the thread doing it, and tells it to stop.
internal sealed class JobRelay(Action<ulong, ulong> report) : JobProgress
{
    private volatile bool stopped;

    public void Stop() => stopped = true;

    public bool Stopped => stopped;

    public bool Advanced(ulong done, ulong total)
    {
        report(done, total);
        return !stopped;
    }
}
