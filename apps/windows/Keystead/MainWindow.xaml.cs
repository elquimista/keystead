using System.ComponentModel;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Threading;
using Keystead.Core;

namespace Keystead;

public partial class MainWindow : Window
{
    private readonly AppModel model;
    private readonly KitAlerts? kitAlerts;
    /// The invite pasted on the join page, once it reads as one.
    private Invitation? invite;

    /// `live` off, for the demo, the checks and snapshots, leaves out what only a real run
    /// does: opening where the window was left, saying when a device is added with the
    /// Recovery Kit, and locking when you step away.
    internal MainWindow(AppModel model, bool live = true)
    {
        this.model = model;
        InitializeComponent();
#if DEBUG
        DebugMeasure.Mark("its markup is read");
#endif
        openUnderDrag.Tick += OpenUnderDrag;
        scrollUnderDrag.Tick += ScrollStep;
        WatchDialogs();
        DataContext = model;
        Title = AppIdentity.Name;
        StartTitleBar();
        ShowListWidths();
        UnlockedPage.SizeChanged += (_, _) => FitLists();
        KeepRunningText.Text = $"When its window closes, {AppIdentity.Name} stays by the clock, so its icon and quick "
            + "search still work. Quit it from the icon's right-click menu.";
        RecoverWords.After = RecoverButton;
        StartPasswordPieces();
        model.PropertyChanged += ModelChanged;
        model.ChangesApplied += ModelChangesApplied;
        // Only the update notice and section: "checked 5 minutes ago" changes every 30 seconds.
        model.Updates.PropertyChanged += (_, _) => Dispatcher.Invoke(ShowUpdates);
        Update();
        // Syncs when you come back to the window, if it's been a minute.
        Activated += async (_, _) => await model.SyncIfStaleAsync();
        // Checks for a newer Keystead too, if a day has passed.
        Activated += async (_, _) => await model.Updates.CheckIfDueAsync();
        SizeChanged += WindowResized;
        Closing += WindowClosing;
        // What's copied from a secret being edited goes as the login's page copies one.
        SecretBox.CopySecret = model.CopyTypedSecretAsync;
        SecretBox.KeepSecret(NotesBox);
        if (live)
        {
            // Opens where you left it.
            ReturnToWindowPlace();
            // Says when a device is added with the Recovery Kit, also while locked.
            kitAlerts = new KitAlerts(model, this);
            kitAlerts.Start();
            // Windows Hello waits for Unlock, a click or Enter, rather than asking as soon as
            // the window shows.
            // Locks when you step away: Keystead goes unused, Windows locks, the PC sleeps.
            // Once the window has its handle, which hears when the display turns off.
            SourceInitialized += (_, _) => StartAutoLock(testing: false);
        }
    }

    private AutoLock? autoLock;

    internal void StartAutoLock(bool testing)
    {
        autoLock = new AutoLock(model, testing);
        autoLock.Start(this);
        Closed += (_, _) => autoLock.Stop();
    }

    private void ModelChanged(object? sender, PropertyChangedEventArgs e)
    {
        if (model.IsBatchingChanges)
        {
            return;
        }
        if (e.PropertyName is nameof(AppModel.ItemsRevision) or nameof(AppModel.ListRows)
            or nameof(AppModel.CanGoBack) or nameof(AppModel.CanGoForward)
            or nameof(AppModel.RelatedNote) or nameof(AppModel.SelectedPlace)
            or nameof(AppModel.Warning) or nameof(AppModel.IgnoredHealthNote))
        {
            return;
        }
        InvokeUpdate();
    }

    private void ModelChangesApplied() => InvokeUpdate();

    private void InvokeUpdate()
    {
        if (Dispatcher.CheckAccess())
        {
            Update();
        }
        else
        {
            Dispatcher.Invoke(Update);
        }
    }

    /// Shows the page for the model's phase, and what it has to say.
    private void Update()
    {
        if (model.Phase != shownPhase)
        {
            NoteLeavingMark();
        }
        WelcomePage.Visibility = Shown(Phase.Welcome);
        JoinPage.Visibility = Shown(Phase.JoinTeam);
        NewServerPage.Visibility = Shown(Phase.NewServer);
        RecoverPage.Visibility = Shown(Phase.Recover);
        // The words don't stay in the boxes once you leave the page, recovered or not; they wait
        // while you choose how to unlock, and while setting up, to come back to if it stops.
        if (model.Phase is not (Phase.Recover or Phase.ChooseUnlock or Phase.Working) && !RecoverWords.IsClear)
        {
            RecoverWords.Clear();
            ShowRecoverToggle();
        }
        RecoverWithHelpPage.Visibility = Shown(Phase.RecoverWithHelp);
        AddThisPcPage.Visibility = Shown(Phase.AddThisPc);
        // One waiting page: for the owner's approval, or for the account from another device.
        var addingThisPc = model.Phase == Phase.AddingThisPc;
        WaitingPage.Visibility = Visible(addingThisPc || model.Phase == Phase.WaitingForOwner);
        WaitingPanel.Visibility = Visible(addingThisPc || !model.RecoveryNeedsFinishing);
        FinishPanel.Visibility = Visible(!addingThisPc && model.RecoveryNeedsFinishing);
        if (addingThisPc)
        {
            WaitingTitle.Text = "Type this code on your other device";
            WaitingNote.Text = "It checks that your account goes to this PC and nowhere else. Once you've typed it "
                + (model.HelloAvailable ? "there, this PC adds itself, and Windows Hello asks twice." : "there, this PC adds itself.");
            WaitingCode.Text = model.JoiningCode ?? "";
            WaitingStatus.Text = "Waiting for your other device…";
            CopyCodeButton.Visibility = Visibility.Visible;
        }
        else
        {
            WaitingTitle.Text = "Read this fingerprint to your team's owner";
            CopyCodeButton.Visibility = Visibility.Collapsed;
            if (model.Claim is { } claim)
            {
                WaitingCode.Text = claim.Fingerprint;
                WaitingNote.Text = $"In person or on a call: it proves these new keys for {claim.Name} are really yours. "
                    + "Once the owner approves them, Keystead signs in on this PC, and your old devices stop working.";
            }
            WaitingStatus.Text = model.OwnerUnreachable ? "Can't reach the server; still trying…" : "Waiting for the owner…";
        }
        FinishNote.Text = model.HelloAvailable
            ? "Finish recovering to keep them on this PC. Windows Hello asks twice: to make Keystead's key, then to use it."
            : "Finish recovering to keep them on this PC.";
        LockedPage.Visibility = Shown(Phase.Locked);
        WorkingPage.Visibility = Shown(Phase.Working);
        UnlockedPage.Visibility = Shown(Phase.Unlocked);
        ShowTitleBar();
        ShowPassword();
        var phaseChanged = model.Phase != shownPhase;
        if (phaseChanged)
        {
            var from = shownPhase;
            shownPhase = model.Phase;
            goingOn?.Invoke();
            MovePageIn(from, model.Phase);
            if (model.Phase == Phase.ChooseUnlock)
            {
                OpenUnlockChoice();
            }
            FocusFirstField();
        }
        WorkingStatus.Text = model.Status;
        // Whose account it is, from the profile, as the Mac's lock screen says.
        LockedGlyph.Visibility = Visible(model.LockedName is null);
        LockedPicture.Visibility = Visible(model.LockedName is not null);
        LockedPicture.PersonName = model.LockedName ?? "";
        LockedPicture.Picture = model.LockedPicture;
        LockedTitle.Text = model.LockedName ?? $"{AppIdentity.Name} is locked";
        LockedServer.Text = model.LockedName is null ? "" : $"{AppIdentity.Name} is locked · {model.LockedServer}";
        MessageBar.Visibility = string.IsNullOrEmpty(model.Message) ? Visibility.Collapsed : Visibility.Visible;
        MessageText.Text = model.Message ?? "";
        MessageGlyph.Text = model.MessageIsNews ? "\uE946" : "\uE7BA";
        MessageGlyph.SetResourceReference(ForegroundProperty,
            model.MessageIsNews ? "AccentTextFillColorPrimaryBrush" : "SystemFillColorCautionBrush");
        MessageBar.SetResourceReference(Border.BackgroundProperty,
            model.MessageIsNews ? "SystemFillColorAttentionBackgroundBrush" : "SystemFillColorCautionBackgroundBrush");

        // The unlocked window.
        LoginsPane.Visibility = Visible(model.ShowsLogins);
        AccountPage.Visibility = Visible(model.IsAccountPage);
        ShowDeleted();
        // One place is selected in the pane: a section, or your account at its foot.
        showingPlace = true;
        // Several folders selected together, or the one place.
        ShowListSelection(SectionList, model.IsAccountPage ? []
            : model.SeveralFolders.Count > 1
                ? [.. model.Sections.Where(entry => entry is { Kind: NavKind.Folder, IsLevel: false } && model.SeveralFolders.Contains(entry.Folder!))]
                : model.Section is { } place ? [place] : []);
        FooterList.SelectedItem = model.IsAccountPage ? AccountEntry : null;
        showingPlace = false;
        ShowPaneWidth();
        EmptyList.Visibility = Visible(model.ListIsEmpty);
        ShowEmptyList();
        EaseInDetails();
        // With the pane collapsed to icons, no scroll bar beside them; the wheel still scrolls.
        ScrollViewer.SetVerticalScrollBarVisibility(SectionList, model.NavExpanded ? ScrollBarVisibility.Auto : ScrollBarVisibility.Hidden);
        NoSelection.Visibility = Visible(model.Selected is null && (model.Rows.Count > 0 || model.HasFound) && !model.HasSeveral);
        DetailsPanel.Visibility = Visible(model.Selected is not null);
        ArchivedBar.Visibility = Visible(model.ArchivedNote.Length > 0);
        ShowHealth();
        ShowSeveral();
        ShowTeam();
        ShortcutProblemPanel.Visibility = Visible(model.ShortcutProblem is not null);
        ShowPictureChoices();
        SharingCard.Visibility = Visible(model.Sharing.Count > 0);
        AccountSubtitle.Text = model.Me is { } me
            ? (me.IsOwner ? "The team's owner · " : "") + (Uri.TryCreate(me.Server, UriKind.Absolute, out var server) ? server.Host : me.Server)
            : "";
        RecoveringBar.Visibility = Visible(model.Me?.Recovering == true);
        // The owner's own key has no one else to be kept by.
        EscrowCard.Visibility = Visible(model.Me is { IsOwner: false });
        EscrowBox.IsChecked = model.Me?.Escrow == true;
        // The owner's, on a server that knows such devices.
        SoftwareDevicesCard.Visibility = Visible(model.TakesSoftwareDevices is not null);
        SoftwareDevicesBox.IsChecked = model.TakesSoftwareDevices == true;
        ShowUpdates();
        ShowKit();
        ShowAddDevice();
        ShowEditing();
        KitNotice.Visibility = Visible(model.KitDevices.Count > 0);
        ShowKitChange();
        ShowSync();
        ShowTitleSearch();
        ShowNotice();
        MovePlaceIn(phaseChanged);
    }

