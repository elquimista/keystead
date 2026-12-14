using System.Collections.ObjectModel;
using Keystead.Core;

namespace Keystead;

/// Recently deleted, as on the Mac: logins deleted in the last 30 days, fetched from the
/// server when it's shown and after a sync while it is. Recover brings one back for everyone
/// who had it; Delete… deletes it for good, and Delete all… everything there.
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
    public bool ShowsLogins => !IsAccountPage && !IsDeletedPage;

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
            selectedDeleted = value;
            ShowDeletedDetails();
            Notify(nameof(SelectedDeleted));
        }
    }

    private string deletedSearch = "";
    /// Recently deleted searches its own list, as on the Mac.
    public string DeletedSearch
    {
        get => deletedSearch;
        set
        {
            Set(ref deletedSearch, value);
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

    private PurgeJob? job;
    /// Delete all… under way: how far it's got, for its dialog.
    public PurgeJob? Job
    {
        get => job;
        private set => Set(ref job, value);
    }

    private JobRelay? running;

    /// Everything in Recently deleted, whatever's searched: what Delete all… deletes.
    public IReadOnlyList<DeletedLogin> AllDeleted => deletedLogins;
    public bool HasDeleted => deletedLogins.Length > 0;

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
        deletedLoaded = true;
        RefilterDeleted();
    }

    private void RefilterDeleted()
    {
        var words = deletedSearch.Split(' ', StringSplitOptions.RemoveEmptyEntries | StringSplitOptions.TrimEntries);
        var keep = selectDeletedAfter ?? selectedDeleted?.Id;
        selectDeletedAfter = null;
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
        SelectedDeleted = newRows.FirstOrDefault(row => row.Id == keep) ?? newRows.FirstOrDefault();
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

    /// Deletes everything in Recently deleted for good, as Finder's Empty Trash does: its
    /// dialog shows how far it's got, logins leave the list as they go, and Stop stops it
    /// after the request under way. Stops at the first that fails and says why; the ones
    /// before it are gone.
    public async Task PurgeAllAsync()
    {
        if (deletedBusy || job is not null || source is not { } from || deletedLogins.Length == 0)
        {
            return;
        }
        var ids = deletedLogins.Select(login => login.ItemId).ToArray();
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
        Job = new PurgeJob(0, (ulong)ids.Length, Stopping: false);
        try
        {
            var went = await Task.Run(() => from.PurgeLogins(ids, relay));
            if (source == from)
            {
                Noted(went == 1 ? "Deleted 1 login for good." : $"Deleted {went:N0} logins for good.", secret: false);
            }
        }
        catch (Exception error)
        {
            if (source == from)
            {
                Message = Describe(error);
            }
        }
        finally
        {
            running = null;
            Job = null;
        }
        await ReloadDeletedAsync();
    }

    /// Stops Delete all… after the request under way.
    public void StopJob()
    {
        if (running is { } relay && job is { Stopping: false } now)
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
        SelectedDeleted = null;
        DeletedRows = [];
        DeletedCountText = "";
        DeletedEmptyText = "";
    }
}

#if DEBUG
internal sealed partial class AppModel
{
    /// Delete all… part way, for a snapshot of its dialog.
    public void ShowDemoJob() => Job = new PurgeJob(2, 5, Stopping: false);
}
#endif

/// How far Delete all… has got: `Done` of `Total` logins gone.
internal sealed record PurgeJob(ulong Done, ulong Total, bool Stopping);

/// Hears how far a job in the core has got, on the thread doing it, and tells it to stop.
internal sealed class JobRelay(Action<ulong, ulong> report) : JobProgress
{
    private volatile bool stopped;

    public void Stop() => stopped = true;

    public bool Advanced(ulong done, ulong total)
    {
        report(done, total);
        return !stopped;
    }
}
