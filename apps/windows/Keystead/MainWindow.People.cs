using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Media;
using System.Windows.Threading;
using Keystead.Core;

namespace Keystead;

/// People and Groups, as on the Mac: each a list, and the one selected with what can be done
/// about it in cards, built here as the account page's are drawn. Inviting, approving,
/// helping someone recover or approving their new Recovery Kit, and removing them are the
/// owner's; a group's managers change who's in it.
public partial class MainWindow
{
    /// The person and group whose cards show, so they're built again only when they change.
    private PersonRow? shownPerson;
    private GroupRow? shownGroup;
    private int shownPersonToChange = -1;

    private void ShowTeam()
    {
        PeoplePane.Visibility = Visible(model.IsPeoplePage);
        GroupsPane.Visibility = Visible(model.IsGroupsPage);
        PeopleEmpty.Visibility = Visible(model.PeopleEmptyText.Length > 0);
        GroupsEmpty.Visibility = Visible(model.GroupsEmptyText.Length > 0);
        InviteButton.IsEnabled = model.IsOwner;
        InviteButton.ToolTip = model.IsOwner ? "Invite someone to your team" : "Only the owner invites people";
        NewGroupButton.IsEnabled = model.IsOwner;
        NewGroupButton.ToolTip = model.IsOwner ? "New group" : "Only the owner makes groups";

        var person = model.SelectedPerson;
        NoPersonSelected.Visibility = Visible(person is null && model.PeopleRows.Count > 0);
        PersonPanel.Visibility = Visible(person is not null);
        var toChange = person?.User is { } user ? model.ToChangeCountFor(user.UserId) : 0;
        if (person is not null && (!ReferenceEquals(person, shownPerson) || toChange != shownPersonToChange))
        {
            ShowPerson(person);
        }
        shownPerson = person;
        shownPersonToChange = toChange;

        var group = model.SelectedGroup;
        NoGroupSelected.Visibility = Visible(group is null && model.GroupRows.Count > 0);
        GroupPanel.Visibility = Visible(group is not null);
        if (group is not null && (!ReferenceEquals(group, shownGroup) || shownPictures != model.PicturesRevision))
        {
            ShowGroup(group);
        }
        shownGroup = group;
        shownPictures = model.PicturesRevision;
    }

    private int shownPictures = -1;

    // MARK: Cards

    private Border Card(params UIElement[] rows)
    {
        var stack = new StackPanel();
        for (var index = 0; index < rows.Length; index++)
        {
            stack.Children.Add(index == 0 ? rows[index] : new Border
            {
                BorderThickness = new Thickness(0, 1, 0, 0),
                Child = rows[index],
            }.WithResource(Border.BorderBrushProperty, "DividerStrokeColorDefaultBrush"));
        }
        var card = new Border { Child = stack, Margin = new Thickness(0, 0, 0, 8) };
        card.Style = (Style)FindResource("Card");
        return card;
    }

    /// A row with what it's about on the left and its button on the right, as the account
    /// page's are.
    private DockPanel ActionRow(string title, string? detail, string button, Func<Task> click, bool enabled = true, string? tip = null)
    {
        var row = new DockPanel { Margin = new Thickness(16, 10, 12, 10) };
        var action = new Button
        {
            Content = button, Padding = new Thickness(14, 5, 14, 5), MinWidth = 96, VerticalAlignment = VerticalAlignment.Center,
            IsEnabled = enabled, ToolTip = tip,
        };
        action.Click += async (_, _) => await click();
        DockPanel.SetDock(action, Dock.Right);
        row.Children.Add(action);
        var text = new StackPanel { VerticalAlignment = VerticalAlignment.Center, Margin = new Thickness(0, 0, 16, 0) };
        text.Children.Add(new TextBlock { Text = title, TextWrapping = TextWrapping.Wrap });
        if (detail is not null)
        {
            text.Children.Add(Secondary(detail));
        }
        row.Children.Add(text);
        return row;
    }