    /// Sync now, in the status bar: a ring in its place while a sync runs.
    private void ShowSync()
    {
        SyncButton.Visibility = Visible(!model.IsSyncing);
        SyncRing.Visibility = Visible(model.IsSyncing);
        // When it last synced, where the status bar said it.
        SyncButton.ToolTip = "Syncs on its own every few minutes. Sync now (F5)"
            + (model.SyncStatus.Length > 0 && !model.IsSyncing ? $"\n{model.SyncStatus}" : "");
        // Lock has a row of its own only with the pane folded to icons, where it can't sit
        // beside your name.
        LockEntry.Visibility = Visible(!model.NavExpanded);
    }

    /// The page's search in the title bar, with what the page makes beside it; its hint
    /// says how many there are, as the line over the list did, or what else it finds.
    private void ShowTitleSearch()
    {
        var unlocked = model.Phase == Phase.Unlocked;
        LoginsSearchBar.Visibility = Visible(unlocked && (model.ShowsLogins || model.IsPeoplePage || model.IsGroupsPage));
        NewLoginButton.Visibility = Visible(model.ShowsLogins);
        InviteButton.Visibility = Visible(model.IsPeoplePage);
        NewGroupButton.Visibility = Visible(model.IsGroupsPage);
        DeletedSearchBar.Visibility = Visible(unlocked && model.IsDeletedPage);
        SearchHint.Text = model.SearchHint;
        var deleted = model.DeletedRows.Count;
        DeletedSearchHint.Text = model.DeletedCountText.Length == 0 ? "Search deleted logins"
            : deleted == 1 ? "Search 1 deleted login" : $"Search {deleted:N0} deleted logins";
    }

    /// The notice shown, as the model counts them.
    private int noticeShown;

    /// What was just done, floating over the window's foot while it lasts. Each rises in, so
    /// copying the same again shows that it did.
    private void ShowNotice()
    {
        var shown = model.Phase == Phase.Unlocked && model.Notice.Length > 0;
        if (shown && model.NoticeCount != noticeShown && Animates)
        {
            RiseIn(NoticeToast, 12);
        }
        noticeShown = model.NoticeCount;
        NoticeToast.Visibility = Visible(shown);
        NoticeText.Text = model.Notice;
        var (glyph, brush) = model.NoticeKind switch
        {
            NoticeKind.Refusal => ("\uE7BA", "SystemFillColorCautionBrush"),
            NoticeKind.Busy => ("\uE8C8", "TextFillColorSecondaryBrush"),
            _ => ("\uE930", "SystemFillColorSuccessBrush"),
        };
        NoticeGlyph.Text = glyph;
        NoticeGlyph.SetResourceReference(ForegroundProperty, brush);
    }

    private async void SyncNowClicked(object sender, RoutedEventArgs e)
    {
        if (!model.IsSyncing)
        {
            await model.SyncAsync();
        }
    }

    /// Changing the Recovery Kit: the bars over every page, and the account page's card.
    private void ShowKitChange()
    {
        var change = model.KitChange;
        KitChangeBar.Visibility = Visible(change is not null);
        if (change is not null)
        {
            // Started elsewhere: a caution, as whoever started it may have the kit's words.
            KitChangeBar.SetResourceReference(Border.BackgroundProperty, change.Here
                ? "SystemFillColorAttentionBackgroundBrush" : "SystemFillColorCautionBackgroundBrush");
            KitChangeGlyph.Text = change.Here ? "\uE8D7" : "\uE7BA";
            KitChangeGlyph.SetResourceReference(ForegroundProperty, change.Here
                ? "AccentTextFillColorPrimaryBrush" : "SystemFillColorCautionBrush");
            KitChangeText.Text = model.KitChangeText;
            ShowNewKitButton.Visibility = Visible(change.Here);
        }
        KitChangeEndedBar.Visibility = Visible(model.KitChangeEnded is not null);
        KitChangeEndedGlyph.SetResourceReference(ForegroundProperty, "SystemFillColorCautionBrush");
        KitChangeEndedText.Text = model.KitChangeEndedText;
        KitChangedBar.Visibility = Visible(model.KitChanged);
        KitChangedGlyph.SetResourceReference(ForegroundProperty, "SystemFillColorSuccessBrush");
        KitChangedText.Text = "Your Recovery Kit changed. The old one opens nothing now, and your other devices "
            + "were signed out: add them again from this PC.";
        OwnerChangedBar.Visibility = Visible(model.OwnerChange is not null);
        OwnerChangedGlyph.SetResourceReference(ForegroundProperty, "AccentTextFillColorPrimaryBrush");
        OwnerChangedText.Text = model.OwnerChangeText;
        RevokedInvitesBar.Visibility = Visible(model.RevokedInvites.Count > 0);
        RevokedInvitesGlyph.SetResourceReference(ForegroundProperty, "SystemFillColorCautionBrush");
        RevokedInvitesText.Text = model.RevokedInvitesText;
        // The account page: change the kit, or show the new one of the change started here.
        ChangeKitCard.Visibility = Visible(change is null or { Here: true });
        ChangeKitTitle.Text = change is { Here: true } ? "New Recovery Kit" : "Change Recovery Kit";
        ChangeKitButton.Content = change is { Here: true } ? "Show…" : "Change…";
        ChangeKitDetail.Text = change is { Here: true }
            ? "The new kit of the change you started on this PC. It takes your current kit's place once the change is done."
            : "If someone may have seen your kit, change it: you get new words, and the old ones stop working.";
    }

