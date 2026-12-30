#if DEBUG
using System.IO;
using System.Windows;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using Keystead.Core;

namespace Keystead;

/// Made-up logins for looking at the window without a server or Windows Hello
/// (`Keystead.exe --demo`, and `--snapshot` of the unlocked page). Debug builds only; its
/// passwords are examples, not anyone's. Changes are kept in memory, as a vault would keep
/// them, until the window closes.
internal sealed class DemoLogins : ILoginSource
{
    public static readonly Identity Me = new(
        Name: "Sam Rivera", UserId: 1, Fingerprint: "1a2b-3c4d-5e6f-7a8b-9c0d-1e2f-3a4b-5c6d", Server: "https://keys.example.com",
        IsOwner: true, OwnerFingerprint: "1a2b-3c4d-5e6f-7a8b-9c0d-1e2f-3a4b-5c6d", Escrow: false, Recovering: false,
        PrivateConnection: true);

    private readonly List<FolderSummary> folders =
    [
        new("f1", "Production", Role.Manage),
        new("f2", "Databases", Role.Edit),
        new("f3", "Finance", Role.Edit),
    ];

    /// Who's in each folder, and its groups: Production is shared with Mo, the rest are
    /// yours alone.
    private readonly Dictionary<string, (List<Person> People, List<GroupShare> Groups)> folderShares = new()
    {
        ["Production"] = ([new(1, "Sam Rivera", Role.Manage, true), new(2, "Mo Chen", Role.Edit, false)], []),
        ["Databases"] = ([new(1, "Sam Rivera", Role.Edit, true)], []),
        ["Finance"] = ([new(1, "Sam Rivera", Role.Edit, true)], []),
    };

    private readonly List<ItemSummary> logins =
    [
        Login("1", "GitHub", "ops@example.com", "github.com", folder: "Production", code: true),
        Login("2", "Cloudflare", "admin@example.com", "dash.cloudflare.com", folder: "Production",
            fields: ["API token"]),
        Login("3", "Hetzner Cloud", "billing@example.com", "console.hetzner.cloud", folder: "Production",
            tileColor: "red", tileIcon: "symbol:drive"),
        Login("4", "AWS root", "root@example.com", "aws.amazon.com", folder: "Production", code: true,
            description: "Break-glass account; use only with a second person.", fields: ["2FA recovery code"]),
        Login("5", "Postgres primary", "keystead", "db1.internal.example.com:5432", folder: "Databases",
            tileIcon: "symbol:key", tileColor: "indigo"),
        Login("6", "Redis", "default", "", folder: "Databases"),
        Login("7", "Bank of Example", "sam.rivera", "bank.example.com", folder: "Finance",
            tileIcon: "symbol:card", tileColor: "green", fields: ["PIN"]) with { Role = Role.Edit },
        Login("8", "Payroll", "sam@example.com", "payroll.example.com", folder: "Finance"),
        Login("9", "Figma", "sam@example.com", "figma.com", signIn: "google", signInName: "Google",
            signInLogin: "15"),
        Login("10", "Office Wi-Fi", "", "", tileIcon: "symbol:wifi", tileColor: "teal",
            fields: ["Network name"], shown: [new LoginField("Network name", "Example-Office", false)]),
        Login("11", "Domain registrar", "sam@example.com", "registrar.example.com",
            related: [new RelatedLogin("15", "Recovery email")]),
        Login("12", "Conference room iPad", "", "", tileIcon: "emoji:📅"),
        Login("13", "Analytics", "sam@example.com", "analytics.example.com", owner: "Mo Chen",
            sharedWithMe: true),
        Login("14", "Old CI server", "ci", "ci.old.example.com", folder: "Production",
            archivedAt: 1_760_000_000, archiveReason: "Replaced by GitHub Actions"),
        Login("15", "Google", "sam@example.com", "accounts.google.com"),
    ];

    /// Recently deleted: each login as it was, with who deleted it and when, newest first.
    private readonly List<(ItemSummary Login, DeletedLogin Deleted)> deleted =
    [
        Gone(Login("20", "Old VPN", "sam", "vpn.example.com", folder: "Production"), "Mo Chen", daysAgo: 2),
        Gone(Login("21", "Staging database", "keystead", "db-staging.internal.example.com", folder: "Databases",
            tileIcon: "symbol:key", tileColor: "indigo"), Me.Name, daysAgo: 9),
        Gone(Login("22", "Conference Wi-Fi", "", "", tileIcon: "symbol:wifi", tileColor: "teal"), Me.Name, daysAgo: 26),
    ];

    private static (ItemSummary, DeletedLogin) Gone(ItemSummary login, string by, double daysAgo)
    {
        var at = DateTimeOffset.UtcNow.AddDays(-daysAgo).ToUnixTimeSeconds();
        return (login, new DeletedLogin(login.Id, login.Name, login.Username, login.Folder, by, at, at + 30 * 86_400));
    }

    /// What was saved here, by login: its password, notes and the rest.
    private readonly Dictionary<string, LoginDetails> saved = [];
    private int nextId = 100;
    /// The password every made-up login has until it's saved with another.
    private const string DemoPassword = "correct-horse-battery";
    /// Password Health's check runs alongside whatever's clicked, as the vault allows: the
    /// lists it reads change only under this.
    private readonly object gate = new();

    /// Pat Morgan, removed from the team four days ago, could see AWS root and Postgres
    /// primary: by login, who lost access. A new password takes a login off, as the server
    /// does.
    private readonly List<(string ItemId, long UserId)> exposed = [("4", 5), ("5", 5)];
    private static readonly long PatLeft = DateTimeOffset.UtcNow.AddDays(-4).ToUnixTimeSeconds();

    /// What the demo's check finds, made up as its passwords are all the same: Cloudflare's
    /// is old, and ignored; AWS root's is reused with Bank of Example's and old; Redis's is
    /// weak; Bank of Example's is weak and reused with AWS root's. A login saved with a new
    /// password leaves the list, as it would.
    private readonly List<(string Id, bool Weak, string[] Reused, double? YearsOld)> findings =
    [
        ("2", false, [], 1.6),
        ("4", false, ["7"], 1.2),
        ("6", true, [], null),
        ("7", true, ["4"], null),
    ];
    /// A folder inside Production, "Production / Staging", with Postgres primary in it, for
    /// snapshots of deleting a folder with another inside; and "Clients / Acme", shared with
    /// you to view, under a level that's no folder, as older imports left.
    public static bool Nested { get; set; }

    /// 5,000 logins more, for `--measure`, as the Mac's `-demo big`: in Production, a folder
    /// inside it, Staging and no folder in turn, a tenth on To change and a tenth on Password
    /// health.
    public static bool Big { get; set; }