    private Grid ValueRow(string label, string value)
    {
        // The value where a login's are, by its own column: not the style's indent as well.
        var row = new Grid { Style = (Style)FindResource("SettingRow") };
        row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(130) });
        row.ColumnDefinitions.Add(new ColumnDefinition());
        var name = new TextBlock { Text = label, Style = (Style)FindResource("SettingLabel") };
        var shown = new TextBlock { Text = value, Style = (Style)FindResource("SettingValue"), Margin = new Thickness(0) };
        Grid.SetColumn(shown, 1);
        row.Children.Add(name);
        row.Children.Add(shown);
        return row;
    }

    private static TextBlock TextRow(string text) =>
        new() { Text = text, TextWrapping = TextWrapping.Wrap, Margin = new Thickness(16, 12, 16, 12) };

    private static TextBlock Secondary(string text)
    {
        var block = new TextBlock { Text = text, FontSize = 12, TextWrapping = TextWrapping.Wrap };
        block.SetResourceReference(TextBlock.ForegroundProperty, "TextFillColorSecondaryBrush");
        return block;
    }

    private TextBlock Foot(string text)
    {
        var block = new TextBlock { Text = text, Style = (Style)FindResource("SectionFoot"), Margin = new Thickness(2, -2, 0, 12) };
        return block;
    }

    private static TextBlock Heading(string text) =>
        new() { Text = text, FontWeight = FontWeights.SemiBold, Margin = new Thickness(2, 8, 0, 8), TextWrapping = TextWrapping.Wrap };

    private static Border Caution(string text)
    {
        var bar = new Border
        {
            Margin = new Thickness(0, 0, 0, 10), Padding = new Thickness(12, 9, 12, 9), CornerRadius = new CornerRadius(4),
            BorderThickness = new Thickness(1),
        };
        bar.SetResourceReference(Border.BackgroundProperty, "SystemFillColorCautionBackgroundBrush");
        bar.SetResourceReference(Border.BorderBrushProperty, "CardStrokeColorDefaultBrush");
        var row = new DockPanel();
        var glyph = new TextBlock
        {
            Text = "", FontFamily = Tiles.IconFont, FontSize = 16, Margin = new Thickness(0, 1, 10, 0),
            VerticalAlignment = VerticalAlignment.Top,
        };
        glyph.SetResourceReference(TextBlock.ForegroundProperty, "SystemFillColorCautionBrush");
        row.Children.Add(glyph);
        row.Children.Add(new TextBlock { Text = text, TextWrapping = TextWrapping.Wrap });
        bar.Child = row;
        return bar;
    }

    // MARK: People

    private void ShowPerson(PersonRow row)
    {
        PersonPicture.PersonName = row.Name;
        PersonPicture.Picture = row.Picture;
        PersonName.Text = row.Title;
        PersonStatus.Text = row.IsMe ? $"You · {row.Status}" : row.Status;
        var user = row.User;
        var active = user is { Approved: true, Removed: false };
        ApprovePersonButton.IsEnabled = model.IsOwner && row.Waiting;
        ApprovePersonButton.ToolTip = ApprovePersonButton.IsEnabled
            ? $"Approve {row.Name} once they've read out their fingerprint"
            : "Approve someone waiting to join; only the owner can";
        SharePersonButton.IsEnabled = active && !row.IsMe && model.FolderNames.Any(model.ManagesFolder);
        SharePersonButton.ToolTip = $"Share a folder with {row.Name}";
        PersonMoreButton.IsEnabled = model.IsOwner && active && user is { IsOwner: false };

        var cards = PersonCards.Children;
        cards.Clear();
        if (row.Invite is { } invite)
        {
            cards.Add(Card(
                ValueRow("Invited", AppModel.Day(invite.CreatedAt)),
                ValueRow("Works until", AppModel.Day(invite.ExpiresAt)),
                ActionRow("Stop this invite working", null, "Revoke invite…", () => RevokeInviteAsync(invite), model.IsOwner)));
            cards.Add(Foot($"{invite.Name} joins by pasting the invite you sent into Keystead. Keystead doesn't keep the "
                + "invite itself: if it's lost or went to the wrong person, revoke it and invite them again."));
            return;
        }
        if (user is null)
        {
            return;
        }
        if (row.IsMe)
        {
            cards.Add(Card(ActionRow("Your account", "Your fingerprint, Recovery Kit, devices and escrow are on your account page.",
                "Open…", () => { model.ShowAccount(); return Task.CompletedTask; })));
            if (!user.Approved)
            {
                cards.Add(Foot("The owner's Keystead approves you the next time it syncs, if you joined with an invite from "
                    + "Keystead 0.18.0 or later. If not, read them your fingerprint, in person or on a call."));
            }
            return;
        }
        if (!user.Approved && !user.Removed)
        {
            if (model.IsOwner && user.InviteMismatch)
            {
                cards.Add(Caution($"The keys on the server for {user.Name} don't match the invite you sent them. The server "
                    + "may have swapped them."));
            }
            if (model.IsOwner)
            {
                cards.Add(Card(ActionRow("Their fingerprint", null, "Approve…", () => ApprovePersonAsync(user))));
                cards.Add(Foot((user.InviteMismatch
                    ? $"Approve {user.Name} only if the fingerprint they read out matches. "
                    : $"{user.Name} has joined. ")
                    + "Ask them to read out the fingerprint their Keystead shows, in person or on a call, to prove the keys "
                    + "on the server are really theirs."));
            }
            else
            {
                cards.Add(Card(TextRow("Waiting for the owner to approve them.")));
            }
            return;
        }
        if (user.Removed)
        {
            cards.Add(Card(TextRow("Their devices no longer work, and nobody can share with them.")));
            AddToChangeCard(user);
            return;
        }
        AddToChangeCard(user);
        if (model.HasSoftwareDevice(user.UserId))
        {
            cards.Add(Card(ActionRow("Uses a device without a TPM",
                "Only a Keystead password protects the keys on it. Your account page says whether your team can add more.",
                "Open…", () => { model.ShowAccount(); ScrollAccountPageToDevices(); return Task.CompletedTask; })));
        }
        if (model.IsOwner && !user.IsOwner)
        {
            cards.Add(Heading(user.KitChange ? $"{user.Name} is changing their Recovery Kit" : $"If {user.Name} loses everything"));
            if (user.Recovering && user.KitChange)
            {
                cards.Add(Card(ActionRow("Their new Recovery Kit waits for you", null, "Approve…", () => ShowHelpAsync(user))));
            }
            else if (user.Recovering)
            {
                cards.Add(Card(ActionRow("A recovery is waiting for you", null, "Continue…", () => ShowHelpAsync(user))));
            }
            else
            {
                cards.Add(Card(
                    ValueRow("Escrow", user.Escrow ? "On" : "Off"),
                    ActionRow("Help them back in", "If they lose every device and their Recovery Kit.", "Help recover…",
                        () => ShowHelpAsync(user))));
            }
            cards.Add(Foot(user.KitChange
                ? "Approve it once they read you the fingerprint their device shows for it. Their other devices are signed "
                    + "out then."
                : user.Escrow
                ? "With new keys, what's shared with them comes back, and their own logins and folders too: they keep them "
                    + "in escrow with you."
                : "With new keys, what's shared with them comes back. Their own logins and the folders only they're in "
                    + "don't: escrow is off."));
        }
    }

    /// The passwords someone could see before losing access that you can change, if any.
    private void AddToChangeCard(User user)
    {
        var count = model.ToChangeCountFor(user.UserId);
        if (count == 0)
        {
            return;
        }
        var row = new DockPanel { Margin = new Thickness(16, 10, 12, 10) };
        var buttons = new StackPanel { Orientation = Orientation.Horizontal };
        var keep = new Button { Content = "Keep all…", Padding = new Thickness(14, 5, 14, 5) };
        keep.Click += async (_, _) => await KeepAllAsync(user);
        var show = new Button { Content = "Show", Padding = new Thickness(14, 5, 14, 5), Margin = new Thickness(8, 0, 0, 0) };
        show.Click += (_, _) => model.ShowToChange();
        buttons.Children.Add(keep);
        buttons.Children.Add(show);
        DockPanel.SetDock(buttons, Dock.Right);
        row.Children.Add(buttons);
        row.Children.Add(new TextBlock
        {
            Text = count == 1 ? "1 password to change" : $"{count} passwords to change", VerticalAlignment = VerticalAlignment.Center,
        });
        PersonCards.Children.Add(Card(row));
        if (model.ToChangeSince(user.UserId) is { } since)
        {
            PersonCards.Children.Add(Foot($"{user.Name} could see them until losing access on {AppModel.Day(since)}."));
        }
    }

    private async Task KeepAllAsync(User user)
    {
        var answer = await AskAsync($"Keep every password {user.Name} could see?",
            $"They come off To change without new passwords. Do this when {user.Name} only moved to another team; after "
                + "someone leaves, change them instead.", ["Keep all", "Cancel"]);
        if (answer == 0 && await model.KeepAllToChangeAsync(user) is { } problem)
        {
            model.Message = problem;
        }
    }

    private async void InviteClicked(object sender, RoutedEventArgs e) => await InviteAsync();

    /// A single-use invite, then the line to send them.
    private async Task InviteAsync()
    {
        if (!model.IsOwner || asking is not null)
        {
            return;
        }
        var (answer, name) = await AskForTextAsync("Invite someone",
            "Keystead makes an invite that works once, to send them. Once they've joined, they show up here.", "",
            "Name, as your team will see them", "Create invite");
        if (answer != 0 || await model.InviteAsync(name) is not { } invitation)
        {
            return;
        }
        ShowInviteLine(name.Trim(), invitation);
    }

    private void ShowInviteLine(string name, Invitation invitation)
    {
        helping = null;
        helpLine = invitation.Command;
        helpWhat = $"the invite for {name}";
        HelpTitle.Text = $"Send {name} this invite";
        HelpText.Text = $"Send it to {name} directly, for example in a private message: whoever has it can join as them. "
            + "It works once" + (invitation.ExpiresAt is { } until ? $", until {AppModel.Day(until)}" : "") + ".";
        HelpLineHeading.Visibility = Visibility.Collapsed;
        HelpLine.Text = invitation.Command;
        HelpLineFoot.Text = (invitation.Key is null
            ? "They paste it into Keystead's welcome screen, with Keystead 0.20.0 or later. Once they've joined, they show "
                + "up under People: approve them after they read you their fingerprint."
            : "They paste it into Keystead's welcome screen, with Keystead 0.20.0 or later. Once they've joined, your "
                + "Keystead approves them on its own.")
            + (invitation.ExpiresAt is null ? "" : " Until then, you can revoke the invite from People.");
        HelpLinePanel.Visibility = Visibility.Visible;
        HelpWaiting.Visibility = HelpSignOutPanel.Visibility = HelpFingerprintPanel.Visibility = Visibility.Collapsed;
        HelpCancelButton.Visibility = HelpCloseButton.Visibility = Visibility.Collapsed;
        HelpPrimaryButton.Content = "Done";
        ShowHelpProblem(null);
        HelpOverlay.Visibility = Visibility.Visible;
    }

    private async Task RevokeInviteAsync(PendingInvitation invite)
    {
        var answer = await AskAsync($"Revoke the invite for {invite.Name}?",
            "The invite you sent stops working at once. You can invite them again at any time.", ["Revoke invite", "Cancel"], accent: 1);
        if (answer == 0 && await model.RevokeInviteAsync(invite) is { } problem)
        {
            model.Message = problem;
        }
    }

    private async void ApprovePersonClicked(object sender, RoutedEventArgs e)
    {
        if (model.SelectedPerson?.User is { } user)
        {
            await ApprovePersonAsync(user);
        }
    }

    /// Asks for the fingerprint they read out, again with why if it doesn't match.
    private async Task ApprovePersonAsync(User user)
    {
        var text = $"Ask {user.Name} to read out the fingerprint their Keystead shows, in person or on a call, not by "
            + $"message. Keystead checks it against the keys they joined with. Once approved, {user.Name} can see the "
            + "folders and logins you share with them.";
        var typed = "";
        string? problem = null;
        while (true)
        {
            var (answer, fingerprint) = await AskForTextAsync($"Approve {user.Name}", problem is null ? text : $"{problem}\n\n{text}",
                typed, "Fingerprint", "Approve");
            if (answer != 0)
            {
                return;
            }
            typed = fingerprint;
            problem = await model.ApproveAsync(user, fingerprint);
            if (problem is null)
            {
                return;
            }
        }
    }

    private async void SharePersonFolderClicked(object sender, RoutedEventArgs e)
    {
        if (model.SelectedPerson?.User is { } user)
        {
            await ShareFolderWithAsync(ShareWith.Person(user.UserId), user.Name, isGroup: false);
        }
    }

    /// Picks one of the folders you manage, then shares it with them, picked in its dialog.
    private async Task ShareFolderWithAsync(ShareWith with, string name, bool isGroup)
    {
        var folders = model.FolderNames.Where(model.ManagesFolder).Order(StringComparer.CurrentCultureIgnoreCase).ToList();
        var picked = await PickAsync($"Share a folder with {name}", "Which folder: a few letters of its name find it.", "Next",
            "No folders match", FolderPicks(folders));
        if (picked is not null)
        {
            await ShowFolderShareAsync(picked, new ShareTarget(with, name, isGroup));
        }
    }

    private void PersonMoreClicked(object sender, RoutedEventArgs e)
    {
        if (model.SelectedPerson?.User is not { } user)
        {
            return;
        }
        var menu = new ContextMenu();
        var help = new MenuItem
        {
            Header = user.KitChange ? "Approve new kit…" : user.Recovering ? "Continue recovery…" : "Help recover…",
            Icon = MenuIcons.Of(user.KitChange ? MenuIcons.Approve : MenuIcons.Recover),
        };
        help.Click += async (_, _) => await ShowHelpAsync(user);
        menu.Items.Add(help);
        menu.Items.Add(new Separator());
        var remove = new MenuItem { Header = "Remove from team…", Icon = MenuIcons.Of(MenuIcons.RemovePerson) };
        remove.Click += async (_, _) => await RemoveUserAsync(user);
        menu.Items.Add(remove);
        Open(menu, PersonMoreButton, fromRight: true);
    }

    private async Task RemoveUserAsync(User user)
    {
        var answer = await AskAsync($"Remove {user.Name} from the team?",
            "Their devices stop working right away, and they lose every folder and login. Folders they were in get new keys, "
                + "so they can't read what's saved afterwards.\n\nPasswords they've already seen can't be taken back. Change "
                + "the important ones.", ["Remove", "Cancel"], accent: 1);
        if (answer == 0 && await model.RemoveUserAsync(user) is { } problem)
        {
            model.Message = problem;
        }
    }

    // MARK: Helping someone recover

    private User? helping;
    private string? helpLine;
    private string helpWhat = "";
    private PendingRecovery? helpRequest;
    private bool helpLoaded;
    private bool helpSignedOut;
    private bool helpBusy;
    private bool helpAsking;
    private RecoveryApproval? helpApproved;
    private DispatcherTimer? helpTimer;

    private bool HelpClaimed => helpRequest?.Claimed == true;
    private bool HelpKitChange => helpRequest?.KitChange ?? helping?.KitChange ?? false;

    /// Help recover, Continue recovery or Approve new kit: where it stands is asked again
    /// every few seconds until their new device is ready.
    private async Task ShowHelpAsync(User user)
    {
        helping = user;
        helpLine = null;
        helpRequest = null;
        helpLoaded = false;
        helpSignedOut = false;
        helpApproved = null;
        HelpSignOut.IsChecked = false;
        HelpFingerprint.Text = "";
        ShowHelpProblem(null);
        ShowHelpState();
        HelpOverlay.Visibility = Visibility.Visible;
        helpTimer?.Stop();
        helpTimer = new DispatcherTimer { Interval = TimeSpan.FromSeconds(3) };
        helpTimer.Tick += async (_, _) => await AskHowHelpStandsAsync();
        await AskHowHelpStandsAsync();
        helpTimer?.Start();
    }

    private async Task AskHowHelpStandsAsync()
    {
        // A slow server: one question at a time.
        if (helping is not { } user || helpApproved is not null || helpAsking)
        {
            return;
        }
        helpAsking = true;
        try
        {
            helpRequest = await model.RecoveryRequestAsync(user);
        }
        catch (Exception error)
        {
            ShowHelpProblem(AppModel.Describe(error));
        }
        finally
        {
            helpAsking = false;
        }
        if (helping != user)
        {
            return;
        }
        helpLoaded = true;
        if (HelpClaimed)
        {
            helpTimer?.Stop();
        }
        ShowHelpState();
    }

    private void ShowHelpState()
    {
        if (helping is not { } user)
        {
            return;
        }
        HelpBar.Visibility = Visible(helpBusy || !helpLoaded);
        HelpTitle.Text = HelpKitChange ? $"Approve {user.Name}'s new Recovery Kit" : $"Help {user.Name} recover";
        HelpLineHeading.Visibility = Visibility.Visible;
        HelpLinePanel.Visibility = HelpWaiting.Visibility = HelpSignOutPanel.Visibility = HelpFingerprintPanel.Visibility
            = Visibility.Collapsed;
        HelpCancelButton.Visibility = Visible(helpApproved is null && helpRequest is not null);
        HelpCancelButton.Content = HelpKitChange ? "Cancel change" : "Cancel recovery";
        HelpCloseButton.Visibility = Visible(helpApproved is null);
        HelpPrimaryButton.Visibility = Visibility.Visible;
        HelpPrimaryButton.IsEnabled = !helpBusy;
        if (helpApproved is { } approved)
        {
            HelpTitle.Text = HelpKitChange ? $"{approved.Name}'s new Recovery Kit is approved" : $"{approved.Name}'s new keys are approved";
            HelpText.Text = HelpKitChange
                ? "The device they changed it on moves to it at its next sync, and their other devices are signed out. Their "
                    + "old kit opens nothing any more."
                : "Their old devices no longer work. What's shared with them comes back as everyone's Keystead syncs."
                    + (approved.OwnLogins ? "" : " Their own logins and the folders only they were in don't come back: escrow was off.");
            HelpPrimaryButton.Content = "Done";
            return;
        }
        if (!helpLoaded)
        {
            HelpText.Text = "Asking the server where it stands…";
            HelpPrimaryButton.Visibility = Visibility.Collapsed;
            return;
        }
        if (HelpClaimed)
        {
            HelpText.Text = HelpKitChange
                ? $"{user.Name} is changing their Recovery Kit. Ask them to read out the fingerprint their device shows for "
                    + "it, in person or on a call, and type it here."
                : $"{user.Name}'s new device is ready. Ask them to read out the fingerprint it shows, in person or on a call, "
                    + "and type it here.";
            HelpFingerprintPanel.Visibility = Visibility.Visible;
            HelpFingerprintFoot.Text = HelpKitChange
                ? "If it doesn't match, don't approve: someone with their old kit may have started it. Their other devices "
                    + "are signed out when you approve; the one that started it stays."
                : "If it doesn't match, don't approve: someone else may have used the line. " + (helpRequest!.Escrow
                    ? "Their own logins and folders come back too: they're in escrow."
                    : "Their own logins and the folders only they're in won't come back: escrow is off.");
            HelpPrimaryButton.Content = "Approve";
            _ = Dispatcher.BeginInvoke(DispatcherPriority.Input, () => HelpFingerprint.Focus());
            return;
        }
        HelpText.Text = helpLine is null && helpRequest is null
            ? $"Make {user.Name} a one-time line. With it, their new device asks for new keys, and you approve them once "
                + "they read you its fingerprint."
            : helpLine is null
            ? "A line was sent earlier. Make a new one if they don't have it; the old one stops working."
            : "";
        HelpText.Text += helpSignedOut ? $"{(HelpText.Text.Length > 0 ? " " : "")}{user.Name}'s devices are signed out." : "";
        if (helpLine is { } line)
        {
            HelpLinePanel.Visibility = Visibility.Visible;
            HelpLineHeading.Text = $"Send {user.Name} this line, privately";
            HelpLine.Text = line;
            HelpLineFoot.Text = "For example in a direct message. On a new PC or Mac they choose Recover your account, then "
                + "Recover with your team owner's help, and paste it. It works once, for a week.";
        }
        if (helpLine is not null || helpRequest is not null)
        {
            HelpWaiting.Visibility = Visibility.Visible;
            HelpWaitingText.Text = $"Waiting for {user.Name} to use it…";
        }
        if (!helpSignedOut && helpLine is null)
        {
            HelpSignOutPanel.Visibility = Visibility.Visible;
            HelpSignOut.Content = $"Sign out {user.Name}'s devices now";
            HelpSignOutFoot.Text = $"A lost device that still works could cancel this recovery. If {user.Name} still has one "
                + "after all, their Recovery Kit gets them back in.";
        }
        HelpPrimaryButton.Content = helpLine is null && helpRequest is null ? "Create line" : "New line";
    }

    private void ShowHelpProblem(string? problem)
    {
        HelpProblem.Text = problem ?? "";
        HelpProblem.Visibility = Visible(problem is not null);
    }

    private async void HelpPrimaryClicked(object sender, RoutedEventArgs e) => await HelpPrimaryAsync();

    private async Task HelpPrimaryAsync()
    {
        if (helping is not { } user || helpApproved is not null)
        {
            CloseHelp();
            return;
        }
        if (helpBusy)
        {
            return;
        }
        helpBusy = true;
        ShowHelpProblem(null);
        ShowHelpState();
        try
        {
            if (HelpClaimed)
            {
                helpApproved = await model.ApproveRecoveryAsync(user, HelpFingerprint.Text);
            }
            else
            {
                var signOut = !helpSignedOut && HelpSignOut.IsChecked == true;
                helpLine = await model.StartRecoveryAsync(user, signOut);
                helpSignedOut |= signOut;
                helpWhat = $"the line for {user.Name}";
                helpRequest = await model.RecoveryRequestAsync(user);
            }
        }
        catch (Exception error)
        {
            ShowHelpProblem(AppModel.Describe(error));
        }
        finally
        {
            helpBusy = false;
        }
        if (helping == user)
        {
            ShowHelpState();
        }
    }

    private async void HelpCancelClicked(object sender, RoutedEventArgs e)
    {
        if (helping is not { } user || helpBusy)
        {
            return;
        }
        try
        {
            await model.CancelRecoveryForAsync(user);
            CloseHelp();
        }
        catch (Exception error)
        {
            ShowHelpProblem(AppModel.Describe(error));
        }
    }

    private async void HelpCopyClicked(object sender, RoutedEventArgs e)
    {
        var line = HelpLine.Text;
        if (line.Length > 0)
        {
            var problem = await model.CopyLineAsync(line, helpWhat);
            if (HelpLine.Text == line)
            {
                ShowHelpProblem(string.IsNullOrEmpty(problem) ? null : problem);
            }
        }
    }

    private void HelpCloseClicked(object sender, RoutedEventArgs e) => CloseHelp();

    private void HelpFingerprintKeyDown(object sender, KeyEventArgs e)
    {
        if (e.Key == Key.Enter)
        {
            e.Handled = true;
            _ = HelpPrimaryAsync();
        }
    }

    private void CloseHelp()
    {
        helpTimer?.Stop();
        helpTimer = null;
        helping = null;
        helpLine = null;
        HelpLine.Text = "";
        HelpFingerprint.Text = "";
        HelpOverlay.Visibility = Visibility.Collapsed;
        _ = model.ReloadPeopleAsync();
    }

    /// The dialog's keys: Escape closes it, as Close does.
    private bool HelpKeyPressed(KeyEventArgs e)
    {
        if (HelpOverlay.Visibility != Visibility.Visible)
        {
            return false;
        }
        if (e.Key == Key.Escape)
        {
            CloseHelp();
            e.Handled = true;
        }
        return true;
    }

    // MARK: Groups

    private void ShowGroup(GroupRow row)
    {
        var group = row.Group;
        GroupName.Text = group.Name;
        GroupSummaryText.Text = row.Summary;
        AddToGroupButton.IsEnabled = group.CanAdd;
        AddToGroupButton.ToolTip = group.CanAdd
            ? $"Add someone to {group.Name}"
            : $"Only someone in {group.Name} who manages it can add people";
        ShareGroupButton.IsEnabled = model.FolderNames.Any(model.ManagesFolder);
        ShareGroupButton.ToolTip = $"Share a folder with everyone in {group.Name}";
        GroupMoreButton.IsEnabled = group.CanManage || group.IsMember;

        var cards = GroupCards.Children;
        cards.Clear();
        var members = group.Members
            .OrderBy(member => member.IsManager ? 0 : 1)
            .ThenBy(member => member.Name, StringComparer.CurrentCultureIgnoreCase)
            .Select(member => (UIElement)MemberRow(group, member))
            .ToArray();
        cards.Add(Card(members.Length > 0 ? members : [TextRow("No one is in this group.")]));
        cards.Add(Foot($"Folders and logins shared with {group.Name} reach everyone in it, including people added later. "
            + "Taking someone out gives it new keys."
            + (group.CanManage && !group.CanAdd
                ? " Only managers who are in the group can add people, as that hands them its key."
                : "")));
    }

    /// Someone in a group: their initials, name, whether they manage it, and for its
    /// managers a menu to change that or take them out.
    private DockPanel MemberRow(GroupSummary group, GroupMember member)
    {
        var row = new DockPanel { MinHeight = 44, Margin = new Thickness(14, 0, 8, 0) };
        if (group.CanManage)
        {
            var more = new Button
            {
                Content = new TextBlock { Text = "", FontFamily = Tiles.IconFont, FontSize = 14 },
                Style = (Style)FindResource("IconButton"), Width = 32, Height = 32, VerticalAlignment = VerticalAlignment.Center,
                ToolTip = $"Manage {member.Name}",
            };
            AutomationPropertiesName(more, $"Manage {member.Name}");
            more.Click += (_, _) =>
            {
                var menu = new ContextMenu();
                var manage = new MenuItem
                {
                    Header = member.IsManager ? "Stop managing the group" : "Make manager",
                    Icon = MenuIcons.Of(MenuIcons.Manager),
                };
                manage.Click += async (_, _) => await GroupProblemAsync(model.SetGroupManagerAsync(group, member, !member.IsManager));
                menu.Items.Add(manage);
                if (!member.IsMe)
                {
                    var remove = new MenuItem { Header = "Remove from group", Icon = MenuIcons.Of(MenuIcons.RemovePerson) };
                    remove.Click += async (_, _) => await GroupProblemAsync(model.RemoveFromGroupAsync(group, member));
                    menu.Items.Add(remove);
                }
                Open(menu, more, fromRight: true);
            };
            DockPanel.SetDock(more, Dock.Right);
            row.Children.Add(more);
        }
        if (member.IsManager)
        {
            var tag = Secondary("Manager");
            tag.VerticalAlignment = VerticalAlignment.Center;
            tag.Margin = new Thickness(8, 0, 8, 0);
            DockPanel.SetDock(tag, Dock.Right);
            row.Children.Add(tag);
        }
        row.Children.Add(new PersonCircle
        {
            Width = 24, Height = 24, VerticalAlignment = VerticalAlignment.Center, PersonName = member.Name,
            Picture = model.PictureOf(member.UserId),
        });
        row.Children.Add(new TextBlock
        {
            Text = member.IsMe ? $"{member.Name} (you)" : member.Name, Margin = new Thickness(10, 0, 0, 0),
            VerticalAlignment = VerticalAlignment.Center, TextTrimming = TextTrimming.CharacterEllipsis,
        });
        return row;
    }

    private static void AutomationPropertiesName(DependencyObject element, string name) =>
        System.Windows.Automation.AutomationProperties.SetName(element, name);

    private async Task GroupProblemAsync(Task<string?> change)
    {
        if (await change is { } problem)
        {
            model.Message = problem;
        }
    }

    private async void AddToGroupClicked(object sender, RoutedEventArgs e)
    {
        if (model.SelectedGroup?.Group is not { CanAdd: true } group)
        {
            return;
        }
        var candidates = model.Teammates.Where(user => !group.Members.Any(member => member.UserId == user.UserId)).ToList();
        var picked = await PickAsync($"Add to “{group.Name}”",
            $"They'll get every folder and login shared with {group.Name}.", "Add",
            candidates.Count == 0 ? $"Everyone approved is already in {group.Name}." : "No one matches",
            [.. candidates.Select(user => new PickItem(user.UserId.ToString(System.Globalization.CultureInfo.InvariantCulture),
                user.Name, "", Glyph: ""))]);
        if (picked is not null && candidates.FirstOrDefault(user => user.UserId.ToString(System.Globalization.CultureInfo.InvariantCulture) == picked) is { } person)
        {
            await GroupProblemAsync(model.AddToGroupAsync(group, person));
        }
    }

    private async void ShareGroupFolderClicked(object sender, RoutedEventArgs e)
    {
        if (model.SelectedGroup?.Group is { } group)
        {
            await ShareFolderWithAsync(ShareWith.GroupNamed(group.Name), group.Name, isGroup: true);
        }
    }

    private void GroupMoreClicked(object sender, RoutedEventArgs e)
    {
        if (model.SelectedGroup?.Group is not { } group)
        {
            return;
        }
        var menu = new ContextMenu();
        void Add(string header, string glyph, Func<Task> click)
        {
            var item = new MenuItem { Header = header, Icon = MenuIcons.Of(glyph) };
            item.Click += async (_, _) => await click();
            menu.Items.Add(item);
        }
        if (group.CanManage)
        {
            Add("Rename…", MenuIcons.Rename, () => RenameGroupAsync(group));
        }
        if (group.IsMember)
        {
            Add("Leave…", MenuIcons.Leave, () => LeaveGroupAsync(group));
        }
        if (group.CanManage)
        {
            menu.Items.Add(new Separator());
            Add("Delete group…", MenuIcons.Delete, () => DeleteGroupAsync(group));
        }
        Open(menu, GroupMoreButton, fromRight: true);
    }

    private async Task RenameGroupAsync(GroupSummary group)
    {
        var (answer, name) = await AskForTextAsync($"Rename “{group.Name}”", "", group.Name, "Name", "Rename", typed =>
            typed.Trim().Length == 0 ? "Type a name first."
            : typed.Trim() == group.Name ? "Type a new name first."
            : model.GroupExists(typed) ? "There's already a group with that name."
            : null);
        if (answer == 0)
        {
            await GroupProblemAsync(model.RenameGroupAsync(group, name));
        }
    }

    private async Task LeaveGroupAsync(GroupSummary group)
    {
        var answer = await AskAsync($"Leave “{group.Name}”?",
            "You'll lose the folders and logins shared with it, unless you have them another way.", ["Leave", "Cancel"], accent: 1);
        if (answer == 0 && group.Members.FirstOrDefault(member => member.IsMe) is { } me)
        {
            await GroupProblemAsync(model.RemoveFromGroupAsync(group, me));
        }
    }

    private async Task DeleteGroupAsync(GroupSummary group)
    {
        var answer = await AskAsync($"Delete “{group.Name}”?",
            "Everyone in it loses the folders and logins shared with it, unless they have them another way, and those "
                + "folders get new keys. The passwords they could see go on To change.", ["Delete group", "Cancel"], accent: 1);
        if (answer == 0)
        {
            await GroupProblemAsync(model.DeleteGroupAsync(group));
        }
    }

    // MARK: A new group

    private void NewGroupClicked(object sender, RoutedEventArgs e)
    {
        if (!model.IsOwner)
        {
            return;
        }
        GroupNameBox.Text = "";
        GroupPeople.Children.Clear();
        foreach (var user in model.Teammates)
        {
            GroupPeople.Children.Add(new CheckBox { Content = user.Name, Tag = user.UserId, Margin = new Thickness(0, 4, 0, 4) });
        }
        GroupPeopleTitle.Visibility = GroupPeopleCard.Visibility = Visible(GroupPeople.Children.Count > 0);
        UpdateGroupNote();
        GroupOverlay.Visibility = Visibility.Visible;
        _ = Dispatcher.BeginInvoke(DispatcherPriority.Input, () => GroupNameBox.Focus());
    }

    private void UpdateGroupNote()
    {
        var exists = model.GroupExists(GroupNameBox.Text);
        GroupNote.Text = exists
            ? "There's already a group with that name."
            : "You're in it too, as its manager. Share folders and logins with the group, and everyone in it gets them, "
                + "including people added later.";
        GroupNote.SetResourceReference(TextBlock.ForegroundProperty,
            exists ? "SystemFillColorCautionBrush" : "TextFillColorSecondaryBrush");
        GroupCreateButton.IsEnabled = GroupNameBox.Text.Trim().Length > 0 && !exists;
    }

    private void GroupNameChanged(object sender, TextChangedEventArgs e) => UpdateGroupNote();

    private async void GroupNameKeyDown(object sender, KeyEventArgs e)
    {
        if (e.Key == Key.Enter)
        {
            e.Handled = true;
            await CreateGroupAsync();
        }
    }

    private async void GroupCreateClicked(object sender, RoutedEventArgs e) => await CreateGroupAsync();

    private async Task CreateGroupAsync()
    {
        if (!GroupCreateButton.IsEnabled)
        {
            return;
        }
        long[] chosen = [.. GroupPeople.Children.OfType<CheckBox>().Where(box => box.IsChecked == true).Select(box => (long)box.Tag)];
        GroupCreateButton.IsEnabled = false;
        var problem = await model.CreateGroupAsync(GroupNameBox.Text, chosen);
        if (problem is null)
        {
            GroupOverlay.Visibility = Visibility.Collapsed;
        }
        else
        {
            GroupNote.Text = problem;
            GroupNote.SetResourceReference(TextBlock.ForegroundProperty, "SystemFillColorCriticalBrush");
            GroupCreateButton.IsEnabled = true;
        }
    }

    private void GroupCancelClicked(object sender, RoutedEventArgs e) => GroupOverlay.Visibility = Visibility.Collapsed;

    private bool GroupKeyPressed(KeyEventArgs e)
    {
        if (GroupOverlay.Visibility != Visibility.Visible)
        {
            return false;
        }
        if (e.Key == Key.Escape)
        {
            GroupOverlay.Visibility = Visibility.Collapsed;
            e.Handled = true;
        }
        return true;
    }