    private async void ChangeKitClicked(object sender, RoutedEventArgs e)
    {
        if (model.KitChange is { Here: true })
        {
            await model.ShowNewKitAsync();
            return;
        }
        await AskChangeKitAsync();
    }

    private async void KitChangeEndedChangeClicked(object sender, RoutedEventArgs e) => await AskChangeKitAsync();

    private async void KitChangeEndedDismissClicked(object sender, RoutedEventArgs e) =>
        await model.DismissKitChangeEndedAsync();

    /// In the window's own dialog, as the Mac's sheet asks: Change kit, or Cancel.
    private async Task AskChangeKitAsync()
    {
        if (await AskAsync("Change your Recovery Kit?", model.ChangeKitText, ["Change kit", "Cancel"]) == 0)
        {
            await model.StartKitChangeAsync();
        }
    }

    private async void ShowNewKitClicked(object sender, RoutedEventArgs e) => await model.ShowNewKitAsync();

    private async void CancelKitChangeClicked(object sender, RoutedEventArgs e)
    {
        var text = model.KitChange is { Here: true }
            ? "Your current kit works as before, and the new one won't."
            : "Your current kit works as before. If someone else started it, they have your kit's words: change it "
                + "yourself afterwards.";
        // As the Mac asks it: Cancel change, or Keep it, which Enter takes.
        if (await AskAsync("Cancel the change of your Recovery Kit?", text, ["Cancel change", "Keep it"], accent: 1) == 0)
        {
            await model.CancelKitChangeAsync();
        }
    }

    private void KitChangedDismissClicked(object sender, RoutedEventArgs e) => model.DismissKitChanged();

    private async void OwnerChangedDismissClicked(object sender, RoutedEventArgs e) =>
        await model.DismissOwnerChangeAsync();

    private void RevokedInvitesDismissClicked(object sender, RoutedEventArgs e) => model.DismissRevokedInvites();

    /// A newer Keystead: the notice in the navigation pane (its icon when the pane is
    /// collapsed), the account page's Updates section, and the line at the foot of the welcome
    /// and lock screens.
    private void ShowUpdates()
    {
        var updates = model.Updates;
        UpdateNotice.Visibility = Visible(updates.ShowsNotice);
        UpdateNoticeButton.Content = updates.InstallLabel;
        UpdateNoticeDismiss.Visibility = Visible(!updates.IsDownloading && !updates.IsReady);
        UpdateButton.Content = updates.IsChecking ? "Checking…"
            : updates.Available is not null ? updates.InstallLabel
            : "Check now";
        UpdateButton.IsEnabled = !updates.IsChecking;
        UpdateWhatsNew.Visibility = Visible(updates.Available is not null);
        // A check that failed says so with Windows' caution sign, as the recovery bar does.
        UpdateGlyph.Text = updates.StatusIsFailure ? "\uE7BA" : "\uE895";
        UpdateGlyph.Visibility = Visible(!updates.IsChecking && !updates.IsDownloading);
        UpdateRing.Visibility = Visible(updates.IsChecking || updates.IsDownloading);
        UpdateGlyph.SetResourceReference(TextBlock.ForegroundProperty,
            updates.StatusIsFailure ? "SystemFillColorCautionBrush" : "TextFillColorPrimaryBrush");
        UpdateLine.Visibility = Visible(model.Phase is Phase.Welcome or Phase.Locked);
        UpdateLineRing.Visibility = UpdateRing.Visibility;
        UpdateLineGlyph.Visibility = Visible(updates.StatusIsFailure);
        UpdateLineText.Text = updates.Line;
        // All of why it failed.
        UpdateLineText.ToolTip = updates.StatusIsFailure ? updates.StatusDetail : null;
        UpdateLineActionText.Text = updates.LineAction;
        UpdateLineAction.Visibility = Visible(updates.LineAction.Length > 0);
        UpdateLineWhatsNew.Visibility = Visible(updates.Available is not null && !updates.IsDownloading);
    }

    /// Install and restart, Stop or Restart now; or Check now when nothing newer is known.
    private async void UpdateButtonClicked(object sender, RoutedEventArgs e)
    {
        if (model.Updates.Available is not null)
        {
            await model.Updates.InstallAsync();
        }
        else
        {
            await model.Updates.CheckNowAsync();
        }
    }

    private void WhatsNewClicked(object sender, RoutedEventArgs e) => model.Updates.OpenPage();

    private void DismissUpdateClicked(object sender, RoutedEventArgs e) => model.Updates.Dismiss();

    private void DismissMessageClicked(object sender, RoutedEventArgs e) => model.Message = null;

    /// For snapshots: the account page scrolled to its foot, where Updates is.
    internal void ScrollAccountPageToEnd()
    {
        UpdateLayout();
        AccountPage.ScrollToEnd();
    }

    /// Scrolls the account page to its devices, and to whether the team takes some without a TPM.
    internal void ScrollAccountPageToDevices()
    {
        UpdateLayout();
        var top = DevicesHeading.TransformToAncestor(AccountPage).Transform(new Point(0, 0)).Y;
        AccountPage.ScrollToVerticalOffset(AccountPage.VerticalOffset + top - 8);
    }

    /// Shows the Add a device dialog while it's open: making the line, waiting for the new
    /// device, then the code it shows.
    private void ShowAddDevice()
    {
        var showing = AddDeviceOverlay.Visibility == Visibility.Visible;
        AddDeviceOverlay.Visibility = Visible(model.AddingDevice);
        if (!model.AddingDevice)
        {
            if (NewDeviceCode.Text.Length > 0)
            {
                NewDeviceCode.Clear();
            }
            return;
        }
        AddDeviceError.Text = model.AddDeviceError ?? "";
        AddDeviceError.Visibility = Visible(!string.IsNullOrEmpty(model.AddDeviceError));
        AddDeviceMaking.Visibility = Visible(model.AddDeviceLine is null && model.AddDeviceError is null);
        AddDeviceSteps.Visibility = Visible(model.AddDeviceLine is not null);
        AddDeviceLine.Text = model.AddDeviceLine ?? "";
        var joined = model.NewDeviceName is not null;
        CodeHeading.Text = joined ? $"2. Type the code “{model.NewDeviceName}” shows" : "2. Type the code it shows";
        NewDeviceWaiting.Visibility = Visible(!joined);
        var codeAppears = joined && NewDeviceCode.Visibility != Visibility.Visible;
        NewDeviceCode.Visibility = Visible(joined);
        SendButton.IsEnabled = joined && NewDeviceCode.Text.Trim().Length > 0 && !model.SendingAccount;
        if (!showing)
        {
            AddDeviceCancelButton.Focus();
        }
        if (codeAppears)
        {
            // Once laid out: it was collapsed until now.
            Dispatcher.BeginInvoke(() => NewDeviceCode.Focus(), System.Windows.Threading.DispatcherPriority.Input);
        }
    }

