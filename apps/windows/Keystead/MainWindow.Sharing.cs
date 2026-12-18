using System.ComponentModel;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Threading;
using Keystead.Core;

namespace Keystead;

/// Someone or a group with a login directly, as a row of the Share dialog: their initials or
/// the group's symbol, the name, and their role, which a manager changes from its menu.
internal sealed class AccessRow(ShareWith with, string name, Role role, string note, bool isGroup, bool canChange, string? madeIt, bool first)
    : INotifyPropertyChanged
{
    public ShareWith With { get; } = with;
    public string Name { get; } = name;
    public Role Role { get; } = role;
    /// " (you)", or " (you're in it)" for a group of yours.
    public string Note { get; } = note;
    public string RoleLabel => MainWindow.RoleLabel(Role);
    public string RemoveTitle => With.UserId is not null && Note.Length > 0 ? "Leave" : $"Remove {Name}";
    public string MenuName => $"{Name}'s access: {RoleLabel}";

    public override string ToString() => Spoken.Join(Name + Note, RoleLabel);

    public string Initials { get; } = string.Concat(name
        .Split(' ', StringSplitOptions.RemoveEmptyEntries)
        .Take(2)
        .Select(word => char.ToUpper(word[0], System.Globalization.CultureInfo.CurrentCulture)));
    public Visibility PersonVisibility => isGroup ? Visibility.Collapsed : Visibility.Visible;
    /// Their picture, or null for their initials.
    public System.Windows.Media.ImageSource? Picture { get; init; }
    public Visibility GroupVisibility => isGroup ? Visibility.Visible : Visibility.Collapsed;

    /// Who made a login outside folders always manages it, so their row says so instead.
    public string FixedText => madeIt is not null ? "Made it" : RoleLabel;
    public string? FixedTip => madeIt;
    public Visibility FixedVisibility => canChange ? Visibility.Collapsed : Visibility.Visible;
    public Visibility MenuVisibility => canChange ? Visibility.Visible : Visibility.Collapsed;
    public Thickness DividerThickness => first ? new Thickness(0) : new Thickness(0, 1, 0, 0);

    private bool busy;
    /// Its change is on its way to the server.
    public bool Busy
    {
        get => busy;
        set
        {
            busy = value;
            PropertyChanged?.Invoke(this, new(nameof(BusyVisibility)));
        }
    }
    public Visibility BusyVisibility => busy ? Visibility.Visible : Visibility.Collapsed;

    public event PropertyChangedEventHandler? PropertyChanged;
}

/// Share…: a dialog over the window, as the Mac's Share sheet is. Its managers pick someone
/// approved or a group and a role, and see who has it directly, whose roles they change and
/// whom they take off; everyone else sees who has it.
public partial class MainWindow
{
    private ShareState? shareShown;
    private bool shareBusy;
    /// Whom the logins selected together can go to, while the dialog shares several.
    private IReadOnlyList<ShareTarget>? shareSeveral;

    private static readonly (Role Role, string Label)[] Roles =
        [(Role.View, "Can view"), (Role.Edit, "Can edit"), (Role.Manage, "Can manage")];

    internal static string RoleLabel(Role role) => Roles.First(entry => entry.Role == role).Label;

    private async void ShareLoginClicked(object sender, RoutedEventArgs e) => await ShowShareAsync();

    private async Task ShowShareAsync()
    {
        if (model.IsEditing || model.Selected?.Item is not { } item || item.Id == LoginEditor.NewLoginId)
        {
            return;
        }
        ShareState? state;
        try
        {
            state = await model.SharingAsync(item);
        }
        catch (Exception error)
        {
            model.Message = AppModel.Describe(error);
            return;
        }
        // Something else asked or changed meanwhile: not shown over it.
        if (state is null || asking is not null || model.IsEditing || model.Selected?.Id != item.Id
            || model.Phase != Phase.Unlocked)
        {
            return;
        }
        ShowShare(state, fresh: true);
        _ = Dispatcher.BeginInvoke(DispatcherPriority.Input, () =>
        {
            if (SharePickPanel.Visibility == Visibility.Visible)
            {
                ShareWithBox.Focus();
            }
            else
            {
                ShareDoneButton.Focus();
            }
        });
    }