#if DEBUG
    /// People and Groups for `--snapshot` (with `section=People` or `section=Groups`):
    /// `person=<name>` or `group=<name>` selects one, then `invite`, `invited`, `approve`,
    /// `help`, `helpline`, `newgroup`, `personmenu` or `groupmenu`.
    internal async Task ShowDemoTeamAsync(string[] options)
    {
        string? Option(string name) =>
            options.FirstOrDefault(option => option.StartsWith(name + "=", StringComparison.Ordinal))?[(name.Length + 1)..];
        await model.ReloadPeopleAsync();
        if (Option("person") is { } name)
        {
            model.SelectedPerson = model.PeopleRows.First(row => row.Name == name);
        }
        if (Option("group") is { } groupName)
        {
            model.SelectedGroup = model.GroupRows.First(row => row.Name == groupName);
        }
        Update();
        UpdateLayout();
        var user = model.SelectedPerson?.User;
        if (options.Contains("invite"))
        {
            _ = InviteAsync();
        }
        else if (options.Contains("invited"))
        {
            if (await model.InviteAsync("Casey Ward") is { } invitation)
            {
                ShowInviteLine("Casey Ward", invitation);
            }
        }
        else if (options.Contains("approve") && user is not null)
        {
            _ = ApprovePersonAsync(user);
        }
        else if (options.Contains("help") && user is not null)
        {
            await ShowHelpAsync(user);
            helpTimer?.Stop();
        }
        else if (options.Contains("helpline") && user is not null)
        {
            await ShowHelpAsync(user);
            helpTimer?.Stop();
            HelpSignOut.IsChecked = true;
            await HelpPrimaryAsync();
            helpRequest = helpRequest is null ? null : helpRequest with { Claimed = false };
            ShowHelpState();
        }
        else if (options.Contains("newgroup"))
        {
            NewGroupClicked(this, new RoutedEventArgs());
            ((CheckBox)GroupPeople.Children[0]).IsChecked = true;
            GroupNameBox.Text = "Engineering";
        }
        else if (options.Contains("personmenu"))
        {
            PersonMoreClicked(PersonMoreButton, new RoutedEventArgs());
        }
        else if (options.Contains("groupmenu"))
        {
            GroupMoreClicked(GroupMoreButton, new RoutedEventArgs());
        }
        await Task.Delay(300);
        UpdateLayout();
    }
#endif
}

internal static class ElementResources
{
    /// Sets a property to a theme resource, as `{DynamicResource}` does in XAML.
    public static T WithResource<T>(this T element, DependencyProperty property, string key) where T : FrameworkElement
    {
        element.SetResourceReference(property, key);
        return element;
    }
}