    public DemoLogins()
    {
        if (Big)
        {
            folders.Add(new("f6", "Production / Databases", Role.Manage));
            folders.Add(new("f7", "Staging", Role.Manage));
            folderShares["Production / Databases"] = ([new(1, "Sam Rivera", Role.Manage, true)], []);
            folderShares["Staging"] = ([new(1, "Sam Rivera", Role.Manage, true)], []);
            string?[] places = ["Production", "Production / Databases", "Staging", null];
            for (var index = 0; index < 5000; index++)
            {
                var id = $"big{index}";
                logins.Add(Login(id, $"Login {index}", $"user{index}@example.com", $"https://site{index}.example.com",
                    folder: places[index % places.Length], code: index % 5 == 0)
                    with { SharedWith = index % 7 == 0 ? ["Mo Chen"] : [] });
                if (index % 10 == 0)
                {
                    exposed.Add((id, 5));
                }
                if (index % 10 == 5)
                {
                    findings.Add((id, true, [], null));
                }
            }
        }
        if (Nested)
        {
            folders.Add(new("f4", "Production / Staging", Role.Manage));
            folderShares["Production / Staging"] = ([new(1, "Sam Rivera", Role.Manage, true), new(2, "Mo Chen", Role.Edit, false)], []);
            var index = logins.FindIndex(login => login.Id == "5");
            logins[index] = logins[index] with { Folder = "Production / Staging" };
            folders.Add(new("f5", "Clients / Acme", Role.View));
            folderShares["Clients / Acme"] = ([new(2, "Mo Chen", Role.Manage, false), new(1, "Sam Rivera", Role.View, true)], []);
        }
    }

    /// How long each login takes in a job on several, for snapshots of its progress.
    public static TimeSpan JobDelay { get; set; } = TimeSpan.Zero;
    /// Moving a folder fails, once it's on its way, as with the connection lost.
    public static bool FailMoves { get; set; }
    /// Pictures kept on logins' tiles, by login.
    private readonly Dictionary<string, byte[]> tileImages = [];
    /// Made-up site icons, drawn when the demo opens: a disc in each of three colours.
    private readonly byte[][] siteIcons =
        [Disc(Color.FromRgb(36, 41, 47)), Disc(Color.FromRgb(243, 128, 32)), Disc(Color.FromRgb(0, 120, 212))];

    /// A 64-pixel PNG of a disc, as a site's icon might be.
    private static byte[] Disc(Color color)
    {
        const int side = 64;
        var pixels = new byte[side * side * 4];
        for (var y = 0; y < side; y++)
        {
            for (var x = 0; x < side; x++)
            {
                var inside = Math.Pow(x - 31.5, 2) + Math.Pow(y - 31.5, 2) <= 30 * 30;
                var at = (y * side + x) * 4;
                (pixels[at], pixels[at + 1], pixels[at + 2], pixels[at + 3]) =
                    inside ? (color.B, color.G, color.R, (byte)255) : ((byte)0, (byte)0, (byte)0, (byte)0);
            }
        }
        var image = BitmapSource.Create(side, side, 96, 96, PixelFormats.Bgra32, null, pixels, side * 4);
        var png = new PngBitmapEncoder();
        png.Frames.Add(BitmapFrame.Create(image));
        using var stream = new MemoryStream();
        png.Save(stream);
        return stream.ToArray();
    }

    /// How long the check takes, for snapshots of Password health while it runs.
    public static TimeSpan HealthDelay { get; set; } = TimeSpan.Zero;
    /// As a server older than 0.13.0, which doesn't say when passwords were set, and than
    /// 0.24.0, which doesn't keep what you ignore: Redis's weak password is ignored instead,
    /// on this PC only.
    public static bool OldServer { get; set; }
    private readonly Dictionary<string, HealthProblem[]> ignoredHealth = OldServer
        ? new() { ["6"] = [HealthProblem.Weak] }
        : new() { ["2"] = [HealthProblem.Old] };

    /// The team: Mo is changing their Recovery Kit, Alex has joined and waits for approval,
    /// and Pat was removed (To change lists what they could see).
    private readonly List<User> users =
    [
        Person(1, "Sam Rivera", owner: true),
        Person(2, "Mo Chen", escrow: true, recovering: true, kitChange: true) with { AvatarId = "demo-mo" },
        Person(3, "Priya Patel"),
        Person(4, "Jordan Lee"),
        Person(6, "Alex Kim", approved: false),
        Person(5, "Pat Morgan", removed: true),
    ];

    private static User Person(long id, string name, bool owner = false, bool approved = true, bool removed = false,
        bool escrow = false, bool recovering = false, bool kitChange = false) =>
        new(id, name, approved, owner, removed, escrow, recovering, kitChange, false, false, "");

    /// The invite nobody has used yet.
    private readonly List<PendingInvitation> invites =
    [
        new(1, "Taylor Brooks", DateTimeOffset.UtcNow.AddDays(-1).ToUnixTimeSeconds(),
            DateTimeOffset.UtcNow.AddDays(6).ToUnixTimeSeconds()),
    ];

    /// Recoveries under way, by person: Mo's change of kit is ready to approve.
    private readonly Dictionary<long, (bool Claimed, int Asked)> recoveries = new() { [2] = (true, 0) };

    /// The groups, with who's in each and who manages it.
    private readonly List<(string Id, string Name, List<(long UserId, bool Manager)> Members)> teamGroups =
    [
        ("g1", "On-call", [(1, true), (2, false)]),
        ("g2", "Finance team", [(3, true)]),
    ];

    private IEnumerable<Teammate> Teammates => users
        .Where(user => user.Approved && !user.Removed)
        .Select(user => new Teammate(user.UserId, user.Name));

    private IEnumerable<TeamGroup> TeamGroups => teamGroups.Select(group => new TeamGroup(group.Id, group.Name));

    /// Who has each login directly, and the groups it's shared with, as the server would say:
    /// whoever made one outside folders, then everyone it's shared with.
    private readonly Dictionary<string, (List<Person> People, List<GroupShare> Groups)> shares = new()
    {
        ["4"] = ([new(2, "Mo Chen", Role.Edit, false)], []),
        ["11"] = ([new(1, "Sam Rivera", Role.Manage, true)], [new("g1", "On-call", Role.View, false)]),
        ["13"] = ([new(2, "Mo Chen", Role.Manage, false), new(1, "Sam Rivera", Role.View, true)], []),
    };

    public LocalSnapshot LocalSnapshot()
    {
        var takesAvatars = ServerTakesAvatars();
        var currentItems = Items();
        var archived = currentItems.Any(item => item.ArchivedWith is not null)
            ? KeysteadFfiMethods.ArchivedFolders(
                [.. currentItems.Select(item => new FolderLogin(item.Folder, item.ArchivedAt is not null, item.ArchivedWith))])
            : [];
        return new LocalSnapshot(
            Identity: Me,
            Items: currentItems,
            ArchivedFolders: archived,
            TooNew: 0,
            Folders: FolderSummaries(),
            ToChange: ToChange(),
            Groups: Groups(),
            KnownUsers: KnownUsers(),
            KitDevices: [],
            KitChange: null,
            KitChangeEnded: null,
            OwnerChangeNotice: null,
            Abilities: new LocalAbilities(true, true, true, true, true, true, takesAvatars));
    }

    public ItemSummary[] Items()
    {
        lock (gate)
        {
            return [.. logins.Select(login =>
            {
                var (people, groups) = Shares(login);
                return login with
                {
                    SharedWith = [.. people.Where(person => !person.IsMe && person.Name != login.Owner).Select(person => person.Name)],
                    SharedWithGroups = [.. groups.Select(group => group.Name)],
                };
            })];
        }
    }