    /// Shows the Recovery Kit while the model has one, its words hidden until asked for.
    private void ShowKit()
    {
        var showing = KitOverlay.Visibility == Visibility.Visible;
        KitOverlay.Visibility = Visible(model.Kit is not null);
        if (model.Kit is not { } kit)
        {
            KitWords.ItemsSource = null;
            return;
        }
        KitTitle.Text = model.KitAfterSetup ? "Save your Recovery Kit"
            : model.KitIsNew ? "Your new Recovery Kit" : "Your Recovery Kit";
        KitLead.Text = model.KitIsNew
            ? "It takes your current kit's place once the change is done. Print it, or write the 24 words down by "
                + "hand, and keep the page somewhere safe and offline."
            : model.KitAfterSetup
            ? "Your owner account exists only on this PC. If it's lost, broken or wiped, the Recovery Kit "
                + "is the only way back: without it, nobody could invite or approve people on your server "
                + "again. Print it, or write the 24 words down by hand, and keep the page somewhere safe and offline."
            : "Print it, or write the 24 words down by hand, and keep the page somewhere safe and offline. "
                + "With it, you can bring your account back on a new PC.";
        // Hidden, each is the same row of dots, so not even word lengths show.
        KitWords.ItemsSource = kit.Words
            .Select((word, index) => new { Number = index + 1, Text = model.KitWordsShown ? word : "••••••••" })
            .ToList();
        KitWords.SetResourceReference(
            ForegroundProperty, model.KitWordsShown ? "TextFillColorPrimaryBrush" : "TextFillColorSecondaryBrush");
        var copyProblem = string.IsNullOrEmpty(model.KitCopyProblem) ? null : model.KitCopyProblem;
        KitCopied.Text = copyProblem ?? "Copied to this PC only. The clipboard clears in 30 seconds.";
        KitCopied.Visibility = Visible(model.KitCopied || copyProblem is not null);
        KitShowGlyph.Text = model.KitWordsShown ? "\uED1A" : "\uE890";
        KitShowText.Text = model.KitWordsShown ? "Hide words" : "Show words";
        KitServer.Text = kit.Server;
        KitOwner.Text = kit.OwnerIsYou ? $"{kit.OwnerFingerprint} (you)" : kit.OwnerFingerprint;
        var host = Uri.TryCreate(kit.Server, UriKind.Absolute, out var uri) ? uri.Host : kit.Server;
        KitWarning.Text = $"Anyone with these words can be you on {host}. Don't photograph them. If you copy them, "
            + "paste them only somewhere as safe as Keystead, like an encrypted vault, never into a note, chat or email.";
        if (!showing)
        {
            KitDoneButton.Focus();
        }
    }

    private static Visibility Visible(bool shown) => shown ? Visibility.Visible : Visibility.Collapsed;

    private Visibility Shown(Phase page) => model.Phase == page ? Visibility.Visible : Visibility.Collapsed;

    /// Escape, Backspace and Enter arrive as typed characters too, after their keys. A list or
    /// a drop-down, which finds a row by the letters typed, would take one as matching every
    /// name and pick its first: another login, or a shorter time to lock after.
    private void TextTyped(object sender, TextCompositionEventArgs e)
    {
        if (e.Text.Length > 0 && e.Text.All(char.IsControl)
            && e.OriginalSource is not (System.Windows.Controls.Primitives.TextBoxBase or PasswordBox))
        {
            e.Handled = true;
        }
    }

    /// The window's shortcuts. `CopyKeys` has the ones that copy, KeePass's as Ctrl+U is, which
    /// opens the website.
    private void KeyPressed(object sender, KeyEventArgs e)
    {
        var control = Keyboard.Modifiers == ModifierKeys.Control;
        if (e.Key == Key.Escape && heldField is not null)
        {
            // A custom field being dragged goes back, and that's all Escape does.
            LetGoOfField(keep: false);
            e.Handled = true;
            return;
        }
        if (model.AddingDevice)
        {
            // The Add a device dialog is in front: Escape cancels it, and nothing behind it acts.
            if (e.Key == Key.Escape)
            {
                model.CancelAddingDevice();
                e.Handled = true;
            }
            else if (control && e.Key == Key.L)
            {
                model.Lock();
                e.Handled = true;
            }
            return;
        }
        if (model.Kit is not null)
        {
            // The kit's dialog is in front: Escape closes it, and nothing behind it acts.
            if (e.Key == Key.Escape)
            {
                model.CloseKit();
                e.Handled = true;
            }
            else if (control && e.Key == Key.L)
            {
                model.Lock();
                e.Handled = true;
            }
            return;
        }
        if (control && e.Key == Key.L)
        {
            CloseDialogs();
            model.Lock();
            e.Handled = true;
            return;
        }
        // Alt+Left and Alt+Right, or a keyboard's own Back and Forward keys.
        var back = (Keyboard.Modifiers == ModifierKeys.Alt && e.SystemKey == Key.Left) || e.Key == Key.BrowserBack;
        var forward = (Keyboard.Modifiers == ModifierKeys.Alt && e.SystemKey == Key.Right) || e.Key == Key.BrowserForward;
        if (model.Phase != Phase.Unlocked)
        {
            if (back)
            {
                GoBackInSetup();
            }
            else if (forward)
            {
                GoForwardInSetup();
            }
            e.Handled = back || forward;
            return;
        }
        // A question or a list to pick from is in front: it takes the keys.
        if (DialogKeyPressed(e))
        {
            return;
        }
        // Back and forward through the logins shown, as File Explorer goes back. They wait
        // while one is edited.
        if (back)
        {
            model.GoBack();
            e.Handled = true;
            return;
        }
        if (forward)
        {
            model.GoForward();
            e.Handled = true;
            return;
        }
        // Ctrl+Shift+N, as File Explorer makes a new folder.
        if (e.Key == Key.N && Keyboard.Modifiers == (ModifierKeys.Control | ModifierKeys.Shift))
        {
            if (model.Editor is null)
            {
                _ = NewFolderAsync(parent: null);
            }
            e.Handled = true;
            return;
        }
        if (control && e.Key == Key.N)
        {
            model.NewLogin();
            e.Handled = true;
            return;
        }
        // Ctrl+1 to Ctrl+8: the pane's pages, as the Mac's ⌘1 to ⌘8. While editing too: it asks
        // first, as a click there does.
        if (PageKeys.Asked(e.Key, Keyboard.Modifiers) is { } page)
        {
            GoToPage(page);
            e.Handled = true;
            return;
        }
        if (model.Editor is not null)
        {
            // Editing: Ctrl+S saves, Escape cancels, as the editor's buttons say; the rest
            // is typing, so the login's copy shortcuts don't act.
            if (control && e.Key == Key.S)
            {
                _ = model.SaveAsync();
                e.Handled = true;
            }
            else if (e.Key == Key.Escape && TilePopup.IsOpen)
            {
                TilePopup.IsOpen = false;
                e.Handled = true;
            }
            else if (e.Key == Key.Escape && !SignInBox.IsDropDownOpen && !SignInLoginBox.IsDropDownOpen
                && !SearchBox.IsKeyboardFocused)
            {
                model.StopEditing();
                e.Handled = true;
            }
            return;
        }
        if (control && e.Key == Key.H && model.ShowsLogins)
        {
            _ = ShowHistoryAsync();
            e.Handled = true;
            return;
        }
        if (control && e.Key == Key.E && model.ShowsLogins)
        {
            _ = model.EditAsync();
            e.Handled = true;
            return;
        }
        // Once, however long it's held: the copy opens after a moment.
        if (control && e.Key == Key.D && model.ShowsLogins)
        {
            if (!e.IsRepeat)
            {
                model.Duplicate();
            }
            e.Handled = true;
            return;
        }
        if (e.Key == Key.Delete && Keyboard.Modifiers == ModifierKeys.None && !model.IsAccountPage
            && Keyboard.FocusedElement is not TextBox)
        {
            _ = model.IsDeletedPage ? AskToPurgeAsync() : AskToDeleteAsync();
            e.Handled = true;
            return;
        }
        if (control && e.Key == Key.F && model.IsDeletedPage)
        {
            // Recently deleted searches its own list, as on the Mac.
            DeletedSearchBox.Focus();
            DeletedSearchBox.SelectAll();
            e.Handled = true;
        }
        else if (control && e.Key == Key.F)
        {
            if (model.IsAccountPage)
            {
                model.Section = model.Sections.FirstOrDefault();
            }
            SearchBox.Focus();
            SearchBox.SelectAll();
            searchSelectedToTypeOver = SearchBox.SelectionLength > 0;
            e.Handled = true;
        }
        else if (e.Key == Key.F5 && Keyboard.Modifiers == ModifierKeys.None)
        {
            _ = model.SyncAsync();
            e.Handled = true;
        }
        else if (control && e.Key == Key.U && model.ShowsLogins)
        {
            model.OpenWebsite();
            e.Handled = true;
        }
        // Enter's copy from the list and the search only (`EnterCopies`): elsewhere it presses
        // the button that has the keyboard.
        else if (model.ShowsLogins && !CopyKeys.IsEnter(e) && CopyKeys.Asked(e) is { } what
            && !(CopyKeys.CopiesText(e) && !(SearchBox.IsKeyboardFocused && searchSelectedToTypeOver && model.Selected is not null)))
        {
            Copy(what, e);
        }
    }

