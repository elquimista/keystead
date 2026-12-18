using Keystead.Core;

namespace Keystead;

/// What quick search and the notification-area panel need of the model, as the Mac's
/// `quickSearch`, `recentItems` and `copiedItemID` are: finding logins as they're typed,
/// the logins copied lately, and what was just copied, until the clipboard clears it.
internal sealed partial class AppModel
{
    /// How many logins Recent keeps.
    public const int RecentCount = 5;

    /// Quick search's logins, those in use, ready to search; worked out when first needed.
    private SearchIndex? searchIndex;
    /// The same with archived ones too, for the main list's search, which also looks in the
    /// Archive, and the lists that choose a login to link.
    private SearchIndex? chooseIndex;
    /// The logins copied from lately, newest first. Only in memory: kept while Keystead
    /// locks, gone when it quits.
    private readonly List<string> recentIds = [];

    /// Goes up each time the logins change, so quick search and the panel search again.
    public int ItemsRevision
    {
        get => itemsRevision;
        private set
        {
            itemsRevision = value;
            Notify(nameof(ItemsRevision));
        }
    }

    private int itemsRevision;

    /// Logins for what's typed, best first (see SearchIndex); every login by name when
    /// nothing is. At most `limit`.
    public IReadOnlyList<ItemSummary> QuickSearch(string query, int limit = 50)
    {
        searchIndex ??= new SearchIndex(items);
        return searchIndex.Search(query, limit);
    }

    /// The logins copied from lately that are still here and in use, newest first: Recent,
    /// in quick search and the panel before anything is typed.
    public IReadOnlyList<ItemSummary> RecentItems =>
        [.. recentIds.Select(id => items.FirstOrDefault(item => item.Id == id && item.ArchivedAt is null)).OfType<ItemSummary>()];

    /// The login something was just copied from, and what: "password", "username", a
    /// field's name. Until the clipboard clears it, for a secret.
    public string? CopiedId { get; private set; }
    public string CopiedWhat { get; private set; } = "";
    public DateTime? CopiedUntil { get; private set; }

    private void Copied(ItemSummary item, string what, bool secret)
    {
        recentIds.Remove(item.Id);
        recentIds.Insert(0, item.Id);
        if (recentIds.Count > RecentCount)
        {
            recentIds.RemoveAt(RecentCount);
        }
        CopiedId = item.Id;
        CopiedWhat = what;
        CopiedUntil = secret ? DateTime.Now + SecureClipboard.ClearAfter : null;
        Notify(nameof(CopiedId));
    }

    private void ForgetCopied()
    {
        CopiedId = null;
        CopiedUntil = null;
        Notify(nameof(CopiedId));
    }

    /// "Password copied · clears in 24 s", or "Username copied" for what doesn't clear; null
    /// once a secret has cleared, or for another login.
    public string? CopiedText(ItemSummary item)
    {
        if (CopiedId != item.Id)
        {
            return null;
        }
        var what = CopiedWhat.Length > 0 ? char.ToUpperInvariant(CopiedWhat[0]) + CopiedWhat[1..] : "";
        if (CopiedUntil is not { } until)
        {
            return $"{what} copied";
        }
        var seconds = (int)Math.Ceiling((until - DateTime.Now).TotalSeconds);
        return seconds > 0 ? $"{what} copied · clears in {seconds} s" : null;
    }

    /// Shows the login in the window: in All logins, or the Archive, with nothing searched.
    public void ShowLogin(ItemSummary item)
    {
        if (Phase != Phase.Unlocked)
        {
            return;
        }
        Search = "";
        selectAfterReload = item.Id;
        Section = Sections.First(entry => entry.Kind == (item.ArchivedAt is null ? NavKind.AllLogins : NavKind.Archive));
        if (Rows.FirstOrDefault(row => row.Id == item.Id) is { } row)
        {
            Selected = row;
        }
    }

    /// The account page's choices for quick search's shortcut.
    public IReadOnlyList<ShortcutChoice> ShortcutChoices { get; } =
        [.. Enum.GetValues<QuickSearchShortcut>().Select(shortcut => new ShortcutChoice(shortcut, shortcut.Label()))];

    /// Why the shortcut doesn't work, when another app has it.
    public string? ShortcutProblem
    {
        get => shortcutProblem;
        set
        {
            shortcutProblem = value;
            Notify(nameof(ShortcutProblem));
        }
    }

    private string? shortcutProblem;

    /// The account's name and server, for the panel's header: yours while unlocked.
    public string HeaderName => Me?.Name ?? LockedName ?? AppIdentity.Name;

    public string HeaderServer => Me is { } me && Uri.TryCreate(me.Server, UriKind.Absolute, out var server) ? server.Host : Me?.Server ?? "";
}

/// One of the account page's choices for quick search's shortcut.
internal sealed record ShortcutChoice(QuickSearchShortcut Shortcut, string Text)
{
    public override string ToString() => Text;
}