    private (List<Person> People, List<GroupShare> Groups) Shares(ItemSummary login)
    {
        if (!shares.TryGetValue(login.Id, out var found))
        {
            found = (login.Folder is null && !login.SharedWithMe ? [new(Me.UserId, Me.Name, Role.Manage, true)] : [], []);
            shares[login.Id] = found;
        }
        return found;
    }

    public Team TeamMembers()
    {
        lock (gate)
        {
            return new([.. Teammates], [.. TeamGroups]);
        }
    }

    public User[] Users()
    {
        lock (gate)
        {
            return [.. users];
        }
    }

    public User[] KnownUsers() => Users();

    public int WaitingForApproval()
    {
        lock (gate)
        {
            return users.Count(user => !user.Approved && !user.Removed);
        }
    }

    /// Pictures by person: Mo has one; yours is set from the account page.
    private readonly Dictionary<long, byte[]> avatars = new() { [2] = DemoPicture(Color.FromRgb(196, 90, 60)) };

    public bool ServerTakesAvatars()
    {
        lock (vaultLock)
        {
            return true;
        }
    }

    public byte[]? Avatar(long userId)
    {
        lock (gate)
        {
            return avatars.GetValueOrDefault(userId);
        }
    }

    public void SetAvatar(byte[] png)
    {
        lock (gate)
        {
            avatars[Me.UserId] = png;
            var index = users.FindIndex(user => user.UserId == Me.UserId);
            users[index] = users[index] with { AvatarId = $"demo-{png.Length}-{png.Aggregate(0, (sum, value) => (sum * 31) + value)}" };
        }
    }

    public void RemoveAvatar()
    {
        lock (gate)
        {
            avatars.Remove(Me.UserId);
            var index = users.FindIndex(user => user.UserId == Me.UserId);
            users[index] = users[index] with { AvatarId = "" };
        }
    }

    /// A made-up picture someone might choose: head and shoulders, lighter, on a colour.
    public static byte[] DemoPicture(Color color)
    {
        var visual = new DrawingVisual();
        using (var context = visual.RenderOpen())
        {
            context.DrawRectangle(new SolidColorBrush(color), null, new Rect(0, 0, 128, 128));
            var light = new SolidColorBrush(Color.FromArgb(150, 255, 255, 255));
            context.DrawEllipse(light, null, new Point(64, 50), 24, 26);
            context.DrawEllipse(light, null, new Point(64, 128), 46, 40);
        }
        var bitmap = new RenderTargetBitmap(128, 128, 96, 96, PixelFormats.Pbgra32);
        bitmap.Render(visual);
        var encoder = new PngBitmapEncoder();
        encoder.Frames.Add(BitmapFrame.Create(bitmap));
        using var stream = new System.IO.MemoryStream();
        encoder.Save(stream);
        return stream.ToArray();
    }

    public PendingInvitation[]? PendingInvites()
    {
        lock (gate)
        {
            return [.. invites];
        }
    }

    private bool takesSoftwareDevices = true;

    public SoftwareDevices? SoftwareDevices()
    {
        lock (gate)
        {
            return new(takesSoftwareDevices, [3]);
        }
    }

    public void TakeSoftwareDevices(bool allowed)
    {
        lock (gate)
        {
            takesSoftwareDevices = allowed;
        }
    }

    public Invitation Invite(string name)
    {
        lock (gate)
        {
            var expires = DateTimeOffset.UtcNow.AddDays(7).ToUnixTimeSeconds();
            invites.Add(new(invites.Count + 1, name.Trim(), DateTimeOffset.UtcNow.ToUnixTimeSeconds(), expires));
            return new("https://keys.example.com", "demo-token", Me.OwnerFingerprint, "demo-key",
                "keystead join https://keys.example.com#invite=demo-token&key=demo-key", expires);
        }
    }

    public void RevokeInvite(long id)
    {
        lock (gate)
        {
            invites.RemoveAll(invite => invite.Id == id);
        }
    }

    /// The demo's people read out "1234-5678": any other fingerprint is refused.
    public string Approve(long userId, string fingerprint)
    {
        lock (gate)
        {
            if (fingerprint.Trim() != "1234-5678")
            {
                throw new CoreException.Failed("That fingerprint doesn't match the keys they joined with.");
            }
            var index = users.FindIndex(user => user.UserId == userId);
            users[index] = users[index] with { Approved = true };
            return users[index].Name;
        }
    }

    public string RemoveUser(long userId)
    {
        lock (gate)
        {
            var index = users.FindIndex(user => user.UserId == userId);
            users[index] = users[index] with { Removed = true };
            foreach (var group in teamGroups)
            {
                group.Members.RemoveAll(member => member.UserId == userId);
            }
            return users[index].Name;
        }
    }

    public string StartRecovery(long userId, bool signOutDevices)
    {
        lock (gate)
        {
            recoveries[userId] = (false, 0);
            var index = users.FindIndex(user => user.UserId == userId);
            users[index] = users[index] with { Recovering = true };
            return $"keystead recover-with-help https://keys.example.com#recovery={userId}-demo";
        }
    }

    /// Their new PC is ready the second time it's asked, as if they'd pasted the line.
    public PendingRecovery? RecoveryRequest(long userId)
    {
        lock (gate)
        {
            if (!recoveries.TryGetValue(userId, out var recovery))
            {
                return null;
            }
            var claimed = recovery.Claimed || recovery.Asked >= 1;
            recoveries[userId] = (claimed, recovery.Asked + 1);
            var user = users.First(each => each.UserId == userId);
            return new PendingRecovery(claimed, user.Escrow, user.KitChange);
        }
    }

    public RecoveryApproval ApproveRecovery(long userId, string fingerprint)
    {
        lock (gate)
        {
            if (fingerprint.Trim() != "1234-5678")
            {
                throw new CoreException.Failed("That fingerprint doesn't match their new keys.");
            }
            recoveries.Remove(userId);
            var index = users.FindIndex(user => user.UserId == userId);
            users[index] = users[index] with { Recovering = false, KitChange = false };
            return new RecoveryApproval(users[index].Name, users[index].Escrow);
        }
    }

    public void CancelRecovery(long userId)
    {
        lock (gate)
        {
            recoveries.Remove(userId);
            var index = users.FindIndex(user => user.UserId == userId);
            users[index] = users[index] with { Recovering = false, KitChange = false };
        }
    }

    public uint DismissAllToChange(long userId)
    {
        lock (gate)
        {
            return (uint)exposed.RemoveAll(entry => entry.UserId == userId);
        }
    }

    public GroupSummary[] Groups()
    {
        lock (gate)
        {
            return [.. teamGroups.Select(group =>
            {
                var mine = group.Members.FirstOrDefault(member => member.UserId == Me.UserId);
                var member = group.Members.Any(each => each.UserId == Me.UserId);
                var manages = member && mine.Manager;
                return new GroupSummary(group.Id, group.Name,
                    [.. group.Members.Select(each => new GroupMember(
                        each.UserId, users.First(user => user.UserId == each.UserId).Name, each.Manager, each.UserId == Me.UserId))],
                    member, manages || Me.IsOwner, manages);
            })];
        }
    }

