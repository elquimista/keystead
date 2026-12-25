using System.IO;
using Keystead.Core;

namespace Keystead;

/// Where the unlocked window's logins come from: the vault, or the demo's made-up ones
/// (Debug builds only). Each call may block on the disk or the network, so the model makes
/// it off the UI thread.
internal interface ILoginSource
{
    LocalSnapshot LocalSnapshot();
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
    /// Logins deleted in the last 30 days that you can bring back, newest first: asks the
    /// server. Null if it's older than 0.9.0 and keeps none.
    DeletedLogin[]? DeletedLogins();
    /// Brings a deleted login back, for everyone who had it.
    SaveOutcome UndeleteLogin(string itemId);
    /// Deletes a deleted login for good now, instead of after 30 days.
    void PurgeLogin(string itemId);
    /// Deletes deleted logins for good, many to a request with a 0.23.0 server. `progress`
    /// hears how many have gone, and can stop it between requests. Returns how many went.
    ulong PurgeLogins(string[] itemIds, JobProgress progress);
    /// Brings back several deleted logins, a batch at a time. `progress` hears how many are
    /// done, and can stop it between batches.
    UndeletedLogins UndeleteLogins(string[] itemIds, JobProgress progress);
    /// Deletes several logins at once, for everyone who can open them. Ones you can only
    /// view, and ones someone changed first, stay; the summary says how many.
    DeletedLogins DeleteLogins(string[] itemIds, JobProgress progress);
    /// Shares several logins with a person or a group. Ones you don't manage, or that they
    /// have directly already, stay as they are; the summary says how many.
    SharedLogins ShareLogins(string[] itemIds, ShareWith with, Role role, JobProgress progress);
    /// Which of these logins can take their website's icon, by site, each to be fetched once
    /// unless a login here keeps it already.
    WebsiteIconJob[] WebsiteIconJobs(string[] itemIds);
    /// A website's icon, fetched from the site itself, drawn as a login keeps it.
    byte[] FetchWebsiteIcon(string url);
    /// Puts a picture on a login's tile, as a login keeps it.
    SaveOutcome SetTileImage(string itemId, byte[] png);
    /// Puts pictures on several logins' tiles in batches.
    ChangedLogins SetTileImages(TileImageUpdate[] updates);
    /// Puts a login's tile back to its letter on the automatic colour.
    SaveOutcome ResetTile(string itemId);
    /// Puts several logins' tiles back to their letters in batches.
    ChangedLogins ResetTiles(string[] itemIds);
    /// Adds a login to a folder, or with none as yours alone; returns its id.
    string AddLogin(string? folder, LoginFields fields);
    SaveOutcome UpdateLogin(string itemId, LoginFields fields);
    SaveOutcome DeleteLogin(string itemId);
    SaveOutcome MoveLogin(string itemId, string? folder);
    MovedLogins MoveLogins(string[] itemIds, string? folder);
    uint ArchiveLogins(string[] itemIds, string reason);
    uint UnarchiveLogins(string[] itemIds);
    /// Archives a folder as a whole, with the folders inside it (managers); returns how many
    /// logins were archived.
    uint ArchiveFolder(string folder, string reason);
    /// Brings an archived folder back, with the logins archived with it.
    uint UnarchiveFolder(string folder);
    /// A login's versions, newest first, fetched fresh (editors and managers).
    HistoryEntry[] History(string itemId);
    /// A version from the history last fetched, every field as it was then.
    HistoryVersion HistoryVersion(string itemId, ulong version);
    /// Brings back a version from the history last fetched, as a new version.
    SaveOutcome RestoreVersion(string itemId, ulong version);
    /// Checks the passwords of the logins you can change: weak, reused or set over a year
    /// ago. They're opened in memory only.
    PasswordHealth PasswordHealth();
    /// Ignores these Password Health findings for a login, on each of your devices,
    /// whatever its password is from then on.
    SettingsSaved IgnoreHealth(string itemId, HealthProblem[] problems);
    /// Warns about everything wrong with a login's password again.
    SettingsSaved StopIgnoringHealth(string itemId);
    /// Passwords to change, from the last sync: logins you can change that someone could
    /// open before losing access, most recent first.
    ToChange[] ToChange();
    /// Takes a login off To change for one person, without changing its password.
    void DismissToChange(string itemId, long userId);
    /// Takes a login off To change for everyone listed on it, in one save.
    uint DismissItemToChange(string itemId);
    /// The logins that may hold the mailbox or account a login signs in with.
    string[] SignInCandidates(string with, string username, string itemId);
    /// The icon of the website `url` is on: one another login keeps for the site, or else
    /// fetched from the site, once.
    byte[] WebsiteIcon(string url);
    /// Who has a folder besides you, people and groups, to tell whether moving a login into
    /// or out of it changes who has it.
    HashSet<string> FolderOthers(string folder);