    /// Fills the dialog in: afresh, or again after a change, keeping whom and which role
    /// were picked.
    private void ShowShare(ShareState state, bool fresh)
    {
        var item = state.Item;
        var folder = state.Folder;
        var manages = ManagesShown(state);
        var picked = fresh ? null : (ShareWithBox.SelectedItem as ComboBoxItem)?.Tag as ShareTarget;
        var role = !fresh && ShareRoleBox.SelectedItem is ComboBoxItem { Tag: Role chosen } ? chosen : Role.Edit;
        shareShown = state;
        shareSeveral = null;
        ShareLoginsPanel.Visibility = Visibility.Collapsed;

        ShareTitle.Text = manages ? $"Share “{state.Name}”" : $"Access to “{state.Name}”";
        var texts = new List<string>();
        if (folder is not null && model.FoldersInside(folder) > 0)
        {
            texts.Add("Folders inside it have their own access: sharing this one doesn't share them.");
        }
        texts.Add(!manages
            ? folder is null ? "Only people who manage this login can share it." : "Only the folder's managers change who has access."
            : state.Targets.Count > 0 || state.Problem is not null ? ""
            : state.AnyoneElse ? $"Everyone approved, and every group, can already open this {(folder is null ? "login" : "folder")}."
            : "There's no one approved to share with yet. " + (model.Me?.IsOwner == true
                ? "Invite people with the Mac app or the CLI, then approve them once they've joined."
                : "The owner approves people as they join."));
        ShareText.Text = string.Join(" ", texts.Where(text => text.Length > 0));
        ShareText.Visibility = Visible(ShareText.Text.Length > 0);

        FillShareChoices(state.Targets, picked, role);
        SharePickPanel.Visibility = Visible(manages && state.Targets.Count > 0);

        // Who has it directly, then the groups.
        var people = state.Sharing.People;
        var maker = item is { Folder: null } ? item.Owner ?? model.Me?.Name : null;
        SharePeople.ItemsSource = people.Select((person, index) =>
        {
            var made = person.Name == maker && person.Role == Role.Manage
                ? person.IsMe ? "It's your login, so you always manage it." : $"It's {person.Name}'s login, so they always manage it."
                : null;
            // Anyone can leave a folder; only its managers change others.
            return new AccessRow(
                ShareWith.Person(person.UserId), person.Name, person.Role, person.IsMe ? " (you)" : "", isGroup: false,
                canChange: (manages && made is null) || (folder is not null && person.IsMe), made, first: index == 0)
            {
                Picture = model.PictureOf(person.UserId),
            };
        }).ToList();
        SharePeopleTitle.Text = folder is null ? "Has it directly" : people.Length == 1 ? "1 person" : $"{people.Length} people";
        SharePeopleTitle.Visibility = SharePeopleCard.Visibility = Visible(people.Length > 0);
        var groups = state.Sharing.Groups;
        ShareGroups.ItemsSource = groups.Select((group, index) => new AccessRow(
            ShareWith.GroupNamed(group.Name), group.Name, group.Role, group.IsMine ? " (you're in it)" : "", isGroup: true,
            canChange: manages, madeIt: null, first: index == 0)).ToList();
        ShareGroupsTitle.Text = groups.Length == 1 ? "1 group" : $"{groups.Length} groups";
        ShareGroupsTitle.Visibility = ShareGroupsCard.Visibility = Visible(groups.Length > 0);

        // What each role can do in a folder, for whoever changes them.
        ShareFoot.Text = folder is not null && manages
            ? "Viewers can open and copy, editors can also change logins, and managers can also share and remove "
                + "people. A group's role is everyone's in it. Removing someone gives the folder a new key, so they "
                + "can't read what's saved afterwards."
            : "";
        ShareFoot.Visibility = Visible(ShareFoot.Text.Length > 0);
        ShowShareProblem(state.Problem);
        ShareDoneButton.Content = manages ? "Share" : "Done";
        ShareCancelButton.Visibility = Visible(manages);
        UpdateShareNote();
        ShareOverlay.Visibility = Visibility.Visible;
    }

    /// Whether you manage what the dialog shows: the login, or the folder.
    private bool ManagesShown(ShareState? state) => state switch
    {
        { Item: { } item } => AppModel.Manages(item),
        { Folder: { } folder } => model.ManagesFolder(folder),
        _ => false,
    };