    public void CreateGroup(string name, long[] memberIds)
    {
        lock (gate)
        {
            name = name.Trim();
            if (teamGroups.Any(group => group.Name == name))
            {
                throw new CoreException.Failed($"There's already a group called “{name}”.");
            }
            teamGroups.Add(($"g{nextId++}", name, [(Me.UserId, true), .. memberIds.Select(id => (id, false))]));
        }
    }

    public string AddToGroup(string group, long userId)
    {
        lock (gate)
        {
            teamGroups.First(each => each.Name == group).Members.Add((userId, false));
            return users.First(user => user.UserId == userId).Name;
        }
    }

    public void RemoveFromGroup(string group, long userId)
    {
        lock (gate)
        {
            teamGroups.First(each => each.Name == group).Members.RemoveAll(member => member.UserId == userId);
        }
    }

    public void RenameGroup(string group, string name)
    {
        lock (gate)
        {
            var index = teamGroups.FindIndex(each => each.Name == group);
            teamGroups[index] = teamGroups[index] with { Name = name.Trim() };
        }
    }

    public void SetGroupManager(string group, long userId, bool manager)
    {
        lock (gate)
        {
            var members = teamGroups.First(each => each.Name == group).Members;
            var index = members.FindIndex(member => member.UserId == userId);
            members[index] = (userId, manager);
        }
    }

    public void DeleteGroup(string group)
    {
        lock (gate)
        {
            teamGroups.RemoveAll(each => each.Name == group);
        }
    }

    public Sharing LoginSharing(string itemId)
    {
        var (people, groups) = Shares(Find(itemId));
        return new Sharing([.. people], [.. groups]);
    }

    public string ShareLogin(string itemId, ShareWith with, Role role)
    {
        var (people, groups) = Shares(Find(itemId));
        if (with.UserId is { } userId)
        {
            var mate = Teammates.First(mate => mate.UserId == userId);
            people.Add(new(userId, mate.Name, role, userId == Me.UserId));
            return mate.Name;
        }
        var group = TeamGroups.First(group => group.Name == with.Group);
        groups.Add(new(group.Id, group.Name, role, false));
        return group.Name;
    }

    public void SetLoginRole(string itemId, ShareWith with, Role role)
    {
        var (people, groups) = Shares(Find(itemId));
        if (with.UserId is { } userId)
        {
            var index = people.FindIndex(person => person.UserId == userId);
            people[index] = people[index] with { Role = role };
        }
        else
        {
            var index = groups.FindIndex(group => group.Name == with.Group);
            groups[index] = groups[index] with { Role = role };
        }
    }

    public string UnshareLogin(string itemId, ShareWith with)
    {
        var (people, groups) = Shares(Find(itemId));
        if (with.UserId is { } userId)
        {
            var person = people.First(person => person.UserId == userId);
            people.Remove(person);
            return person.Name;
        }
        var group = groups.First(group => group.Name == with.Group);
        groups.Remove(group);
        return group.Name;
    }

    /// The made-up KeePass file's passphrase: any file opens with it, as a Passbolt export
    /// of 15 logins, one of them already here.
    public const string ImportPassphrase = "correct horse battery staple";

    /// What the made-up file holds: three folders' logins, two new, and two in none.
    private static readonly (string Folder, int Logins)[] Imported =
        [("Passbolt / Marketing", 6), ("Passbolt / Support", 4), ("Production", 2)];

    public ImportFile ReadImport(string path, string passphrase)
    {
        Thread.Sleep(JobDelay);
        if (passphrase != ImportPassphrase)
        {
            throw new CoreException.WrongPassphrase("That passphrase doesn't open the file.");
        }
        return new ImportFile(null, 15);
    }

    public ImportPreview PlanImport(ImportFile file, string? unfiled)
    {
        lock (gate)
        {
            List<ImportFolderSummary> into = [.. Imported.Select(each =>
                new ImportFolderSummary(each.Folder, !folders.Any(folder => folder.Name == each.Folder), (uint)each.Logins))];
            if (unfiled is not null)
            {
                into.Add(new ImportFolderSummary(unfiled, !folders.Any(folder => folder.Name == unfiled), 2));
            }
            return new ImportPreview([.. into], unfiled is null ? 2u : 0u, 1, [], 3, 2, false);
        }
    }

    /// Adds made-up logins as the file's would go: slowly enough to watch, and to Stop.
    /// The core's vault is one lock: each call waits for the one running, and an import holds
    /// it from start to end. The demo's import holds this one, and what the window asks while
    /// it runs waits for it, so a window that waited on the vault would freeze here too.
    private readonly object vaultLock = new();

    public ImportResult Import(ImportFile file, string? unfiled, JobProgress progress)
    {
        lock (vaultLock)
        {
            return ImportHeld(file, unfiled, progress);
        }
    }

    private ImportResult ImportHeld(ImportFile file, string? unfiled, JobProgress progress)
    {
        var plan = PlanImport(file, unfiled);
        var total = plan.Folders.Aggregate(plan.Own, (sum, folder) => sum + folder.Logins);
        uint added = 0, created = 0;
        var stopped = false;
        foreach (var (folder, count) in plan.Folders.Select(each => (each.Name, each.Logins)).Append((null!, plan.Own)))
        {
            lock (gate)
            {
                if (folder is not null && !folders.Any(each => each.Name == folder))
                {
                    CreateFolder(folder);
                    created++;
                }
            }
            for (var index = 1; index <= count && !stopped; index++)
            {
                Thread.Sleep(JobDelay);
                lock (gate)
                {
                    var id = (nextId++).ToString(System.Globalization.CultureInfo.InvariantCulture);
                    var name = $"{(folder ?? "Imported").Split(" / ")[^1]} login {index}";
                    logins.Add(Login(id, name, $"{name.Replace(' ', '.').ToLowerInvariant()}@example.com", "", folder: folder));
                }
                added++;
                stopped = !progress.Advanced(added, total);
            }
        }
        return new ImportResult(added, created, plan.Duplicates, 0, stopped);
    }

    /// Not a KeePass file: the demo has no core to write one.
    public ExportedFile ExportLogins(string passphrase)
    {
        lock (gate)
        {
            return new ExportedFile(System.Text.Encoding.UTF8.GetBytes("Keystead demo export: not a KeePass file.\n"),
                (uint)logins.Count, 0);
        }
    }

    public FolderSummary[] FolderSummaries()
    {
        lock (gate)
        {
            return [.. folders];
        }
    }

    public void CreateFolder(string name)
    {
        lock (gate)
        {
            name = name.Trim();
            if (folders.Any(folder => folder.Name == name))
            {
                throw new InvalidOperationException($"There's already a folder called “{name}”.");
            }
            folders.Add(new($"f{nextId++}", name, Role.Manage));
            folderShares[name] = ([new(Me.UserId, Me.Name, Role.Manage, true)], []);
        }
    }

    public FolderCreated CreateFolderInside(string parent, string name, bool shareLikeParent)
    {
        lock (gate)
        {
            var full = $"{parent} / {name.Trim()}";
            CreateFolder(full);
            if (!shareLikeParent || !folderShares.TryGetValue(parent, out var like))
            {
                return new FolderCreated(full, [], []);
            }
            var (people, groups) = folderShares[full];
            people.AddRange(like.People.Where(person => !person.IsMe));
            groups.AddRange(like.Groups);
            return new FolderCreated(full,
                [.. like.People.Where(person => !person.IsMe).Select(person => person.Name),
                 .. like.Groups.Select(group => $"{group.Name} (group)")], []);
        }
    }