    /// Everyone on the team, fetched fresh: approved, waiting and removed.
    User[] Users();
    /// Everyone on the team as known locally from the last sync, without contacting the server.
    User[] KnownUsers();
    /// How many people wait for the owner's approval, as the last sync left the team.
    int WaitingForApproval();
    /// Whether the server keeps people's pictures (0.28.0 and later).
    bool ServerTakesAvatars();
    /// Someone's picture, a PNG, once their signature checked out; null without one.
    byte[]? Avatar(long userId);
    /// Sets your picture for everyone in the team, as the core drew it.
    void SetAvatar(byte[] png);
    void RemoveAvatar();
    /// The invites nobody has used yet (owner only), oldest first; null if the server is
    /// older than 0.16.0 and doesn't list them.
    PendingInvitation[]? PendingInvites();
    /// Whether the team takes devices without a security chip, and who has one (owner only);
    /// null if the server is older than 0.55.0.
    SoftwareDevices? SoftwareDevices();
    /// Takes such devices from now on, or no longer (owner only).
    void TakeSoftwareDevices(bool allowed);
    /// A single-use invite (owner only); `name` is how the new person appears.
    Invitation Invite(string name);
    /// Stops an invite nobody has used working (owner only).
    void RevokeInvite(long id);
    /// Approves someone (owner only) if the fingerprint they read out matches their keys;
    /// returns their name.
    string Approve(long userId, string fingerprint);
    /// Removes someone from the team (owner only); returns their name.
    string RemoveUser(long userId);
    /// Starts a recovery with the owner's help for someone who lost every device and their
    /// Recovery Kit (owner only); returns the line to send them.
    string StartRecovery(long userId, bool signOutDevices);
    /// Someone's recovery, or change of their Recovery Kit, waiting for approval (owner only).
    PendingRecovery? RecoveryRequest(long userId);
    /// Approves someone's new keys once they read out the fingerprint (owner only).
    RecoveryApproval ApproveRecovery(long userId, string fingerprint);
    /// Cancels a recovery, or a change of a kit, that isn't approved yet.
    void CancelRecovery(long userId);
    /// Takes everything one person could see off To change; returns how many.
    uint DismissAllToChange(long userId);
    /// The team's groups, from the last sync.
    GroupSummary[] Groups();
    /// Makes a group (owner only) with you, its manager, and these people in it.
    void CreateGroup(string name, long[] memberIds);
    /// Adds someone to a group (its managers in it); returns their name.
    string AddToGroup(string group, long userId);
    /// Takes someone out of a group, or you, to leave it; it gets new keys.
    void RemoveFromGroup(string group, long userId);
    void RenameGroup(string group, string name);
    /// Makes someone in a group one of its managers, or not.
    void SetGroupManager(string group, long userId, bool manager);
    /// Deletes a group (the owner, or a manager in it).
    void DeleteGroup(string group);

    /// Reads a KeePass file (.kdbx) with the passphrase it was exported with, in memory;
    /// nothing is saved by reading. Throws `CoreException.WrongPassphrase` for one that
    /// doesn't open it.
    ImportFile ReadImport(string path, string passphrase);
    /// What importing it would do; logins in no folder go into `unfiled`, or stay yours.
    ImportPreview PlanImport(ImportFile file, string? unfiled);
    /// Imports it, creating the folders it needs, for you only. `progress` hears how many
    /// are in, and can stop it between batches.
    ImportResult Import(ImportFile file, string? unfiled, JobProgress progress);
    /// Every login you can open, in a KeePass file encrypted with `passphrase`.
    ExportedFile ExportLogins(string passphrase);

