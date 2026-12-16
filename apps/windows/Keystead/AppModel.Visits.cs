using System.Windows.Threading;
using Keystead.Core;

namespace Keystead;

/// Back and forward through the logins shown, each in the place it was shown in, as the
/// Mac's View › Back and Forward go and File Explorer goes back through folders. Every login
/// shown on its own is a step, however it came to be: a click in the list, a related login
/// followed, quick search.
internal sealed partial class AppModel
{
    /// A login shown on its own, and the place it was shown in.
    private sealed record Visit(string Login, NavEntry Place);

    private const int MostVisits = 100;
    /// The steps, oldest first, at most `MostVisits`.
    private readonly List<Visit> visits = [];
    /// The step shown, or the one last shown while something else is, such as a person;
    /// -1 before any.
    private int visitIndex = -1;
    private bool visitPending;

    /// The login shown on its own in a place that lists it: what's a step.
    private Visit? ShownVisit =>
        Phase == Phase.Unlocked && ShowsLogins && severalFolders.Count < 2 && several.Count == 0
            && selected is { } row && row.Id != LoginEditor.NewLoginId && section is { } place
            && Find(row.Id) is { } item && Lists(item, place)
            ? new Visit(row.Id, place)
            : null;

    /// Notes the login shown as a step once what a change selects has settled: a place
    /// switched to picks its own login after the switch.
    private void NoteVisitSoon()
    {
        if (visitPending)
        {
            return;
        }
        if (System.Windows.Application.Current?.Dispatcher is not { } dispatcher)
        {
            NoteVisit();
            return;
        }
        visitPending = true;
        dispatcher.BeginInvoke(DispatcherPriority.Background, NoteVisit);
    }

    private void NoteVisit()
    {
        visitPending = false;
        // Not while the question about a login's changes is up: Cancel undoes the click that
        // asked.
        if (leaving is null && ShownVisit is { } shown)
        {
            if (visitIndex >= 0 && visitIndex < visits.Count && visits[visitIndex].Login == shown.Login)
            {
                // The same login, perhaps in another place that lists it.
                visits[visitIndex] = shown;
            }
            else
            {
                // A step taken after going back drops those that were ahead, as in a browser.
                visits.RemoveRange(visitIndex + 1, visits.Count - visitIndex - 1);
                visits.Add(shown);
                if (visits.Count > MostVisits)
                {
                    visits.RemoveRange(0, visits.Count - MostVisits);
                }
                visitIndex = visits.Count - 1;
            }
        }
        Notify(nameof(CanGoBack));
        Notify(nameof(CanGoForward));
    }

    /// Whether a step's login is still there to show, other than the one shown: not deleted,
    /// and still yours to open.
    private bool CanShow(Visit visit, string? shown) => visit.Login != shown && Find(visit.Login) is not null;

    /// Where Back goes: the step before the login shown, or the one last shown while
    /// something else is (a person, several logins, none). Logins gone since are passed over.
    private int? BackStep
    {
        get
        {
            if (visitIndex < 0 || visitIndex >= visits.Count)
            {
                return null;
            }
            var shown = ShownVisit?.Login;
            for (var step = shown == visits[visitIndex].Login ? visitIndex - 1 : visitIndex; step >= 0; step--)
            {
                if (CanShow(visits[step], shown))
                {
                    return step;
                }
            }
            return null;
        }
    }

    private int? ForwardStep
    {
        get
        {
            var shown = ShownVisit?.Login;
            for (var step = Math.Max(visitIndex + 1, 0); step < visits.Count; step++)
            {
                if (CanShow(visits[step], shown))
                {
                    return step;
                }
            }
            return null;
        }
    }

    /// Back and forward wait while a login is edited, as Edit and More do, and while the
    /// question about its changes is up.
    private bool CanStep => Phase == Phase.Unlocked && editor is null && leaving is null;

    public bool CanGoBack => CanStep && BackStep is not null;
    public bool CanGoForward => CanStep && ForwardStep is not null;

    /// Back (Alt+Left): the login shown before.
    public void GoBack()
    {
        NoteVisit();
        if (CanStep && BackStep is { } step)
        {
            GoTo(step);
        }
    }

    /// Forward (Alt+Right): the login gone back from.
    public void GoForward()
    {
        NoteVisit();
        if (CanStep && ForwardStep is { } step)
        {
            GoTo(step);
        }
    }

    /// Shows a step's login in the place it was shown in, if that's still there and lists it;
    /// otherwise as a link to it goes.
    private void GoTo(int step)
    {
        visitIndex = step;
        var visit = visits[step];
        if (!Equals(visit.Place, section) && Sections.Contains(visit.Place)
            && Find(visit.Login) is { } item && Lists(item, visit.Place))
        {
            Section = visit.Place;
        }
        ShowLogin(visit.Login);
        NoteVisitSoon();
    }

    /// Forgets the steps, as on locking.
    private void ForgetVisits()
    {
        visits.Clear();
        visitIndex = -1;
        Notify(nameof(CanGoBack));
        Notify(nameof(CanGoForward));
    }

    /// Whether a place's list has a login, with nothing searched, as `Refilter` lists one
    /// place: All logins for none.
    private bool Lists(ItemSummary item, NavEntry? place) => (place?.Kind ?? NavKind.AllLogins) switch
    {
        // Those archived on their own; an archived folder's are under it.
        NavKind.Archive => item.ArchivedAt is not null
            && (item.Folder is null || ArchivedFolderContaining(item.Folder) is null),
        NavKind.Folder when place!.Archived => item.Folder == place.Folder,
        NavKind.SharedWithMe => item.ArchivedAt is null && item.Folder is null && item.SharedWithMe,
        NavKind.NoFolder => item.ArchivedAt is null && item.Folder is null && !item.SharedWithMe,
        NavKind.Folder => item.ArchivedAt is null && item.Folder == place!.Folder,
        NavKind.ToChange => item.ArchivedAt is null && toChangeByItem.ContainsKey(item.Id),
        NavKind.Health => item.ArchivedAt is null && healthByItem.ContainsKey(item.Id),
        _ => item.ArchivedAt is null,
    };
}