    /// Share… or Access… for a folder: who's in it and its groups, with their roles, which
    /// its managers change; anyone can leave it.
    private async Task ShowFolderShareAsync(string folder, ShareTarget? preselect = null)
    {
        ShareState? state;
        try
        {
            state = await model.FolderSharingAsync(folder);
        }
        catch (Exception error)
        {
            model.Message = AppModel.Describe(error);
            return;
        }
        if (state is null || asking is not null || model.Phase != Phase.Unlocked)
        {
            return;
        }
        ShowShare(state, fresh: true);
        // Shared from someone's page in People, or a group's: them, picked already.
        if (preselect is not null
            && ShareWithBox.Items.OfType<ComboBoxItem>().FirstOrDefault(entry => entry.Tag is ShareTarget target && target.With == preselect.With) is { } chosen)
        {
            ShareWithBox.SelectedItem = chosen;
            UpdateShareNote();
        }
        _ = Dispatcher.BeginInvoke(DispatcherPriority.Input, () =>
        {
            if (SharePickPanel.Visibility == Visibility.Visible)
            {
                ShareWithBox.Focus();
            }
            else
            {
                ShareDoneButton.Focus();
            }
        });
    }

    /// The With and Access boxes: people, then groups, headed when there are both.
    private void FillShareChoices(IReadOnlyList<ShareTarget> targets, ShareTarget? picked, Role role)
    {
        fillingChoices = true;
        ShareWithBox.Items.Clear();
        var bothKinds = targets.Any(target => target.IsGroup) && targets.Any(target => !target.IsGroup);
        foreach (var group in targets.GroupBy(target => target.IsGroup))
        {
            if (bothKinds)
            {
                ShareWithBox.Items.Add(new ComboBoxItem
                {
                    Content = group.Key ? "Groups" : "People", IsEnabled = false, FontWeight = FontWeights.SemiBold,
                    FontSize = 12, Focusable = false,
                });
            }
            foreach (var target in group)
            {
                ShareWithBox.Items.Add(new ComboBoxItem { Content = target.Name, Tag = target });
            }
        }
        ShareWithBox.SelectedItem = ShareWithBox.Items.OfType<ComboBoxItem>().FirstOrDefault(entry => entry.Tag is ShareTarget target && target == picked)
            ?? ShareWithBox.Items.OfType<ComboBoxItem>().FirstOrDefault(entry => entry.Tag is ShareTarget);
        ShareRoleBox.Items.Clear();
        foreach (var (each, label) in Roles)
        {
            ShareRoleBox.Items.Add(new ComboBoxItem { Content = label, Tag = each });
        }
        ShareRoleBox.SelectedItem = ShareRoleBox.Items.OfType<ComboBoxItem>().First(entry => (Role)entry.Tag == role);
        fillingChoices = false;
    }

    /// Share… with several selected: whom with and which role, as for one, and each login,
    /// saying why any stays as it is. Who already has each one stays as they are, as on the
    /// Mac: that's in each login's own dialog.
    private async Task ShowShareSeveralAsync()
    {
        if (!model.HasSeveral || !model.CanShareSeveral || model.Job is not null)
        {
            return;
        }
        (IReadOnlyList<ShareTarget> Targets, bool AnyoneElse) team;
        try
        {
            team = await model.SeveralShareTargetsAsync();
        }
        catch (Exception error)
        {
            model.Message = AppModel.Describe(error);
            return;
        }
        if (asking is not null || !model.HasSeveral || model.Phase != Phase.Unlocked)
        {
            return;
        }
        shareShown = null;
        shareSeveral = team.Targets;
        ShareTitle.Text = $"Share {model.Several.Count:N0} logins";
        ShareText.Text = team.Targets.Count > 0 ? ""
            : "There's no one approved to share with yet. " + (model.Me?.IsOwner == true
                ? "Invite people with the Mac app or the CLI, then approve them once they've joined."
                : "The owner approves people as they join.");
        ShareText.Visibility = Visible(ShareText.Text.Length > 0);
        FillShareChoices(team.Targets, picked: null, Role.Edit);
        SharePickPanel.Visibility = Visible(team.Targets.Count > 0);
        SharePeopleTitle.Visibility = SharePeopleCard.Visibility = Visibility.Collapsed;
        ShareGroupsTitle.Visibility = ShareGroupsCard.Visibility = Visibility.Collapsed;
        ShareLoginsPanel.Visibility = Visibility.Visible;
        ShareFoot.Visibility = Visibility.Collapsed;
        ShowShareProblem(null);
        ShareCancelButton.Visibility = Visibility.Visible;
        UpdateShareNote();
        ShareOverlay.Visibility = Visibility.Visible;
        _ = Dispatcher.BeginInvoke(DispatcherPriority.Input, () =>
        {
            if (SharePickPanel.Visibility == Visibility.Visible)
            {
                ShareWithBox.Focus();
            }
            else
            {
                ShareCancelButton.Focus();
            }
        });
    }