    /// Creates a folder of yours; only you can see it until you share it.
    void CreateFolder(string name);
    /// Creates a folder inside another, "Parent / Name", shared like it if asked.
    FolderCreated CreateFolderInside(string parent, string name, bool shareLikeParent);
    /// Renames a folder, and the folders inside it you manage (managers).
    FolderRenamed RenameFolder(string folder, string name);
    /// Where moving a folder into `parent` (a folder or a level; null: out to the top) would
    /// put it, and whether anyone else would see it move, fetched fresh. Fails, saying why,
    /// where it can't go.
    FolderMove FolderMove(string folder, string? parent);
    /// Moves a folder into `parent` (null: out to the top), with the folders inside it you
    /// manage. Who can open each stays the same.
    FolderRenamed MoveFolder(string folder, string? parent);
    /// What deleting folders would delete, fetched fresh.
    FolderDeletion FolderDeletion(string[] folders);
    /// Deletes folders for everyone, each with the number of its logins agreed to; they go
    /// to Recently deleted. `progress` hears how many logins have gone.
    SyncResult DeleteFolders(FolderToDelete[] folders, JobProgress progress);
    /// Everyone in a folder and the groups it's shared with, with their roles.
    Sharing FolderSharing(string folder);
    /// Shares a folder with a person or a group (managers); returns their name.
    string ShareFolder(string folder, ShareWith with, Role role);
    /// Changes the role of someone, or a group, in a folder (managers).
    void SetFolderRole(string folder, ShareWith with, Role role);
    /// Takes a person or a group out of a folder (managers), or you, to leave it. The
    /// folder then gets a new key.
    void UnshareFolder(string folder, ShareWith with);

    /// Whom a login can be shared with: the team's approved people, you among them, and its
    /// groups, as of the last sync.
    Team TeamMembers();
    /// Who has a login directly, and the groups it's shared with, with roles: asks the server.
    Sharing LoginSharing(string itemId);
    /// Shares a login with a person or a group, without the rest of its folder; returns
    /// their name.
    string ShareLogin(string itemId, ShareWith with, Role role);
    /// Changes the role of someone, or a group, a login is shared with directly.
    void SetLoginRole(string itemId, ShareWith with, Role role);
    /// Takes a person's or a group's copy of a login away; returns their name.
    string UnshareLogin(string itemId, ShareWith with);
}

/// A KeePass file read for importing: the logins in it, held in memory by the core until
/// imported or closed (the demo's has none, only a count).
internal sealed class ImportFile(LoginExport? export, uint count) : IDisposable
{
    public LoginExport? Export { get; } = export;
    public uint Count { get; } = count;

    public void Dispose() => Export?.Dispose();
}

/// A person, by user id, or a group, by name, that a login is shared with or could be.
internal sealed record ShareWith(long? UserId, string? Group)
{
    public static ShareWith Person(long userId) => new(userId, null);
    public static ShareWith GroupNamed(string name) => new(null, name);
}

/// The team as sharing sees it: approved people who haven't been removed, and the groups.
internal sealed record Team(Teammate[] People, TeamGroup[] Groups);
internal sealed record Teammate(long UserId, string Name);
internal sealed record TeamGroup(string Id, string Name);

/// What the server keeps, by the version it runs: older ones take fewer of a login's
/// fields, and the editor says so rather than failing on Save.
internal sealed record ServerAbilities(
    bool NamesPasswords, bool Tiles, bool WebsiteIcons, bool SignIn, bool Related, bool Archive)
{
    public static readonly ServerAbilities All = new(true, true, true, true, true, true);

    public static ServerAbilities From(LocalAbilities abilities) => new(
        NamesPasswords: abilities.NamesPasswords, Tiles: abilities.Tiles,
        WebsiteIcons: abilities.WebsiteIcons, SignIn: abilities.SignIn,
        Related: abilities.Related, Archive: abilities.Archive);
}

internal sealed class VaultSource(Vault vault) : ILoginSource
{
    public LocalSnapshot LocalSnapshot() => vault.LocalSnapshot();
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
    public DeletedLogin[]? DeletedLogins() => vault.DeletedLogins();
    public SaveOutcome UndeleteLogin(string itemId) => vault.UndeleteLogin(itemId);
    public void PurgeLogin(string itemId) => vault.PurgeLogin(itemId);
    public ulong PurgeLogins(string[] itemIds, JobProgress progress) => vault.PurgeLogins(itemIds, progress);

