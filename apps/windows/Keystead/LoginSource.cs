using Keystead.Core;

namespace Keystead;

/// Where the unlocked window's logins come from: the vault, or the demo's made-up ones
/// (Debug builds only). Each call may block on the disk or the network, so the model makes
/// it off the UI thread.
internal interface ILoginSource
{
    ItemSummary[] Items();
    FolderSummary[] FolderSummaries();
    string Password(string itemId);
    LoginDetails Details(string itemId);
    string FieldValue(string itemId, string name);
    OneTimeCode? OneTimeCode(string itemId);
    /// The website icon the login keeps, a PNG; empty for none.
    byte[] TileImage(string itemId);

    /// What the server keeps, as it last said, so an older one's limits show before Save
    /// fails.
    ServerAbilities Abilities();
    /// Whether the server keeps deleted logins for 30 days (0.9.0 and later): asks it.
    bool KeepsDeleted();
    /// Adds a login to a folder, or with none as yours alone; returns its id.
    string AddLogin(string? folder, LoginFields fields);
    SaveOutcome UpdateLogin(string itemId, LoginFields fields);
    SaveOutcome DeleteLogin(string itemId);
    SaveOutcome MoveLogin(string itemId, string? folder);
    uint ArchiveLogins(string[] itemIds, string reason);
    uint UnarchiveLogins(string[] itemIds);
    /// The logins that may hold the mailbox or account a login signs in with.
    string[] SignInCandidates(string with, string username, string itemId);
    /// The icon of the website `url` is on: one another login keeps for the site, or else
    /// fetched from the site, once.
    byte[] WebsiteIcon(string url);
    /// Who has a folder besides you, people and groups, to tell whether moving a login into
    /// or out of it changes who has it.
    HashSet<string> FolderOthers(string folder);
}

/// What the server keeps, by the version it runs: older ones take fewer of a login's
/// fields, and the editor says so rather than failing on Save.
internal sealed record ServerAbilities(
    bool NamesPasswords, bool Tiles, bool WebsiteIcons, bool SignIn, bool Related, bool Archive)
{
    public static readonly ServerAbilities All = new(true, true, true, true, true, true);
}

internal sealed class VaultSource(Vault vault) : ILoginSource
{
    public ItemSummary[] Items() => vault.Items();
    public FolderSummary[] FolderSummaries() => vault.FolderSummaries();
    public string Password(string itemId) => vault.Password(itemId);
    public LoginDetails Details(string itemId) => vault.Details(itemId);
    public string FieldValue(string itemId, string name) => vault.FieldValue(itemId, name);
    public OneTimeCode? OneTimeCode(string itemId) => vault.OneTimeCode(itemId);
    public byte[] TileImage(string itemId) => vault.TileImage(itemId);

    public ServerAbilities Abilities() => new(
        NamesPasswords: vault.ServerNamesPasswords(), Tiles: vault.ServerTakesTiles(),
        WebsiteIcons: vault.ServerTakesWebsiteIcons(), SignIn: vault.ServerTakesSignIn(),
        Related: vault.ServerTakesRelated(), Archive: vault.ServerTakesArchive());

    public bool KeepsDeleted() => vault.DeletedLogins() is not null;

    public string AddLogin(string? folder, LoginFields fields) => vault.AddLogin(folder, fields);
    public SaveOutcome UpdateLogin(string itemId, LoginFields fields) => vault.UpdateLogin(itemId, fields);
    public SaveOutcome DeleteLogin(string itemId) => vault.DeleteLogin(itemId);
    public SaveOutcome MoveLogin(string itemId, string? folder) => vault.MoveLogin(itemId, folder);
    public uint ArchiveLogins(string[] itemIds, string reason) => vault.ArchiveLogins(itemIds, reason);
    public uint UnarchiveLogins(string[] itemIds) => vault.UnarchiveLogins(itemIds);
    public string[] SignInCandidates(string with, string username, string itemId) =>
        vault.SignInCandidates(with, username, itemId);
    public byte[] WebsiteIcon(string url) => vault.WebsiteIcon(url);

    public HashSet<string> FolderOthers(string folder)
    {
        var sharing = vault.FolderSharing(folder);
        return sharing.People.Where(person => !person.IsMe).Select(person => $"person {person.UserId}")
            .Concat(sharing.Groups.Select(group => $"group {group.GroupId}"))
            .ToHashSet();
    }
}