    private void ShowShareProblem(string? problem)
    {
        ShareProblem.Text = problem ?? "";
        ShareProblem.Visibility = Visible(problem is not null);
    }

    /// Who will see it, under the pickers, and whether Share can go ahead.
    private void UpdateShareNote()
    {
        if (shareSeveral is not null)
        {
            UpdateShareSeveralNote();
            return;
        }
        if (shareShown is not { } state)
        {
            return;
        }
        var target = (ShareWithBox.SelectedItem as ComboBoxItem)?.Tag as ShareTarget;
        var who = target is null ? "" : target.IsGroup ? $"Everyone in {target.Name}" : target.Name;
        ShareNote.Text = target is null ? ""
            : state.Folder is { } shared
                ? target.IsGroup
                    ? $"{who} will see every login in “{shared}”, including ones added later, and so will anyone who joins the group."
                    : $"{who} will see every login in “{shared}”, including ones added later."
            : who + " will see this login" + (state.Item?.Folder is { } folder ? $", not the rest of “{folder}”." : ".");
        ShareNote.Visibility = Visible(ShareNote.Text.Length > 0);
        var manages = ManagesShown(state);
        ShareDoneButton.IsEnabled = !shareBusy && (!manages || target is not null);
        ShareWithBox.IsEnabled = ShareRoleBox.IsEnabled = !shareBusy;
    }

    /// Who will see them, which stay as they are, and how many Share shares.
    private void UpdateShareSeveralNote()
    {
        var target = (ShareWithBox.SelectedItem as ComboBoxItem)?.Tag as ShareTarget;
        ShareNote.Text = target is null ? ""
            : (target.IsGroup ? $"Everyone in {target.Name}" : target.Name)
                + " will see these logins, not the rest of their folders. Who already has each one stays as it is.";
        ShareNote.Visibility = Visible(ShareNote.Text.Length > 0);
        var logins = model.SeveralToShare(target);
        ShareLoginsList.ItemsSource = logins.Select(login => new ShareLoginRow(login.Row, login.Stays)).ToList();
        var shareable = logins.Count(login => login.Stays is null);
        ShareDoneButton.Content = shareable == 1 ? "Share 1 login" : $"Share {shareable:N0} logins";
        ShareDoneButton.IsEnabled = !shareBusy && target is not null && shareable > 0;
        ShareWithBox.IsEnabled = ShareRoleBox.IsEnabled = !shareBusy;
    }

    private void ShareWithChanged(object sender, SelectionChangedEventArgs e)
    {
        if (!fillingChoices)
        {
            UpdateShareNote();
        }
    }

    private async void ShareDoneClicked(object sender, RoutedEventArgs e) => await ShareChosenAsync();

    private async Task ShareChosenAsync()
    {
        if (shareSeveral is not null)
        {
            if ((ShareWithBox.SelectedItem as ComboBoxItem)?.Tag is ShareTarget chosen
                && ShareRoleBox.SelectedItem is ComboBoxItem { Tag: Role chosenRole } && ShareDoneButton.IsEnabled)
            {
                // Its progress shows in a dialog of its own.
                CloseShare();
                await model.ShareSeveralAsync(chosen, chosenRole);
            }
            return;
        }
        if (shareShown is not { } state || shareBusy)
        {
            return;
        }
        if (!ManagesShown(state))
        {
            CloseShare();
            return;
        }
        if ((ShareWithBox.SelectedItem as ComboBoxItem)?.Tag is not ShareTarget target
            || ShareRoleBox.SelectedItem is not ComboBoxItem { Tag: Role role })
        {
            return;
        }
        shareBusy = true;
        ShareBar.Visibility = Visibility.Visible;
        UpdateShareNote();
        var problem = state.Item is { } item
            ? await model.ShareAsync(item, target, role)
            : await model.ShareFolderAsync(state.Folder!, target, role);
        shareBusy = false;
        ShareBar.Visibility = Visibility.Collapsed;
        if (shareShown != state)
        {
            return;
        }
        if (problem is null)
        {
            CloseShare();
        }
        else
        {
            ShowShareProblem(problem);
            UpdateShareNote();
        }
    }