    public FolderRenamed RenameFolder(string folder, string name)
    {
        lock (gate)
        {
            name = name.Trim();
            string Renamed(string old) => old == folder ? name : name + old[folder.Length..];
            bool Moves(string? old) => old == folder || old?.StartsWith(folder + " / ", StringComparison.Ordinal) == true;
            if (folders.Any(each => each.Name == name))
            {
                throw new InvalidOperationException($"There's already a folder called “{name}”.");
            }
            for (var index = 0; index < folders.Count; index++)
            {
                if (Moves(folders[index].Name))
                {
                    var old = folders[index].Name;
                    folders[index] = folders[index] with { Name = Renamed(old) };
                    folderShares[Renamed(old)] = folderShares[old];
                    folderShares.Remove(old);
                }
            }
            for (var index = 0; index < logins.Count; index++)
            {
                if (Moves(logins[index].Folder))
                {
                    logins[index] = logins[index] with { Folder = Renamed(logins[index].Folder!) };
                }
            }
            return new FolderRenamed(name, [], []);
        }
    }

    public FolderMove FolderMove(string folder, string? parent)
    {
        // A sync, and who's in it.
        Thread.Sleep(JobDelay);
        return PlanMove(folder, parent);
    }

    private FolderMove PlanMove(string folder, string? parent)
    {
        lock (gate)
        {
            bool Inside(string name, string of) => name == of || name.StartsWith(of + " / ", StringComparison.Ordinal);
            if (parent is not null && Inside(parent, folder))
            {
                throw new InvalidOperationException($"“{folder}” can't go inside itself.");
            }
            if (AppModel.ParentFolder(folder) == parent)
            {
                throw new InvalidOperationException($"“{folder}” is there already.");
            }
            var name = parent is null ? AppModel.LastPart(folder) : $"{parent} / {AppModel.LastPart(folder)}";
            if (folders.Any(each => Inside(each.Name, name)))
            {
                throw new InvalidOperationException($"There's already a folder called “{name}”.");
            }
            var moving = folders.Where(each => Inside(each.Name, folder)).Select(each => each.Name).ToList();
            var others = moving.Any(each => folderShares.TryGetValue(each, out var shares)
                && (shares.Groups.Count > 0 || shares.People.Any(person => !person.IsMe)));
            return new FolderMove(name, (uint)moving.Count(each => each != folder), 0, others);
        }
    }

    public FolderRenamed MoveFolder(string folder, string? parent)
    {
        var name = PlanMove(folder, parent).Name;
        // Its new key, and one for each folder going with it.
        Thread.Sleep(3 * JobDelay);
        if (FailMoves)
        {
            throw new CoreException.NoAnswer("lost the connection to the server");
        }
        // A level becomes a folder of yours first.
        bool level;
        lock (gate)
        {
            level = !folders.Any(each => each.Name == folder);
        }
        if (level)
        {
            CreateFolder(folder);
        }
        return RenameFolder(folder, name);
    }

    public FolderDeletion FolderDeletion(string[] asked)
    {
        lock (gate)
        {
            FolderContents Contents(string name)
            {
                var inIt = logins.Where(login => login.Folder == name).Select(login => login.Id).ToHashSet();
                return new(name, (ulong)inIt.Count, 0, (ulong)exposed.Count(entry => inIt.Contains(entry.ItemId)),
                    folders.First(folder => folder.Name == name).Role == Role.Manage);
            }
            return new([.. asked.Select(Contents)],
                [.. folders.Select(folder => folder.Name)
                    .Where(name => !asked.Contains(name) && asked.Any(parent => name.StartsWith(parent + " / ", StringComparison.Ordinal)))
                    .Order(StringComparer.CurrentCultureIgnoreCase)
                    .Select(Contents)]);
        }
    }

    public SyncResult DeleteFolders(FolderToDelete[] chosen, JobProgress progress)
    {
        var total = chosen.Aggregate(0UL, (sum, folder) => sum + folder.Logins);
        ulong done = 0;
        foreach (var folder in chosen)
        {
            string[] inIt;
            lock (gate)
            {
                inIt = [.. logins.Where(login => login.Folder == folder.Name).Select(login => login.Id)];
            }
            foreach (var itemId in inIt)
            {
                Thread.Sleep(JobDelay);
                lock (gate)
                {
                    // To Recently deleted as yours, outside the folder.
                    var index = logins.FindIndex(login => login.Id == itemId);
                    logins[index] = logins[index] with { Folder = null };
                    deleted.Insert(0, Gone(logins[index], Me.Name, daysAgo: 0));
                    logins.RemoveAt(index);
                }
                progress.Advanced(++done, total);
            }
            lock (gate)
            {
                folders.RemoveAll(each => each.Name == folder.Name);
                folderShares.Remove(folder.Name);
            }
        }
        return new SyncResult(0, 0, [], 0, false, [], false, false, []);
    }

    public Sharing FolderSharing(string folder)
    {
        lock (gate)
        {
            var (people, groups) = folderShares[folder];
            return new([.. people], [.. groups]);
        }
    }

    public string ShareFolder(string folder, ShareWith with, Role role)
    {
        lock (gate)
        {
            var (people, groups) = folderShares[folder];
            if (with.UserId is { } userId)
            {
                var mate = Teammates.First(mate => mate.UserId == userId);
                people.Add(new(userId, mate.Name, role, false));
                return mate.Name;
            }
            var group = TeamGroups.First(group => group.Name == with.Group);
            groups.Add(new(group.Id, group.Name, role, false));
            return group.Name;
        }
    }

    public void SetFolderRole(string folder, ShareWith with, Role role)
    {
        lock (gate)
        {
            var (people, groups) = folderShares[folder];
            if (with.UserId is { } userId)
            {
                var index = people.FindIndex(person => person.UserId == userId);
                people[index] = people[index] with { Role = role };
            }
            else
            {
                var index = groups.FindIndex(group => group.Name == with.Group);
                groups[index] = groups[index] with { Role = role };
            }
        }
    }

    /// Leaving a folder takes it, and its logins, out of your lists.
    public void UnshareFolder(string folder, ShareWith with)
    {
        lock (gate)
        {
            var (people, groups) = folderShares[folder];
            if (with.UserId == Me.UserId)
            {
                folders.RemoveAll(each => each.Name == folder);
                folderShares.Remove(folder);
                logins.RemoveAll(login => login.Folder == folder);
                return;
            }
            people.RemoveAll(person => person.UserId == with.UserId);
            groups.RemoveAll(group => with.UserId is null && group.Name == with.Group);
        }
    }

    /// How long a password takes, as when it waits for a change being saved; for `--editcheck`.
    internal static TimeSpan PasswordTakes { get; set; }

    public string Password(string itemId)
    {
        Thread.Sleep(PasswordTakes);
        return Details(itemId).Password;
    }

