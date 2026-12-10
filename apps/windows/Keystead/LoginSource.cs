using Keystead.Core;

namespace Keystead;

/// Where the unlocked window's logins come from: the vault, or the demo's made-up ones
/// (Debug builds only). Each call may block on the disk, so the model makes it off the UI
/// thread.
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
}