    private void ShareCancelClicked(object sender, RoutedEventArgs e) => CloseShare();

    private void CloseShare()
    {
        if (ShareOverlay.Visibility != Visibility.Visible)
        {
            return;
        }
        shareShown = null;
        shareSeveral = null;
        ShareOverlay.Visibility = Visibility.Collapsed;
        SharePeople.ItemsSource = null;
        ShareGroups.ItemsSource = null;
        ShareLoginsList.ItemsSource = null;
        LoginList.Focus();
    }

    /// A row's role, as a menu: the roles, the current one checked, then Remove.
    private void AccessRoleClicked(object sender, RoutedEventArgs e)
    {
        if (sender is not Button { DataContext: AccessRow row } button || shareShown is null || shareBusy)
        {
            return;
        }
        var menu = new ContextMenu();
        // Someone who doesn't manage a folder can only leave it.
        if (ManagesShown(shareShown))
        {
            foreach (var (role, label) in Roles)
            {
                var entry = new MenuItem { Header = label, IsCheckable = true, IsChecked = role == row.Role };
                entry.Click += async (_, _) => await ChangeAccessAsync(row, role);
                menu.Items.Add(entry);
            }
            menu.Items.Add(new Separator());
        }
        var remove = new MenuItem { Header = Literal(row.RemoveTitle) };
        remove.Click += async (_, _) => await ChangeAccessAsync(row, role: null);
        menu.Items.Add(remove);
        Open(menu, button, fromRight: true);
    }

    /// Gives a row another role, or takes it off with none, then shows who has it now.
    private async Task ChangeAccessAsync(AccessRow row, Role? role)
    {
        if (shareShown is not { } state || shareBusy || role == row.Role)
        {
            return;
        }
        shareBusy = true;
        row.Busy = true;
        UpdateShareNote();
        if (state.Folder is { } folder)
        {
            var folderProblem = role is { } folderRole
                ? await model.SetFolderShareRoleAsync(folder, row.With, folderRole)
                : await model.UnshareFolderAsync(folder, row.With, row.Name);
            // Leaving it takes it out of your list: nothing more to show.
            if (folderProblem is null && !model.FolderExists(folder))
            {
                shareBusy = false;
                CloseShare();
                return;
            }
            var again = await model.FolderSharingAsync(folder);
            shareBusy = false;
            row.Busy = false;
            if (shareShown == state && again is not null)
            {
                ShowShare(again with { Problem = folderProblem ?? again.Problem }, fresh: false);
            }
            return;
        }
        var shown = state.Item!;
        var problem = role is { } changed
            ? await model.SetShareRoleAsync(shown, row.With, changed)
            : await model.UnshareAsync(shown, row.With);
        // Leaving it takes it out of your list: nothing more to show.
        if (problem is null && model.Selected?.Id != shown.Id)
        {
            shareBusy = false;
            CloseShare();
            return;
        }
        var item = model.Selected?.Item is { } now && now.Id == shown.Id ? now : shown;
        var fresh = await model.SharingAsync(item);
        shareBusy = false;
        row.Busy = false;
        if (shareShown != state || fresh is null)
        {
            return;
        }
        ShowShare(fresh with { Problem = problem ?? fresh.Problem }, fresh: false);
    }

    /// The dialog's keys: Escape cancels, Enter shares, unless a list of choices is open.
    private bool ShareKeyPressed(KeyEventArgs e)
    {
        if (ShareOverlay.Visibility != Visibility.Visible)
        {
            return false;
        }
        if (ShareWithBox.IsDropDownOpen || ShareRoleBox.IsDropDownOpen)
        {
            return true;
        }
        if (e.Key == Key.Escape)
        {
            CloseShare();
            e.Handled = true;
        }
        else if (e.Key == Key.Enter && Keyboard.FocusedElement is not Button)
        {
            _ = ShareChosenAsync();
            e.Handled = true;
        }
        return true;
    }
}