    public LoginDetails Details(string itemId)
    {
        lock (gate)
        {
            if (saved.TryGetValue(itemId, out var details))
            {
                return details;
            }
        }
        var login = Find(itemId);
        return new(
            Password: DemoPassword,
            Notes: "Recovery codes are in the safe.\nThe hardware key is with Mo; ask before using it.",
            OneTimeCode: login.HasOneTimeCode ? "otpauth://totp/Example:sam?secret=JBSWY3DPEHPK3PXP&issuer=Example" : "",
            Fields: login.Fields.Select(name => login.ShownFields.FirstOrDefault(field => field.Name == name)
                ?? new LoginField(name, DemoValue(name), true)).ToArray());
    }

    public string FieldValue(string itemId, string name) =>
        Details(itemId).Fields.First(field => field.Name == name).Value;

    private static string DemoValue(string field) => field switch
    {
        "Network name" => "Example-Office",
        "PIN" => "4096",
        _ => "cf-demo-7d1f0c2a9b",
    };

    public OneTimeCode? OneTimeCode(string itemId)
    {
        if (!Find(itemId).HasOneTimeCode)
        {
            return null;
        }
        var now = (ulong)DateTimeOffset.UtcNow.ToUnixTimeSeconds();
        return new OneTimeCode("492039", 30, 30 - now % 30);
    }

    public byte[] TileImage(string itemId)
    {
        lock (gate)
        {
            return tileImages.GetValueOrDefault(itemId, []);
        }
    }

    public ServerAbilities Abilities() => ServerAbilities.All;

    public bool KeepsDeleted() => true;

    public string AddLogin(string? folder, LoginFields fields)
    {
        lock (gate)
        {
            var id = (nextId++).ToString(System.Globalization.CultureInfo.InvariantCulture);
            logins.Add(Saved(Login(id, "", "", "", folder: folder), fields));
            saved[id] = DetailsOf(fields);
            return id;
        }
    }

    public SaveOutcome UpdateLogin(string itemId, LoginFields fields)
    {
        lock (gate)
        {
            // Nobody who lost access knows a new password.
            if (fields.Password != Details(itemId).Password)
            {
                exposed.RemoveAll(entry => entry.ItemId == itemId);
            }
            var index = logins.FindIndex(login => login.Id == itemId);
            logins[index] = Saved(logins[index], fields);
            saved[itemId] = DetailsOf(fields);
            return new SaveOutcome.Saved(2);
        }
    }

    public SaveOutcome DeleteLogin(string itemId)
    {
        lock (gate)
        {
            deleted.Insert(0, Gone(Find(itemId), Me.Name, daysAgo: 0));
            logins.RemoveAll(login => login.Id == itemId);
            return new SaveOutcome.Saved(3);
        }
    }

    public DeletedLogin[]? DeletedLogins() => [.. deleted.Select(entry => entry.Deleted)];

    public SaveOutcome UndeleteLogin(string itemId)
    {
        lock (gate)
        {
            var entry = deleted.First(entry => entry.Login.Id == itemId);
            deleted.Remove(entry);
            logins.Add(entry.Login);
            return new SaveOutcome.Saved(4);
        }
    }

    public void PurgeLogin(string itemId) => deleted.RemoveAll(entry => entry.Login.Id == itemId);

    public UndeletedLogins UndeleteLogins(string[] itemIds, JobProgress progress)
    {
        uint back = 0, gone = 0;
        ulong done = 0;
        foreach (var itemId in itemIds)
        {
            Thread.Sleep(JobDelay);
            lock (gate)
            {
                if (deleted.Any(entry => entry.Login.Id == itemId))
                {
                    UndeleteLogin(itemId);
                    back++;
                }
                else
                {
                    gone++;
                }
            }
            if (!progress.Advanced(++done, (ulong)itemIds.Length))
            {
                break;
            }
        }
        return new UndeletedLogins(back, 0, gone);
    }

    public DeletedLogins DeleteLogins(string[] itemIds, JobProgress progress)
    {
        var deletable = itemIds.Where(itemId => Find(itemId).Role != Role.View).ToArray();
        uint went = 0;
        foreach (var itemId in deletable)
        {
            Thread.Sleep(JobDelay);
            DeleteLogin(itemId);
            progress.Advanced(++went, (ulong)deletable.Length);
        }
        return new DeletedLogins(went, 0, (uint)(itemIds.Length - deletable.Length));
    }

    public SharedLogins ShareLogins(string[] itemIds, ShareWith with, Role role, JobProgress progress)
    {
        uint shared = 0, notManaged = 0, already = 0;
        var name = with.UserId is { } userId ? Teammates.First(mate => mate.UserId == userId).Name : with.Group!;
        var shareable = new List<string>();
        lock (gate)
        {
            foreach (var itemId in itemIds)
            {
                var login = Find(itemId);
                var (people, groups) = Shares(login);
                if (login.Role != Role.Manage)
                {
                    notManaged++;
                }
                else if (with.UserId is { } id ? people.Any(person => person.UserId == id) || login.Owner == name
                    : groups.Any(group => group.Name == with.Group))
                {
                    already++;
                }
                else
                {
                    shareable.Add(itemId);
                }
            }
        }
        foreach (var itemId in shareable)
        {
            Thread.Sleep(JobDelay);
            lock (gate)
            {
                ShareLogin(itemId, with, role);
            }
            progress.Advanced(++shared, (ulong)shareable.Count);
        }
        return new SharedLogins(shared, notManaged, already, 0);
    }

    /// By site, as the core finds them: logins you can change with a website and no picture
    /// on their tile. A site another login keeps a picture for needn't be fetched.
    public WebsiteIconJob[] WebsiteIconJobs(string[] itemIds)
    {
        lock (gate)
        {
            static string Site(string url) =>
                Uri.TryCreate(url.Contains("://") ? url : "https://" + url, UriKind.Absolute, out var uri)
                    ? uri.Host.StartsWith("www.", StringComparison.Ordinal) ? uri.Host[4..] : uri.Host
                    : url;
            return [.. itemIds
                .Select(Find)
                .Where(login => login.Role != Role.View && login.Url.Length > 0 && login.TileImageId.Length == 0)
                .GroupBy(login => Site(login.Url))
                .Select(site => new WebsiteIconJob(
                    site.Key, site.First().Url,
                    logins.Where(other => other.TileImageId.Length > 0 && Site(other.Url) == site.Key)
                        .Select(other => tileImages.GetValueOrDefault(other.Id)).FirstOrDefault(png => png is not null),
                    [.. site.Select(login => login.Id)]))];
        }
    }

    /// Made up, slowly enough to watch: an internal site, as a database's, gives none.
    public byte[] FetchWebsiteIcon(string url)
    {
        Thread.Sleep(JobDelay);
        if (url.Contains("internal", StringComparison.Ordinal) || url.Contains(':') && !url.Contains("://"))
        {
            throw new InvalidOperationException("The site has no icon.");
        }
        return siteIcons[(url.GetHashCode() & 0x7fffffff) % siteIcons.Length];
    }

    public SaveOutcome SetTileImage(string itemId, byte[] png)
    {
        lock (gate)
        {
            var index = logins.FindIndex(login => login.Id == itemId);
            tileImages[itemId] = png;
            logins[index] = logins[index] with { TileImageId = KeysteadFfiMethods.TileImageId(png), TileIcon = "" };
            return new SaveOutcome.Saved(5);
        }
    }