    /// Ctrl+F selected what was searched for, to type over it: Ctrl+C copies the login found,
    /// not those letters, until you select some yourself.
    private bool searchSelectedToTypeOver;

    private void SearchSelectionChanged(object sender, RoutedEventArgs e) => searchSelectedToTypeOver = false;

    /// Copies once, however long the keys are held.
    private void Copy(QuickCopy what, KeyEventArgs e)
    {
        e.Handled = true;
        if (!e.IsRepeat)
        {
            _ = model.CopyAsync(what);
        }
    }

    /// Enter in the list or the search, with Shift, Alt or Ctrl as in quick search.
    private void EnterCopies(KeyEventArgs e)
    {
        if (CopyKeys.IsEnter(e) && CopyKeys.Asked(e) is { } what)
        {
            Copy(what, e);
        }
    }

    // MARK: Setting up

    private void JoinChoiceClicked(object sender, RoutedEventArgs e)
    {
        model.Message = null;
        model.Phase = Phase.JoinTeam;
    }

    private void NewServerChoiceClicked(object sender, RoutedEventArgs e)
    {
        model.Message = null;
        model.Phase = Phase.NewServer;
    }

    private void BackClicked(object sender, RoutedEventArgs e) => GoBackInSetup();

    private void GoBackInSetup()
    {
        ForgetChoicePasswords();
        model.GoBackInSetup();
    }

    /// To the setup page last gone back from, as it was left; to choosing how to unlock as the
    /// form's Continue does, which checks what's typed again.
    private void GoForwardInSetup()
    {
        if (model.SetupForward is not { } next)
        {
            return;
        }
        if (next != Phase.ChooseUnlock)
        {
            model.Message = null;
            model.Phase = next;
            return;
        }
        var goOn = model.Phase switch
        {
            Phase.JoinTeam => JoinButton,
            Phase.NewServer => SetUpButton,
            Phase.AddThisPc => AddThisPcButton,
            Phase.Recover => RecoverButton,
            Phase.RecoverWithHelp => RecoverWithHelpButton,
            _ => null,
        };
        if (goOn is { IsEnabled: true })
        {
            goOn.RaiseEvent(new RoutedEventArgs(System.Windows.Controls.Primitives.ButtonBase.ClickEvent));
        }
    }

    /// A mouse's back and forward buttons while setting up; the unlocked page has its own.
    private void WindowMouseUp(object sender, MouseButtonEventArgs e)
    {
        if (e.ChangedButton == MouseButton.XButton1)
        {
            GoBackInSetup();
        }
        else if (e.ChangedButton == MouseButton.XButton2)
        {
            GoForwardInSetup();
        }
    }

    // MARK: Adding this PC, or another device

    private void AddThisPcChoiceClicked(object sender, RoutedEventArgs e)
    {
        model.Message = null;
        model.Phase = Phase.AddThisPc;
    }

    private void SetupLineChanged(object sender, TextChangedEventArgs? e) =>
        AddThisPcButton.IsEnabled = SetupLine.Text.Trim().Length > 0;

    private async void AddThisPcClicked(object sender, RoutedEventArgs e)
    {
        var line = SetupLine.Text;
        await GoOnAsync(AddThisPcButton, AddThisPcRing, () => SetupLineChanged(this, null), () => model.ChooseUnlockAsync(
            "Continue", () => model.AddThisPcAsync(line), KeysteadFfiMethods.ServerInLine(line)));
    }

    /// Ends what `GoOnAsync` shows, if a setup form is going on now.
    private Action? goingOn;

    /// Goes on from a setup form: Continue is greyed until the next page shows, or this one
    /// says why not, and a ring turns if that takes a moment. `changed` puts Continue back as
    /// what's typed has it. Going back meanwhile ends it too.
    private async Task GoOnAsync(Button button, ProgressRing ring, Action changed, Func<Task> next)
    {
        goingOn?.Invoke();
        Action done = () => { };
        done = () =>
        {
            goingOn = null;
            ring.Visibility = Visibility.Collapsed;
            changed();
        };
        goingOn = done;
        button.IsEnabled = false;
        var going = next();
        await Task.WhenAny(going, Task.Delay(TimeSpan.FromMilliseconds(150)));
        if (goingOn == done && !going.IsCompleted)
        {
            ring.Visibility = Visibility.Visible;
        }
        await going;
        if (goingOn == done)
        {
            done();
        }
    }

    private async void AddDeviceClicked(object sender, RoutedEventArgs e) => await model.StartAddingDeviceAsync();

    private void AddDeviceCancelClicked(object sender, RoutedEventArgs e) => model.CancelAddingDevice();

    private async void CopyLineClicked(object sender, RoutedEventArgs e) => await model.CopyAddDeviceLineAsync();

    private int codeCopies;

    /// Copies the code this PC shows, and says so on the button for two seconds, as the
    /// Mac's does.
    private async void CopyJoiningCodeClicked(object sender, RoutedEventArgs e)
    {
        if (!await model.CopyJoiningCodeAsync())
        {
            return;
        }
        var copy = ++codeCopies;
        CopyCodeGlyph.Text = "\uE73E";
        CopyCodeText.Text = "Copied";
        await Task.Delay(TimeSpan.FromSeconds(2));
        if (copy == codeCopies)
        {
            CopyCodeGlyph.Text = "\uE8C8";
            CopyCodeText.Text = "Copy";
        }
    }

    private void NewDeviceCodeChanged(object sender, TextChangedEventArgs e) =>
        SendButton.IsEnabled = model.NewDeviceName is not null && NewDeviceCode.Text.Trim().Length > 0
            && !model.SendingAccount;

    private async void NewDeviceCodeKeyDown(object sender, KeyEventArgs e)
    {
        if (e.Key == Key.Enter && SendButton.IsEnabled)
        {
            e.Handled = true;
            await SendAsync();
        }
    }

    private async void SendClicked(object sender, RoutedEventArgs e) => await SendAsync();

    /// Sends the account; a wrong code stays in its box, selected, to type again.
    private async Task SendAsync()
    {
        await model.SendAccountAsync(NewDeviceCode.Text);
        if (model.AddingDevice && model.AddDeviceError is not null)
        {
            NewDeviceCode.Focus();
            NewDeviceCode.SelectAll();
        }
    }

    /// Reads the invite as it's pasted, showing whom it's from before joining.
    private void InviteChanged(object sender, System.Windows.Controls.TextChangedEventArgs e)
    {
        var text = InviteText.Text.Trim();
        invite = null;
        if (text.Length == 0)
        {
            InviteDetails.Text = "";
        }
        else
        {
            try
            {
                invite = KeysteadFfiMethods.ParseInvite(text);
                InviteDetails.Text = $"Server: {invite.Server}\nOwner's fingerprint: {invite.OwnerFingerprint}";
            }
            catch (Exception error)
            {
                // The core's words start in lower case, for joining onto others.
                var problem = AppModel.Describe(error);
                InviteDetails.Text = problem.Length > 0 ? char.ToUpper(problem[0], System.Globalization.CultureInfo.CurrentCulture) + problem[1..] : problem;
            }
        }
        JoinButton.IsEnabled = invite is not null;
        InviteDetails.Visibility = Visible(InviteDetails.Text.Length > 0);
    }

    private async void JoinClicked(object sender, RoutedEventArgs e)
    {
        if (invite is not { } chosen)
        {
            return;
        }
        await GoOnAsync(JoinButton, JoinRing, () => JoinButton.IsEnabled = invite is not null, () => model.ChooseUnlockAsync("Join", async () =>
        {
            await model.JoinAsync(chosen);
            if (model.Phase == Phase.Unlocked && model.Me is { } me)
            {
                model.Tell(chosen.Key is null
                    ? $"Joined. Read your fingerprint to the team's owner, who approves you: {me.Fingerprint}"
                    : "Joined. Your team owner's Keystead approves you on its own.");
            }
        }, chosen.Server));
    }

