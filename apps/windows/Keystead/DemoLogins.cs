#if DEBUG
using Keystead.Core;

namespace Keystead;

/// Made-up logins for looking at the window without a server or Windows Hello
/// (`Keystead.exe --demo`, and `--snapshot` of the unlocked page). Debug builds only; its
/// passwords are examples, not anyone's.
internal sealed class DemoLogins : ILoginSource
{
    public static readonly Identity Me = new(
        Name: "Sam Rivera", UserId: 1, Fingerprint: "1a2b-3c4d-5e6f-7a8b-9c0d-1e2f-3a4b-5c6d", Server: "https://keys.example.com",
        IsOwner: true, OwnerFingerprint: "1a2b-3c4d-5e6f-7a8b-9c0d-1e2f-3a4b-5c6d", Escrow: false, Recovering: false,
        PrivateConnection: true);

    private static readonly FolderSummary[] Folders =
    [
        new("f1", "Production", Role.Manage),
        new("f2", "Databases", Role.Edit),
        new("f3", "Finance", Role.View),
    ];

    private static readonly ItemSummary[] Logins =
    [
        Login("1", "GitHub", "ops@example.com", "github.com", folder: "Production", code: true),
        Login("2", "Cloudflare", "admin@example.com", "dash.cloudflare.com", folder: "Production",
            fields: ["API token"]),
        Login("3", "Hetzner Cloud", "billing@example.com", "console.hetzner.cloud", folder: "Production",
            tileColor: "red", tileIcon: "symbol:drive"),
        Login("4", "AWS root", "root@example.com", "aws.amazon.com", folder: "Production", code: true,
            description: "Break-glass account; use only with a second person."),
        Login("5", "Postgres primary", "keystead", "db1.internal.example.com:5432", folder: "Databases",
            tileIcon: "symbol:key", tileColor: "indigo"),
        Login("6", "Redis", "default", "", folder: "Databases"),
        Login("7", "Bank of Example", "sam.rivera", "bank.example.com", folder: "Finance",
            tileIcon: "symbol:card", tileColor: "green"),
        Login("8", "Payroll", "sam@example.com", "payroll.example.com", folder: "Finance"),
        Login("9", "Figma", "sam@example.com", "figma.com", signIn: "google", signInName: "Google"),
        Login("10", "Office Wi-Fi", "", "", tileIcon: "symbol:wifi", tileColor: "teal",
            fields: ["Network name"]),
        Login("11", "Domain registrar", "sam@example.com", "registrar.example.com"),
        Login("12", "Conference room iPad", "", "", tileIcon: "emoji:📅"),
        Login("13", "Analytics", "sam@example.com", "analytics.example.com", owner: "Mo Chen",
            sharedWithMe: true),
        Login("14", "Old CI server", "ci", "ci.old.example.com", folder: "Production",
            archivedAt: 1_760_000_000, archiveReason: "Replaced by GitHub Actions"),
    ];

    public ItemSummary[] Items() => Logins;

    public FolderSummary[] FolderSummaries() => Folders;

    public string Password(string itemId) => "correct-horse-battery";

    public LoginDetails Details(string itemId) => new(
        Password: Password(itemId),
        Notes: "Recovery codes are in the safe.\nThe hardware key is with Mo; ask before using it.",
        OneTimeCode: "",
        Fields: Logins.First(login => login.Id == itemId).Fields
            .Select(name => new LoginField(name, FieldValue(itemId, name))).ToArray());

    public string FieldValue(string itemId, string name) => name switch
    {
        "Network name" => "Example-Office",
        _ => "cf-demo-7d1f0c2a9b",
    };

    public OneTimeCode? OneTimeCode(string itemId)
    {
        if (!Logins.First(login => login.Id == itemId).HasOneTimeCode)
        {
            return null;
        }
        var now = (ulong)DateTimeOffset.UtcNow.ToUnixTimeSeconds();
        return new OneTimeCode("492039", 30, 30 - now % 30);
    }

    public byte[] TileImage(string itemId) => [];

    private static ItemSummary Login(
        string id, string name, string username, string url, string? folder = null, bool code = false,
        string[]? fields = null, string description = "", string tileColor = "", string tileIcon = "",
        string signIn = "", string signInName = "", string? owner = null, bool sharedWithMe = false,
        long? archivedAt = null, string archiveReason = "") => new(
            Id: id, Folder: folder, Name: name, Username: username, Url: url, Owner: owner,
            SharedWith: [], SharedWithGroups: [],
            SharedWithMe: sharedWithMe, Role: sharedWithMe ? Role.View : Role.Manage,
            HasOneTimeCode: code, Fields: fields ?? [], Description: description, PasswordLabel: "",
            TileColor: tileColor, TileIcon: tileIcon, TileImageId: "", SignIn: signIn,
            SignInName: signInName, SignInLogin: "", ArchivedAt: archivedAt,
            ArchiveReason: archiveReason, ArchivedWith: null, Related: []);
}
#endif
