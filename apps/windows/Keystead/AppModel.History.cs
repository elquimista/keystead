using Keystead.Core;

namespace Keystead;

/// A login's history, as on the Mac: its versions, every field of one as it was then, and
/// restoring one as a new version. Editors and managers only.
internal sealed partial class AppModel
{
    /// History… is there for logins you can change, as on the Mac.
    public static bool CanSeeHistory(ItemSummary item) => CanChange(item);

    /// The login's versions, newest first, fetched fresh.
    public async Task<HistoryEntry[]> HistoryAsync(ItemSummary item)
    {
        var from = source ?? throw new InvalidOperationException("Keystead is locked.");
        return await Task.Run(() => from.History(item.Id));
    }

    /// A version's fields, as they were then. Its secrets stay only as long as the dialog
    /// shows it.
    public async Task<HistoryVersion> HistoryVersionAsync(ItemSummary item, ulong version)
    {
        var from = source ?? throw new InvalidOperationException("Keystead is locked.");
        return await Task.Run(() => from.HistoryVersion(item.Id, version));
    }

    /// Copies a value from an earlier version as the login's page copies its own: a secret
    /// out of Windows' clipboard history and cleared after 30 seconds, a username as it is.
    /// Returns what went wrong, if something did.
    public async Task<string?> CopyFromHistoryAsync(string value, string what, ItemSummary item, bool secret)
    {
        var problem = await (secret ? clipboard.CopyAsync(value) : clipboard.CopyPlainAsync(value));
        if (problem is null)
        {
            Noted($"Copied {what} for {item.Name}.", secret);
        }
        return problem;
    }

    /// Brings back an earlier version as a new one, then shows the login as it is now.
    /// Returns a note if someone else changed it first, in which case nothing was saved.
    public async Task<string?> RestoreVersionAsync(ItemSummary item, ulong version)
    {
        var from = source ?? throw new InvalidOperationException("Keystead is locked.");
        var outcome = await Task.Run(() => from.RestoreVersion(item.Id, version));
        if (source != from)
        {
            return null;
        }
        if (selected?.Id == item.Id)
        {
            selectAfterReload = item.Id;
        }
        await ReloadAsync();
        // The page shows the restored version's secrets hidden again, decrypted afresh.
        if (selected?.Id == item.Id)
        {
            ShowDetails();
        }
        if (outcome is SaveOutcome.Conflict conflict)
        {
            return ConflictNote(conflict, "the earlier version wasn't brought back");
        }
        Noted($"Restored version {version} of “{item.Name}”.", secret: false);
        return null;
    }
}