    /// Set up needs the server, its setup code and your name, as the Mac's does.
    private void NewServerChanged(object sender, TextChangedEventArgs? e) =>
        SetUpButton.IsEnabled = ServerAddress.Text.Trim().Length > 0 && SetupCode.Text.Trim().Length > 0
            && OwnerName.Text.Trim().Length > 0;

    private async void SetUpClicked(object sender, RoutedEventArgs e)
    {
        var (server, code, name) = (ServerAddress.Text.Trim(), SetupCode.Text.Trim(), OwnerName.Text.Trim());
        await GoOnAsync(SetUpButton, SetUpRing, () => NewServerChanged(this, null), () => model.ChooseUnlockAsync(
            "Set up", () => model.SetUpAsync(server, code, name), server, newTeam: true));
    }

    // MARK: Locked and unlocked

    private void LockClicked(object sender, RoutedEventArgs e) => model.Lock();

    private async void SyncClicked(object sender, RoutedEventArgs e) => await model.SyncAsync();

    // MARK: Recovering

    private void RecoverChoiceClicked(object sender, RoutedEventArgs e)
    {
        model.Message = null;
        model.Phase = Phase.Recover;
    }

    private void RecoverWithHelpChoiceClicked(object sender, RoutedEventArgs e)
    {
        model.Message = null;
        model.Phase = Phase.RecoverWithHelp;
    }

    /// The longest page: its mark gives way when the window is too short for the page with
    /// it, so Continue shows without scrolling, and comes back once there's room.
    private void RecoverPageScrolled(object sender, ScrollChangedEventArgs e)
    {
        if (e.ExtentHeightChange == 0 && e.ViewportHeightChange == 0)
        {
            return;
        }
        var markHeight = RecoverMark.Height + RecoverMark.Margin.Bottom;
        if (RecoverMark.Visibility == Visibility.Visible && e.ExtentHeight > e.ViewportHeight + 0.5)
        {
            RecoverMark.Visibility = Visibility.Collapsed;
        }
        else if (RecoverMark.Visibility != Visibility.Visible && e.ExtentHeight + markHeight <= e.ViewportHeight)
        {
            RecoverMark.Visibility = Visibility.Visible;
        }
    }

    /// Recover needs the server and all 24 words.
    private void RecoverFormChanged(object? sender, EventArgs e) =>
        RecoverButton.IsEnabled = RecoverServer.Text.Trim().Length > 0 && RecoverWords.Filled;

    private void RecoverShowWordsClicked(object sender, RoutedEventArgs e)
    {
        RecoverWords.Shown = !RecoverWords.Shown;
        ShowRecoverToggle();
    }

    private void ShowRecoverToggle()
    {
        RecoverShowGlyph.Text = RecoverWords.Shown ? "\uED1A" : "\uE890";
        RecoverShowText.Text = RecoverWords.Shown ? "Hide" : "Show";
    }

    private async void RecoverClicked(object sender, RoutedEventArgs e) =>
        await GoOnAsync(RecoverButton, RecoverRing, () => RecoverFormChanged(null, EventArgs.Empty), RecoverAsync);

    private async Task RecoverAsync()
    {
        var page = model.SetupPage;
        // What the next page needs to know is looked up meanwhile, not after.
        var looking = model.LookUpUnlockAsync(RecoverServer.Text.Trim());
        // A kit that brings nothing back says so here, before choosing how to unlock.
        var kit = await model.CheckRecoveryKitAsync(RecoverServer.Text, RecoverOwner.Text, RecoverWords.Words);
        // Unless they went back meanwhile, even if they've come to the page again.
        if (kit is null || model.SetupPage != page)
        {
            return;
        }
        // The words stay in their boxes until it's done (`Update`), read only then.
        await model.ChooseUnlockAsync("Recover",
            () => model.RecoverAsync(RecoverServer.Text, RecoverOwner.Text, RecoverWords.Words), RecoverServer.Text.Trim(),
            ownerRecovering: kit.Owner, looking: looking);
    }

    private void RecoveryLineChanged(object sender, TextChangedEventArgs? e) =>
        RecoverWithHelpButton.IsEnabled = RecoveryLine.Text.Trim().Length > 0;

    private async void RecoverWithHelpClicked(object sender, RoutedEventArgs e)
    {
        var line = RecoveryLine.Text;
        await GoOnAsync(RecoverWithHelpButton, RecoverWithHelpRing, () => RecoveryLineChanged(this, null), () => model.ChooseUnlockAsync(
            "Continue", () => model.RecoverWithHelpAsync(line), KeysteadFfiMethods.ServerInLine(line)));
    }

    private void CancelWaitingClicked(object sender, RoutedEventArgs e)
    {
        if (model.Phase == Phase.AddingThisPc)
        {
            model.CancelAddingThisPc();
        }
        else
        {
            model.CancelRecoveringWithHelp();
        }
    }

    private async void FinishRecoveringClicked(object sender, RoutedEventArgs e) =>
        await model.FinishRecoveringWithHelpAsync();

#if DEBUG
    /// Pastes a made-up kit's words into the recover page, for snapshots.
    internal void TypeDemoWords(bool shown)
    {
        RecoverServer.Text = "https://keys.example.com";
        RecoverWords.Enter(string.Join(' ', Enumerable.Repeat("abandon", 23).Append("art")));
        RecoverWords.Shown = shown;
        ShowRecoverToggle();
    }
#endif

    // MARK: The account page

    private async void ShowKitClicked(object sender, RoutedEventArgs e) => await model.ShowRecoveryKitAsync();

    private void KitShowWordsClicked(object sender, RoutedEventArgs e) => model.KitWordsShown = !model.KitWordsShown;

    private async void KitCopyClicked(object sender, RoutedEventArgs e) => await model.CopyKitWordsAsync();

    private void KitPrintClicked(object sender, RoutedEventArgs e)
    {
        if (model.Kit is { } kit)
        {
            RecoveryKitPrinter.Print(kit, this);
        }
    }

    private void KitDoneClicked(object sender, RoutedEventArgs e) => model.CloseKit();

    private async void EscrowClicked(object sender, RoutedEventArgs e) =>
        await model.SetEscrowAsync(EscrowBox.IsChecked == true);

    private async void SoftwareDevicesClicked(object sender, RoutedEventArgs e) =>
        await model.TakeSoftwareDevicesAsync(SoftwareDevicesBox.IsChecked == true);

    private async void CancelOwnRecoveryClicked(object sender, RoutedEventArgs e) =>
        await model.CancelOwnRecoveryAsync();

    private async void RemoveDeviceClicked(object sender, RoutedEventArgs e)
    {
        if ((sender as FrameworkElement)?.DataContext is not DeviceRow device)
        {
            return;
        }
        var ends = model.RemovingEndsKitChange(device.Id);
        if (await AskAsync($"Remove {device.Name}?",
            $"“{device.Name}” is signed out for good: it can't sign in or sync any more. To use it again, "
                + "add it to your account again." + (ends is null ? "" : $"\n\n{ends}"),
            ["Remove", "Cancel"], accent: 1) == 0)
        {
            await model.RemoveDeviceAsync(device);
        }
    }

    private async void RenameDeviceClicked(object sender, RoutedEventArgs e)
    {
        if ((sender as FrameworkElement)?.DataContext is DeviceRow device)
        {
            await RenameDeviceAsync(device);
        }
    }

#if DEBUG
    /// Asks for another device's new name, for `--snapshot` with `renamedevice`.
    internal void ShowDemoRenameDevice()
    {
        if (model.Devices.FirstOrDefault(device => !device.Current) is { } device)
        {
            _ = RenameDeviceAsync(device);
        }
    }
#endif