    public ChangedLogins SetTileImages(TileImageUpdate[] updates)
    {
        uint changed = 0, unchanged = 0, viewOnly = 0;
        foreach (var update in updates)
        {
            Thread.Sleep(JobDelay);
            lock (gate)
            {
                var index = logins.FindIndex(login => login.Id == update.ItemId);
                if (index < 0)
                {
                    continue;
                }
                if (logins[index].Role == Role.View)
                {
                    viewOnly++;
                    continue;
                }
                var imageId = KeysteadFfiMethods.TileImageId(update.Png);
                if (logins[index].TileImageId == imageId && logins[index].TileIcon.Length == 0)
                {
                    unchanged++;
                    continue;
                }
                tileImages[update.ItemId] = update.Png;
                logins[index] = logins[index] with { TileImageId = imageId, TileIcon = "" };
                changed++;
            }
        }
        return new ChangedLogins(changed, unchanged, viewOnly, 0);
    }

    public SaveOutcome ResetTile(string itemId)
    {
        lock (gate)
        {
            var index = logins.FindIndex(login => login.Id == itemId);
            tileImages.Remove(itemId);
            logins[index] = logins[index] with { TileImageId = "", TileIcon = "", TileColor = "" };
            return new SaveOutcome.Saved(5);
        }
    }

    public ChangedLogins ResetTiles(string[] itemIds)
    {
        uint changed = 0, unchanged = 0, viewOnly = 0;
        foreach (var itemId in itemIds)
        {
            Thread.Sleep(JobDelay);
            lock (gate)
            {
                var index = logins.FindIndex(login => login.Id == itemId);
                if (index < 0)
                {
                    continue;
                }
                if (logins[index].Role == Role.View)
                {
                    viewOnly++;
                    continue;
                }
                if (logins[index].TileImageId.Length == 0 && logins[index].TileIcon.Length == 0
                    && logins[index].TileColor.Length == 0)
                {
                    unchanged++;
                    continue;
                }
                tileImages.Remove(itemId);
                logins[index] = logins[index] with { TileImageId = "", TileIcon = "", TileColor = "" };
                changed++;
            }
        }
        return new ChangedLogins(changed, unchanged, viewOnly, 0);
    }

    /// One at a time, slowly enough to see the dialog's bar move.
    public ulong PurgeLogins(string[] itemIds, JobProgress progress)
    {
        ulong went = 0;
        foreach (var itemId in itemIds)
        {
            Thread.Sleep(400);
            deleted.RemoveAll(entry => entry.Login.Id == itemId);
            went++;
            if (!progress.Advanced(went, (ulong)itemIds.Length))
            {
                break;
            }
        }
        return went;
    }

    public SaveOutcome MoveLogin(string itemId, string? folder)
    {
        lock (gate)
        {
            var index = logins.FindIndex(login => login.Id == itemId);
            logins[index] = logins[index] with { Folder = folder };
            return new SaveOutcome.Saved(3);
        }
    }

    public MovedLogins MoveLogins(string[] itemIds, string? folder)
    {
        uint moved = 0, already = 0, notAllowed = 0;
        foreach (var itemId in itemIds)
        {
            Thread.Sleep(JobDelay);
            lock (gate)
            {
                var index = logins.FindIndex(login => login.Id == itemId);
                if (index < 0)
                {
                    continue;
                }
                var current = logins[index];
                if (current.Role == Role.View || current.Owner is not null || (current.Folder is null && current.SharedWithMe))
                {
                    notAllowed++;
                }
                else if (current.Folder == folder)
                {
                    already++;
                }
                else
                {
                    logins[index] = current with { Folder = folder };
                    moved++;
                }
            }
        }
        return new MovedLogins(moved, already, notAllowed, 0);
    }

    public uint ArchiveLogins(string[] itemIds, string reason)
    {
        var now = DateTimeOffset.UtcNow.ToUnixTimeSeconds();
        return Change(itemIds, login => login with { ArchivedAt = now, ArchiveReason = reason.Trim() });
    }

    public uint UnarchiveLogins(string[] itemIds) =>
        Change(itemIds, login => login with { ArchivedAt = null, ArchiveReason = "", ArchivedWith = null });

    /// As the core does it: every login in the folder and those inside it that you can edit,
    /// those archived on their own staying as they are, unless all already were.
    public uint ArchiveFolder(string folder, string reason)
    {
        lock (gate)
        {
            var inside = logins.Where(login => Inside(login.Folder, folder)).ToList();
            if (inside.Count == 0)
            {
                throw new CoreException.Failed($"“{folder}” has no logins to archive; delete it instead");
            }
            var allArchived = inside.All(login => login.ArchivedAt is not null);
            var now = DateTimeOffset.UtcNow.ToUnixTimeSeconds();
            return Change([.. inside.Where(login => login.Role != Role.View && (login.ArchivedAt is null || allArchived)).Select(login => login.Id)],
                login => login.ArchivedAt is null
                    ? login with { ArchivedAt = now, ArchiveReason = reason.Trim(), ArchivedWith = folder }
                    : login with { ArchivedWith = folder });
        }
    }

    public uint UnarchiveFolder(string folder)
    {
        lock (gate)
        {
            return Change([.. logins.Where(login => Inside(login.Folder, folder) && login.ArchivedWith == folder).Select(login => login.Id)],
                login => login with { ArchivedAt = null, ArchiveReason = "", ArchivedWith = null });
        }
    }

    private static bool Inside(string? name, string folder) =>
        name is not null && (name == folder || name.StartsWith(folder + AppModel.FolderSeparator, StringComparison.Ordinal));

    /// The same made-up versions for every login: a password changed today, notes changed by
    /// Mo, a move, a version from before 0.7.0 with no date, and one from before it was
    /// shared with you.
    public HistoryEntry[] History(string itemId)
    {
        var now = DateTimeOffset.UtcNow;
        return
        [
            new(5, Me.Name, now.AddHours(-3).ToUnixTimeSeconds(), Current: true, Readable: true, ["password"]),
            new(4, "Mo Chen", now.AddDays(-3).ToUnixTimeSeconds(), Current: false, Readable: true, ["notes"]),
            new(3, Me.Name, now.AddDays(-8).ToUnixTimeSeconds(), Current: false, Readable: true, []),
            new(2, Me.Name, null, Current: false, Readable: true, ["password", "one-time code"]),
            new(1, "Mo Chen", null, Current: false, Readable: false, []),
        ];
    }

    public HistoryVersion HistoryVersion(string itemId, ulong version)
    {
        var login = Find(itemId);
        var details = Details(itemId);
        return new(
            Name: login.Name, Username: login.Username, Url: login.Url, Description: login.Description,
            PasswordLabel: login.PasswordLabel, Password: version == 5 ? details.Password : $"older-password-{version}",
            SignIn: login.SignIn, SignInName: login.SignInName, Archived: false, ArchiveReason: "",
            Notes: version >= 4 ? details.Notes : "Recovery codes are in the safe.",
            HasOneTimeCode: version >= 2 && login.HasOneTimeCode, Fields: details.Fields);
    }