    public UndeletedLogins UndeleteLogins(string[] itemIds, JobProgress progress) => vault.UndeleteLogins(itemIds, progress);
    public DeletedLogins DeleteLogins(string[] itemIds, JobProgress progress) => vault.DeleteLogins(itemIds, progress);
    public SharedLogins ShareLogins(string[] itemIds, ShareWith with, Role role, JobProgress progress) =>
        vault.ShareLogins(itemIds, with.UserId, with.UserId is null ? with.Group : null, role, progress);
    public WebsiteIconJob[] WebsiteIconJobs(string[] itemIds) => vault.WebsiteIconJobs(itemIds);
    public byte[] FetchWebsiteIcon(string url) => KeysteadFfiMethods.FetchWebsiteIcon(url);
    public SaveOutcome SetTileImage(string itemId, byte[] png) => vault.SetTileImage(itemId, png);
    public ChangedLogins SetTileImages(TileImageUpdate[] updates) => vault.SetTileImages(updates);
    public SaveOutcome ResetTile(string itemId) => vault.ResetTile(itemId);
    public ChangedLogins ResetTiles(string[] itemIds) => vault.ResetTiles(itemIds);

    public string AddLogin(string? folder, LoginFields fields) => vault.AddLogin(folder, fields);
    public SaveOutcome UpdateLogin(string itemId, LoginFields fields) => vault.UpdateLogin(itemId, fields);
    public SaveOutcome DeleteLogin(string itemId) => vault.DeleteLogin(itemId);
    public SaveOutcome MoveLogin(string itemId, string? folder) => vault.MoveLogin(itemId, folder);
    public MovedLogins MoveLogins(string[] itemIds, string? folder) => vault.MoveLogins(itemIds, folder);
    public uint ArchiveLogins(string[] itemIds, string reason) => vault.ArchiveLogins(itemIds, reason);
    public uint UnarchiveLogins(string[] itemIds) => vault.UnarchiveLogins(itemIds);
    public uint ArchiveFolder(string folder, string reason) => vault.ArchiveFolder(folder, reason);
    public uint UnarchiveFolder(string folder) => vault.UnarchiveFolder(folder);
    public HistoryEntry[] History(string itemId) => vault.History(itemId);
    public HistoryVersion HistoryVersion(string itemId, ulong version) => vault.HistoryVersion(itemId, version);
    public SaveOutcome RestoreVersion(string itemId, ulong version) => vault.RestoreVersion(itemId, version);
    public PasswordHealth PasswordHealth() => vault.PasswordHealth();
    public SettingsSaved IgnoreHealth(string itemId, HealthProblem[] problems) => vault.IgnoreHealth(itemId, problems);
    public SettingsSaved StopIgnoringHealth(string itemId) => vault.StopIgnoringHealth(itemId);
    public ToChange[] ToChange() => vault.ToChange();
    public void DismissToChange(string itemId, long userId) => vault.DismissToChange(itemId, userId);
    public uint DismissItemToChange(string itemId) => vault.DismissItemToChange(itemId);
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

    public User[] Users() => vault.Users();
    public User[] KnownUsers() => vault.KnownUsers();
    public int WaitingForApproval() => vault.KnownUsers().Count(user => !user.Approved && !user.Removed);
    public bool ServerTakesAvatars() => vault.ServerTakesAvatars();
    public byte[]? Avatar(long userId) => vault.Avatar(userId);
    public void SetAvatar(byte[] png) => vault.SetAvatar(png);
    public void RemoveAvatar() => vault.RemoveAvatar();
    public PendingInvitation[]? PendingInvites() => vault.PendingInvites();
    public SoftwareDevices? SoftwareDevices() => vault.SoftwareDevices();
    public void TakeSoftwareDevices(bool allowed) => vault.TakeSoftwareDevices(allowed);
    public Invitation Invite(string name) => vault.Invite(name);
    public void RevokeInvite(long id) => vault.RevokeInvite(id);
    public string Approve(long userId, string fingerprint) => vault.Approve(userId, fingerprint);
    public string RemoveUser(long userId) => vault.RemoveUser(userId);
    public string StartRecovery(long userId, bool signOutDevices) => vault.StartRecovery(userId, signOutDevices);
    public PendingRecovery? RecoveryRequest(long userId) => vault.RecoveryRequest(userId);
    public RecoveryApproval ApproveRecovery(long userId, string fingerprint) => vault.ApproveRecovery(userId, fingerprint);
    public void CancelRecovery(long userId) => vault.CancelRecovery(userId);
    public uint DismissAllToChange(long userId) => vault.DismissAllToChange(userId);
    public GroupSummary[] Groups() => vault.Groups();
    public void CreateGroup(string name, long[] memberIds) => vault.CreateGroup(name, memberIds);
    public string AddToGroup(string group, long userId) => vault.AddToGroup(group, userId);
    public void RemoveFromGroup(string group, long userId) => vault.RemoveFromGroup(group, userId);
    public void RenameGroup(string group, string name) => vault.RenameGroup(group, name);
    public void SetGroupManager(string group, long userId, bool manager) => vault.SetGroupManager(group, userId, manager);
    public void DeleteGroup(string group) => vault.DeleteGroup(group);