    /// A new name for one of the account's devices, this PC or another.
    private async Task RenameDeviceAsync(DeviceRow device)
    {
        if (asking is not null)
        {
            return;
        }
        var text = device.Current
            ? "This is how this PC shows in Keystead, on all your devices. Its name in Windows stays as it is."
            : "This is how it shows in Keystead, on all your devices. The computer's own name stays as it is.";
        var (answer, name) = await AskForTextAsync(
            device.Given.Length > 0 ? $"Rename “{device.Given}”" : "Rename device", text, device.Given, "Name", "Rename",
            typed =>
            {
                // As the server will keep it, counted as it counts.
                var cleaned = KeysteadFfiMethods.CleanDeviceName(typed);
                return cleaned.Length == 0 ? "Type a name first."
                    : cleaned == device.Given ? "Type a new name first."
                    : cleaned.EnumerateRunes().Count() > 100 ? "A name can be up to 100 characters."
                    : null;
            });
        if (answer == 0 && await model.RenameDeviceAsync(device, name) is { } problem)
        {
            model.Message = problem;
        }
    }

    // MARK: The navigation pane

    private void NavToggleClicked(object sender, RoutedEventArgs e) => model.NavExpanded = !model.NavExpanded;

    // MARK: The panes' widths

    private bool? shownNavExpanded;

    /// The navigation pane as wide as its edge was last dragged, or folded to its icons, when
    /// that changes; left alone otherwise, so a drag isn't undone as the window updates.
    private void ShowPaneWidth()
    {
        if (shownNavExpanded == model.NavExpanded)
        {
            return;
        }
        shownNavExpanded = model.NavExpanded;
        var open = model.NavExpanded;
        NavColumn.MinWidth = open ? Settings.MinPaneWidth : 48;
        NavColumn.MaxWidth = open ? Settings.MaxPaneWidth : 48;
        NavColumn.Width = new GridLength(open ? model.Settings.PaneWidth : 48);
        PaneEdge.Visibility = Visible(open);
        Dispatcher.BeginInvoke(DispatcherPriority.Loaded, FitLists);
    }

    /// The lists beside the selected login, People and a group: as wide as the last one's
    /// edge was dragged, the same in each.
    private void ShowListWidths()
    {
        foreach (var pane in ListPanes)
        {
            pane.ColumnDefinitions[0].MinWidth = Settings.MinListWidth;
            pane.ColumnDefinitions[0].Width = new GridLength(model.Settings.ListWidth);
        }
        FitLists();
    }

    private Grid[] ListPanes => [LoginsPane, DeletedPane, PeoplePane, GroupsPane];

    /// A list stops short of crowding what's beside it under its least width, in a narrower
    /// window or beside a wider pane; with room again, it's as wide as it was dragged. The
    /// room is the window's column beside the pane, less the layer's edge: the panes inside
    /// it are laid out as wide as they ask, clipped, so their own width can't say.
    private void FitLists()
    {
        var room = UnlockedPage.ColumnDefinitions[1].ActualWidth - 1;
        if (room <= 0)
        {
            return;
        }
        foreach (var pane in ListPanes)
        {
            var widest = Math.Clamp(room - pane.ColumnDefinitions[2].MinWidth - 1, Settings.MinListWidth, Settings.MaxListWidth);
            if (pane.ColumnDefinitions[0].MaxWidth != widest)
            {
                pane.ColumnDefinitions[0].MaxWidth = widest;
            }
        }
    }

    private void PaneEdgeDragging(object sender, System.Windows.Controls.Primitives.DragDeltaEventArgs e) => FitLists();

    private void PaneEdgeMoved(object sender, System.Windows.Controls.Primitives.DragCompletedEventArgs e)
    {
        model.Settings.PaneWidth = NavColumn.ActualWidth;
        NavColumn.Width = new GridLength(model.Settings.PaneWidth);
        FitLists();
    }

    private void ListEdgeMoved(object sender, System.Windows.Controls.Primitives.DragCompletedEventArgs e)
    {
        if ((sender as FrameworkElement)?.Parent is Grid { ColumnDefinitions.Count: > 0 } pane)
        {
            model.Settings.ListWidth = pane.ColumnDefinitions[0].ActualWidth;
            ShowListWidths();
        }
    }

    private void LoginBackClicked(object sender, RoutedEventArgs e) => model.GoBack();

    private void LoginForwardClicked(object sender, RoutedEventArgs e) => model.GoForward();

    /// A mouse's back and forward buttons, as in File Explorer. Only on the page itself: a
    /// question or list in front of it takes the click.
    private void UnlockedPageMouseUp(object sender, MouseButtonEventArgs e)
    {
        if (e.ChangedButton is (MouseButton.XButton1 or MouseButton.XButton2) && model.Kit is null && !model.AddingDevice)
        {
            if (e.ChangedButton == MouseButton.XButton1)
            {
                model.GoBack();
            }
            else
            {
                model.GoForward();
            }
            e.Handled = true;
        }
    }

#if DEBUG
    /// A mouse's side button let go over the list, for `--snapshot` (`mouseback`,
    /// `mouseforward`): XButton1 its back button, XButton2 its forward one.
    internal void ReleaseSideButton(MouseButton button) =>
        LoginList.RaiseEvent(new MouseButtonEventArgs(Mouse.PrimaryDevice, Environment.TickCount, button)
        {
            RoutedEvent = Mouse.MouseUpEvent,
        });
#endif

    /// Collapses the navigation pane to its icons when the window gets narrower than
    /// Windows' own apps keep it open at, and opens it again when it gets wider.
    private void WindowResized(object sender, SizeChangedEventArgs e)
    {
        const double wide = 1008;
        if ((e.PreviousSize.Width >= wide) != (e.NewSize.Width >= wide) || e.PreviousSize.Width == 0)
        {
            model.NavExpanded = e.NewSize.Width >= wide;
        }
    }

    /// Set while the window shows the model's place, so that isn't taken as a choice.
    private bool showingPlace;

    private Phase? shownPhase;

    /// Each page starts with the keyboard where you'd type or press first: the first field, the
    /// first choice, Unlock, or the search box once unlocked, ready to type a name. Done once the
    /// page has laid out: a page just shown can't take the keyboard before then.
    private void FocusFirstField()
    {
        IInputElement? first = model.Phase switch
        {
            Phase.Welcome => WelcomeJoinButton,
            Phase.JoinTeam => InviteText,
            Phase.NewServer => ServerAddress,
            Phase.AddThisPc => SetupLine,
            Phase.Recover => RecoverServer,
            Phase.RecoverWithHelp => RecoveryLine,
            Phase.Locked => LockUnlock.AsksPassword ? null : LockUnlock.Button,
            Phase.ChooseUnlock when model.Tpm != TpmState.Ready => model.CanGoWithoutTpm ? AlonePassword.Box : CheckTpmButton,
            Phase.ChooseUnlock => model.HelloAvailable ? ChooseHello : ChoicePassword.Box,
            Phase.Unlocked => SearchBox,
            _ => null,
        };
        if (model.Phase == Phase.Locked && LockUnlock.AsksPassword)
        {
            Dispatcher.BeginInvoke(DispatcherPriority.Input, LockUnlock.FocusField);
        }
        if (first is not null)
        {
            Dispatcher.BeginInvoke(DispatcherPriority.Input, () =>
            {
                if (first is UIElement { IsVisible: true })
                {
                    Keyboard.Focus(first);
                }
            });
        }
    }

    /// The line over Lock shows while the pane's entries don't all fit.
    private void SectionListScrolled(object sender, ScrollChangedEventArgs e)
    {
        NavFooterLine.Visibility = Visible(e.ExtentHeight > e.ViewportHeight + 0.5);
        KeepLightOnRow();
    }

    private void SectionChanged(object sender, SelectionChangedEventArgs e)
    {
        if (showingPlace || model.ChangingSections)
        {
            return;
        }
        if (SectionList.SelectedItem is not NavEntry first)
        {
            // Nothing left selected, as after a Ctrl+click on the only one: the place stays.
            Update();
            return;
        }
        var clicked = e.AddedItems.OfType<NavEntry>().LastOrDefault() ?? first;
        if (clicked.Kind == NavKind.NewFolder)
        {
            // Makes a folder rather than going anywhere: the place shown stays selected.
            Update();
            _ = NewFolderAsync(parent: null);
            return;
        }
        // Ctrl- and Shift-clicked folders go together; any other row goes alone.
        model.ShowPlaces([.. SectionList.SelectedItems.OfType<NavEntry>()], clicked);
        Update();
    }

