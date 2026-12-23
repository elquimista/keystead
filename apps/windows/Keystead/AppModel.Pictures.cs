using System.Windows.Media;
using Keystead.Core;

namespace Keystead;

/// People's pictures, as on the Mac: yours, set from the account page and signed with your
/// keys, and everyone's beside their names, in People, groups and sharing, as each sync
/// brings them, kept only once the core has checked their signatures. Your name, server and
/// picture also show on the lock screen, read from the profile, which keeps them unencrypted.
internal sealed partial class AppModel
{
    /// Pictures by person, with the picture each is, so one is decoded only when it changes.
    private readonly Dictionary<long, (string Id, ImageSource? Image)> pictures = [];

    /// Goes up when a picture changes, so what shows them draws them again.
    public int PicturesRevision
    {
        get => picturesRevision;
        private set
        {
            picturesRevision = value;
            Notify(nameof(PicturesRevision));
            Notify(nameof(MyPicture));
        }
    }

    private int picturesRevision;

    /// Someone's picture, or null for their initials.
    public ImageSource? PictureOf(long userId) => pictures.GetValueOrDefault(userId).Image;

    /// People by name, for what knows them only by name, as History's authors.
    private Dictionary<string, long> peopleByName = [];

    public ImageSource? PictureNamed(string name) => peopleByName.TryGetValue(name, out var userId) ? PictureOf(userId) : null;

    /// Your picture, or null for your initials.
    public ImageSource? MyPicture => Me is { } me ? PictureOf(me.UserId) : null;

    /// Reads everyone's pictures from local profile state after a sync or unlock, decoding
    /// those that changed off the UI thread without contacting the server.
    private async Task LoadPicturesAsync(User[]? knownUsers = null)
    {
        if (source is not { } from)
        {
            return;
        }
        try
        {
            var knownSnapshot = pictures.ToDictionary(pair => pair.Key, pair => pair.Value);
            var (everyone, decoded) = await Task.Run(() =>
            {
                var usersList = knownUsers ?? from.KnownUsers();
                var updates = new List<(long UserId, string AvatarId, ImageSource? Image, bool Updated)>(usersList.Length);
                foreach (var user in usersList)
                {
                    var current = knownSnapshot.GetValueOrDefault(user.UserId);
                    if (current.Id == user.AvatarId && (user.AvatarId.Length == 0 || current.Image is not null))
                    {
                        continue;
                    }
                    var image = user.AvatarId.Length > 0 ? PersonCircle.Decode(from.Avatar(user.UserId)) : null;
                    updates.Add((user.UserId, user.AvatarId, image, true));
                }
                return (usersList, updates);
            });
            if (source != from)
            {
                return;
            }
            peopleByName = everyone.GroupBy(user => user.Name).ToDictionary(same => same.Key, same => same.First().UserId);
            var changed = false;
            foreach (var (userId, avatarId, image, _) in decoded)
            {
                pictures[userId] = (avatarId, image);
                changed = true;
            }
            if (changed)
            {
                PicturesRevision++;
                if (IsPeoplePage)
                {
                    RefilterPeople();
                }
            }
        }
        catch (Exception)
        {
            // Initials, then, until the next sync.
        }
    }

    /// For the edit check: the pictures read again now.
    internal Task RefreshPicturesAsync() => LoadPicturesAsync();

    private void ForgetPictures()
    {
        pictures.Clear();
        PicturesRevision++;
    }

    /// Whether the server keeps pictures (0.28.0 and later); the account page says so if not.
    /// Read with the logins, away from the window: the window asks each time it updates, and
    /// the vault is one lock, which an import holds for as long as it runs, so asking it there
    /// froze the window until the import was done.
    public bool ServerTakesAvatars { get; private set; } = true;

    /// Sets your picture from any image: the core draws it 128 pixels square from its middle,
    /// keeping nothing else of it, and signs it. Returns why it couldn't be, or null.
    public async Task<string?> SetPictureAsync(byte[] image)
    {
        if (source is not { } from || Me is not { } me)
        {
            return null;
        }
        try
        {
            await Task.Run(() => from.SetAvatar(KeysteadFfiMethods.AvatarPicture(image)));
            pictures.Remove(me.UserId);
            await LoadPicturesAsync();
            ReadLockedAccount();
            Noted("Set your picture. Everyone in your team sees it as their Keystead syncs.", secret: false);
            return null;
        }
        catch (Exception error)
        {
            return Describe(error);
        }
    }

    /// Takes your picture away, for your initials again. Returns why it couldn't be, or null.
    public async Task<string?> RemovePictureAsync()
    {
        if (source is not { } from || Me is not { } me)
        {
            return null;
        }
        try
        {
            await Task.Run(from.RemoveAvatar);
            pictures.Remove(me.UserId);
            await LoadPicturesAsync();
            ReadLockedAccount();
            Noted("Removed your picture.", secret: false);
            return null;
        }
        catch (Exception error)
        {
            return Describe(error);
        }
    }

    // MARK: The lock screen

    /// Whose account this PC keeps, from the profile, as the lock screen shows it.
    public string? LockedName { get; private set; }
    public string LockedServer { get; private set; } = "";
    public ImageSource? LockedPicture { get; private set; }

    private void ReadLockedAccount()
    {
        var account = KeysteadFfiMethods.LockedAccount(store.ProfilePath);
        LockedName = account?.Name;
        LockedServer = account is { } known && Uri.TryCreate(known.Server, UriKind.Absolute, out var server) ? server.Host : account?.Server ?? "";
        LockedPicture = PersonCircle.Decode(account?.Avatar);
        Notify(nameof(LockedName));
    }

#if DEBUG
    /// The lock screen for snapshots, as the demo's account, with a picture or without.
    public void ShowDemoLockedAccount(bool picture)
    {
        LockedName = DemoLogins.Me.Name;
        LockedServer = "keys.example.com";
        LockedPicture = picture ? PersonCircle.Decode(DemoLogins.DemoPicture(Color.FromRgb(46, 110, 170))) : null;
        Notify(nameof(LockedName));
    }
#endif
}