    public ImportFile ReadImport(string path, string passphrase)
    {
        var bytes = File.ReadAllBytes(path);
        try
        {
            var export = LoginExport.Read(bytes, passphrase);
            return new ImportFile(export, export.Count());
        }
        finally
        {
            Array.Clear(bytes);
        }
    }

    public ImportPreview PlanImport(ImportFile file, string? unfiled) => vault.PlanImport(file.Export!, unfiled);
    public ImportResult Import(ImportFile file, string? unfiled, JobProgress progress) =>
        vault.Import(file.Export!, unfiled, progress);
    public ExportedFile ExportLogins(string passphrase) => vault.ExportLogins(passphrase);

    public void CreateFolder(string name) => vault.CreateFolder(name);
    public FolderCreated CreateFolderInside(string parent, string name, bool shareLikeParent) =>
        vault.CreateFolderInside(parent, name, shareLikeParent);
    public FolderRenamed RenameFolder(string folder, string name) => vault.RenameFolder(folder, name);
    public FolderMove FolderMove(string folder, string? parent) => vault.FolderMove(folder, parent);
    public FolderRenamed MoveFolder(string folder, string? parent) => vault.MoveFolder(folder, parent);
    public FolderDeletion FolderDeletion(string[] folders) => vault.FolderDeletion(folders);
    public SyncResult DeleteFolders(FolderToDelete[] folders, JobProgress progress) => vault.DeleteFolders(folders, progress);
    public Sharing FolderSharing(string folder) => vault.FolderSharing(folder);

    public string ShareFolder(string folder, ShareWith with, Role role) => with.UserId is { } userId
        ? vault.ShareFolder(folder, userId, role)
        : vault.ShareFolderWithGroup(folder, with.Group!, role);

    public void SetFolderRole(string folder, ShareWith with, Role role)
    {
        if (with.UserId is { } userId)
        {
            vault.SetFolderRole(folder, userId, role);
        }
        else
        {
            vault.SetFolderGroupRole(folder, with.Group!, role);
        }
    }

    public void UnshareFolder(string folder, ShareWith with)
    {
        if (with.UserId is { } userId)
        {
            vault.RemoveFromFolder(folder, userId);
        }
        else
        {
            vault.RemoveGroupFromFolder(folder, with.Group!);
        }
    }

    public Team TeamMembers() => new(
        vault.KnownUsers()
            .Where(user => user.Approved && !user.Removed)
            .Select(user => new Teammate(user.UserId, user.Name))
            .ToArray(),
        vault.Groups().Select(group => new TeamGroup(group.Id, group.Name)).ToArray());

    public Sharing LoginSharing(string itemId) => vault.LoginSharing(itemId);

    public string ShareLogin(string itemId, ShareWith with, Role role) => with.UserId is { } userId
        ? vault.ShareLogin(itemId, userId, role)
        : vault.ShareLoginWithGroup(itemId, with.Group!, role);

    public void SetLoginRole(string itemId, ShareWith with, Role role)
    {
        if (with.UserId is { } userId)
        {
            vault.SetLoginRole(itemId, userId, role);
        }
        else
        {
            vault.SetLoginGroupRole(itemId, with.Group!, role);
        }
    }

    public string UnshareLogin(string itemId, ShareWith with) => with.UserId is { } userId
        ? vault.UnshareLogin(itemId, userId)
        : vault.UnshareLoginGroup(itemId, with.Group!);
}