    /// Goes to a page as a click on its row does: the keyboard goes there too, unless a login
    /// being edited has changes to ask about first.
    private void GoToPage(NavKind page)
    {
        if (model.Sections.FirstOrDefault(entry => entry.Kind == page) is not { } place)
        {
            return;
        }
        model.ShowPlaces([place], place);
        if (Equals(model.Section, place) && model.LeavingAsked is null)
        {
            SectionList.ScrollIntoView(place);
            SectionList.UpdateLayout();
            (SectionList.ItemContainerGenerator.ContainerFromItem(place) as ListViewItem)?.Focus();
        }
    }

    /// A heading isn't a place: pressing it goes nowhere, but the Folders heading's + works.
    private void NavItemPressed(object sender, MouseButtonEventArgs e)
    {
        if (sender is ListViewItem { DataContext: NavEntry { IsHeader: true } }
            && !(e.OriginalSource is DependencyObject pressed && FindParent<Button>(pressed) is not null))
        {
            e.Handled = true;
        }
    }

    private static T? FindParent<T>(DependencyObject child) where T : DependencyObject
    {
        for (var at = child; at is not null; at = at is System.Windows.Media.Visual or System.Windows.Media.Media3D.Visual3D
            ? System.Windows.Media.VisualTreeHelper.GetParent(at) : LogicalTreeHelper.GetParent(at))
        {
            if (at is T found)
            {
                return found;
            }
        }
        return null;
    }

    private async void NewFolderHeaderClicked(object sender, RoutedEventArgs e) => await NewFolderAsync(parent: null);

    private void FooterChanged(object sender, SelectionChangedEventArgs e)
    {
        if (showingPlace)
        {
            return;
        }
        if (FooterList.SelectedItem == LockEntry)
        {
            FooterList.SelectedItem = null;
            model.Lock();
        }
        else if (FooterList.SelectedItem == AccountEntry)
        {
            model.ShowAccount();
        }
    }

    // MARK: The list

    private void SearchChanged(object sender, TextChangedEventArgs e) =>
        SearchHint.Visibility = Visible(SearchBox.Text.Length == 0);

    /// Escape clears the search, which goes back where it started, then goes to the list; the
    /// down arrow goes to the list; Enter copies the selected login's password, so Ctrl+F, a few
    /// letters and Enter copy one, or opens the first person or group found with no login.
    private void SearchKeyDown(object sender, KeyEventArgs e)
    {
        switch (CopyKeys.IsEnter(e) ? Key.Enter : e.Key)
        {
            case Key.A when Keyboard.Modifiers == ModifierKeys.Control:
                // Selected by you, even if it was already.
                searchSelectedToTypeOver = false;
                break;
            case Key.Escape when SearchBox.Text.Length > 0:
                model.Search = "";
                if (model.IsDeletedPage)
                {
                    // Back to its own box.
                    DeletedSearchBox.Focus();
                }
                e.Handled = true;
                break;
            case Key.Escape:
            case Key.Down:
                FocusShownList();
                e.Handled = true;
                break;
            case Key.Enter when model.ShowsLogins:
                if (model.OpenFirstFound())
                {
                    ShowTeamSelection();
                    e.Handled = true;
                }
                else
                {
                    EnterCopies(e);
                }
                break;
        }
    }

    /// The keyboard to the list the page shows, on what's selected there.
    private void FocusShownList()
    {
        if (model.IsPeoplePage || model.IsGroupsPage)
        {
            ShowTeamSelection();
            return;
        }
        FocusSelectedLogin();
    }

    private void FocusSelectedLogin()
    {
        // With no login found, the first person or group.
        if (model.Selected is null && model.Rows.Count == 0 && model.ListRows.OfType<FoundRow>().FirstOrDefault() is { } first)
        {
            LoginList.UpdateLayout();
            (LoginList.ItemContainerGenerator.ContainerFromItem(first) as ListBoxItem)?.Focus();
            model.PickFound(first);
            return;
        }
        if (model.Selected is not { } row)
        {
            LoginList.Focus();
            return;
        }
        LoginList.ScrollIntoView(row);
        LoginList.UpdateLayout();
        (LoginList.ItemContainerGenerator.ContainerFromItem(row) as ListBoxItem)?.Focus();
    }

    private void LoginListKeyDown(object sender, KeyEventArgs e)
    {
        if (CopyKeys.IsEnter(e) && model.PickedFound is { } found)
        {
            model.OpenFound(found);
            ShowTeamSelection();
            e.Handled = true;
        }
        else
        {
            EnterCopies(e);
        }
    }

    private void LoginDoubleClicked(object sender, MouseButtonEventArgs e) => _ = model.CopyPasswordAsync();

    // MARK: The login

    private async void CopyPasswordClicked(object sender, RoutedEventArgs e)
    {
        if (await model.CopyPasswordAsync() is null)
        {
            ShowCopied(sender);
        }
    }

    private async void CopyUsernameClicked(object sender, RoutedEventArgs e)
    {
        if (await model.CopyAsync(DetailKind.Username) is null)
        {
            ShowCopied(sender);
        }
    }

    private void CopyCodeClicked(object sender, RoutedEventArgs e) => _ = model.CopyAsync(DetailKind.OneTimeCode);

    private void CopyWebsiteClicked(object sender, RoutedEventArgs e) => _ = model.CopyAsync(DetailKind.Website);

    private void OpenWebsiteClicked(object sender, RoutedEventArgs e) => model.OpenWebsite();

    private void RevealClicked(object sender, RoutedEventArgs e)
    {
        if ((sender as FrameworkElement)?.DataContext is DetailRow row)
        {
            _ = model.RevealAsync(row);
        }
    }

    private async void CopyRowClicked(object sender, RoutedEventArgs e)
    {
        if ((sender as FrameworkElement)?.DataContext is DetailRow row && await model.CopyAsync(row) is null)
        {
            ShowCopied(sender);
        }
    }

    private async void RemoveKitDeviceClicked(object sender, RoutedEventArgs e)
    {
        if (model.KitDevices.FirstOrDefault() is not { } device)
        {
            return;
        }
        var name = device.Name.Length > 0 ? device.Name : "this device";
        if (await AskAsync($"Remove {name}?", model.RemoveKitDeviceText, ["Remove", "Cancel"], accent: 1) == 0)
        {
            await model.RemoveKitDeviceAsync();
        }
    }

    private async void KitDeviceWasMeClicked(object sender, RoutedEventArgs e) => await model.KitDeviceWasMeAsync();

    /// Signing out, as the Mac's Sign Out sheet asks it: what this PC forgets, the Recovery
    /// Kit to show first, and a warning for an owner on their only device. Enter cancels;
    /// signing out takes a deliberate click.
    private async void SignOutClicked(object sender, RoutedEventArgs e)
    {
        var text = "This PC forgets your account: your logins and the keys that open them. Your team and the "
            + "server keep everything else, and the server forgets this PC.\n\nTo use your account on this PC "
            + "again, add it from another device, or use your Recovery Kit.";
        if (model.SignOutEndsKitChange is { } ends)
        {
            text += $"\n\n{ends}";
        }
        if (model.Me is { IsOwner: true } me && !model.Devices.Any(device => !device.Current))
        {
            var host = Uri.TryCreate(me.Server, UriKind.Absolute, out var server) ? server.Host : me.Server;
            text += $"\n\nYou're the owner, and this is your only device. Without your Recovery Kit, nobody could "
                + $"invite or approve people on {host} again.";
        }
        switch (await AskAsync($"Sign out of {AppIdentity.Name}?", text, ["Sign out", "Show Recovery Kit…", "Cancel"], accent: 2))
        {
            case 0:
                await model.SignOutAsync();
                break;
            case 1:
                await model.ShowRecoveryKitAsync();
                break;
        }
    }

#if DEBUG
    /// `--snapshot … signout`: Sign out's dialog.
    internal void AskSignOutForSnapshot() => SignOutClicked(this, new RoutedEventArgs());

    /// `--kitalerttest`: a made-up notification, as one about a device added with the kit.
    internal void ShowKitAlertTest() => new KitAlerts(model, this).ShowTest();
#endif
}