    public SaveOutcome RestoreVersion(string itemId, ulong version)
    {
        lock (gate)
        {
            var restored = HistoryVersion(itemId, version);
            var details = Details(itemId);
            saved[itemId] = details with { Password = restored.Password, Notes = restored.Notes };
            return new SaveOutcome.Saved(6);
        }
    }

    public PasswordHealth PasswordHealth()
    {
        Thread.Sleep(HealthDelay);
        lock (gate)
        {
            bool Changed(string id) => saved.TryGetValue(id, out var details) && details.Password != DemoPassword;
            // The logins you can change that have a password.
            var checkable = logins
                .Where(login => login.ArchivedAt is null && login.SignIn.Length == 0 && login.Role != Role.View)
                .ToList();
            var checkableById = checkable.ToDictionary(login => login.Id);
            var found = new List<HealthLogin>();
            foreach (var (id, weak, reused, yearsOld) in findings)
            {
                if (!checkableById.TryGetValue(id, out var login) || Changed(id))
                {
                    continue;
                }
                var same = reused
                    .Where(otherId => !Changed(otherId) && checkableById.ContainsKey(otherId))
                    .Select(otherId => checkableById[otherId])
                    .ToList();
                long? oldSince = yearsOld is { } years && !OldServer ? DateTimeOffset.UtcNow.AddDays(-365.25 * years).ToUnixTimeSeconds() : null;
                var problems = new List<HealthProblem>();
                if (weak)
                {
                    problems.Add(HealthProblem.Weak);
                }
                if (same.Count > 0)
                {
                    problems.Add(HealthProblem.Reused);
                }
                if (oldSince is not null)
                {
                    problems.Add(HealthProblem.Old);
                }
                if (problems.Count == 0)
                {
                    continue;
                }
                var ignored = ignoredHealth.GetValueOrDefault(id, Array.Empty<HealthProblem>()).Where(problems.Contains).ToArray();
                found.Add(new HealthLogin(
                    id, login.Name, login.Username, login.Folder, weak, [.. same.Select(other => other.Name)],
                    [.. same.Select(other => other.Id)], oldSince, ignored));
            }
            return new PasswordHealth([.. found], (uint)checkable.Count, AgesKnown: !OldServer, IgnoredOnlyHere: OldServer);
        }
    }

    public SettingsSaved IgnoreHealth(string itemId, HealthProblem[] problems)
    {
        lock (gate)
        {
            ignoredHealth[itemId] = [.. ignoredHealth.GetValueOrDefault(itemId, Array.Empty<HealthProblem>()).Union(problems)];
            return OldServer ? SettingsSaved.OnlyHere : SettingsSaved.Everywhere;
        }
    }

    public SettingsSaved StopIgnoringHealth(string itemId)
    {
        lock (gate)
        {
            ignoredHealth.Remove(itemId);
            return OldServer ? SettingsSaved.OnlyHere : SettingsSaved.Everywhere;
        }
    }

    /// As the core lists them: logins you can change, still there, not archived, with a
    /// password.
    public ToChange[] ToChange()
    {
        lock (gate)
        {
            var byId = logins.ToDictionary(login => login.Id);
            return [.. exposed
                .Select(entry => (entry.UserId, Login: byId.GetValueOrDefault(entry.ItemId)))
                .Where(pair => pair.Login is { ArchivedAt: null, SignIn: "" } && pair.Login.Role != Role.View)
                .Select(pair => new ToChange(pair.Login!.Id, pair.Login.Name, pair.Login.Folder, pair.UserId, "Pat Morgan", PatLeft))];
        }
    }

    public void DismissToChange(string itemId, long userId)
    {
        lock (gate)
        {
            exposed.RemoveAll(entry => entry.ItemId == itemId && entry.UserId == userId);
        }
    }

    public uint DismissItemToChange(string itemId)
    {
        lock (gate)
        {
            return (uint)exposed.RemoveAll(entry => entry.ItemId == itemId);
        }
    }

    public string[] SignInCandidates(string with, string username, string itemId) => logins
        .Where(login => login.Id != itemId && login.SignIn.Length == 0 && login.Url.Contains("google.com")
            && (username.Length == 0 || login.Username == username))
        .Select(login => login.Id)
        .ToArray();

    public byte[] WebsiteIcon(string url) => throw new InvalidOperationException("The demo fetches no website icons.");

    public HashSet<string> FolderOthers(string folder)
    {
        lock (gate)
        {
            if (!folderShares.TryGetValue(folder, out var shares))
            {
                return [];
            }
            return [.. shares.People.Where(person => !person.IsMe).Select(person => $"person {person.UserId}"),
                .. shares.Groups.Select(group => $"group {group.GroupId}")];
        }
    }

    private uint Change(string[] itemIds, Func<ItemSummary, ItemSummary> change)
    {
        lock (gate)
        {
            uint changed = 0;
            for (var index = 0; index < logins.Count; index++)
            {
                if (itemIds.Contains(logins[index].Id))
                {
                    logins[index] = change(logins[index]);
                    changed++;
                }
            }
            return changed;
        }
    }

    private ItemSummary Find(string itemId) => logins.First(login => login.Id == itemId);

    private static ItemSummary Saved(ItemSummary login, LoginFields fields) => login with
    {
        Name = fields.Name, Username = fields.Username, Url = fields.Url, Description = fields.Description,
        PasswordLabel = fields.PasswordLabel, TileColor = fields.TileColor, TileIcon = fields.TileIcon,
        SignIn = fields.SignIn, SignInName = fields.SignIn.Length > 0 ? KeysteadFfiMethods.SignInName(fields.SignIn) : "",
        SignInLogin = fields.SignInLogin, HasOneTimeCode = fields.OneTimeCode.Length > 0,
        Fields = fields.Fields.Select(field => field.Name).ToArray(), Related = fields.Related,
        ShownFields = fields.Fields.Where(field => !field.Hidden).ToArray(),
    };

    private static LoginDetails DetailsOf(LoginFields fields) =>
        new(fields.Password, fields.Notes, fields.OneTimeCode, fields.Fields);

    private static ItemSummary Login(
        string id, string name, string username, string url, string? folder = null, bool code = false,
        string[]? fields = null, string description = "", string tileColor = "", string tileIcon = "",
        string signIn = "", string signInName = "", string signInLogin = "", string? owner = null,
        bool sharedWithMe = false, long? archivedAt = null, string archiveReason = "",
        RelatedLogin[]? related = null, LoginField[]? shown = null) => new(
            Id: id, Folder: folder, Name: name, Username: username, Url: url, Owner: owner,
            SharedWith: [], SharedWithGroups: [],
            SharedWithMe: sharedWithMe, Role: sharedWithMe ? Role.View : Role.Manage,
            HasOneTimeCode: code, Fields: fields ?? [], Description: description, PasswordLabel: "",
            TileColor: tileColor, TileIcon: tileIcon, TileImageId: "", SignIn: signIn,
            SignInName: signInName, SignInLogin: signInLogin, ArchivedAt: archivedAt,
            ArchiveReason: archiveReason, ArchivedWith: null, Related: related ?? [], ShownFields: shown ?? []);
}
#endif
