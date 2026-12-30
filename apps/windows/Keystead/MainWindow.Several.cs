using System.Windows;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;
using System.Windows.Input;
using System.Windows.Threading;

namespace Keystead;

/// Several logins selected at once, as on the Mac: the list keeps the model's selection, the
/// pane beside it shows what can be done to them all, and the right-click menu acts on them
/// all. Recently deleted selects several too, to recover or delete them for good.
public partial class MainWindow
{
    /// The list's selection is being put in step with the model: not a click.
    private bool syncingSelection;

    private void LoginListSelectionChanged(object sender, SelectionChangedEventArgs e)
    {
        if (syncingSelection || !Clicked(LoginList, e))
        {
            return;
        }
        var picked = LoginList.SelectedItems.OfType<LoginRow>().ToHashSet();
        if (picked.Count == 0 && LoginList.SelectedItems.OfType<FoundRow>().FirstOrDefault() is { } found)
        {
            // Someone or a group a search found; a click then opens it.
            model.PickFound(found);
            return;
        }
        if (picked.Count == 0)
        {
            // A Ctrl-click on the only one selected: once the list is done with it.
            Dispatcher.BeginInvoke(model.Deselect);
            return;
        }
        model.SelectRows([.. model.Rows.Where(picked.Contains)]);
    }

    private void DeletedListSelectionChanged(object sender, SelectionChangedEventArgs e)
    {
        if (syncingSelection || !Clicked(DeletedList, e))
        {
            return;
        }
        var picked = DeletedList.SelectedItems.Cast<DeletedRow>().ToHashSet();
        if (picked.Count == 0)
        {
            Dispatcher.BeginInvoke(model.Deselect);
            return;
        }
        model.SelectDeletedRows([.. model.DeletedRows.Where(picked.Contains)]);
    }

    /// People and Groups, whose selection is bound to the model's: only a Ctrl-click on the one
    /// selected is seen to here, as in the lists of logins, not the model clearing it, as
    /// locking does.
    private void TeamListSelectionChanged(object sender, SelectionChangedEventArgs e)
    {
        if (Keyboard.Modifiers == ModifierKeys.Control && sender is ListView { SelectedItems.Count: 0 } list && Clicked(list, e))
        {
            Dispatcher.BeginInvoke(model.Deselect);
        }
    }

    /// A click on a person or group a search found opens it on its own page.
    private void FoundClicked(object sender, MouseButtonEventArgs e)
    {
        if (sender is ListViewItem { DataContext: FoundRow found } && Keyboard.Modifiers == ModifierKeys.None)
        {
            // Once the list is done with the click.
            Dispatcher.BeginInvoke(() =>
            {
                model.OpenFound(found);
                ShowTeamSelection();
            });
        }
    }

    /// People and Groups get new rows whenever the team's fetched, on going there and after each
    /// sync, which drops the row the keyboard was on and leaves it on the list, whose arrow keys
    /// would start again from the top: back to the one selected.
    private void TeamListFocused(object sender, KeyboardFocusChangedEventArgs e)
    {
        if (sender is ListView list && e.OriginalSource == list)
        {
            Dispatcher.BeginInvoke(DispatcherPriority.Loaded, () =>
            {
                if (list.IsKeyboardFocused)
                {
                    ShowTeamSelection();
                }
            });
        }
    }

    /// Shows the person or group selected, however far down their list, with the keyboard on it.
    private void ShowTeamSelection()
    {
        if (!model.IsPeoplePage && !model.IsGroupsPage)
        {
            return;
        }
        var list = model.IsPeoplePage ? PeopleList : GroupList;
        object? row = model.IsPeoplePage ? model.SelectedPerson : model.SelectedGroup;
        if (row is null)
        {
            list.Focus();
            return;
        }
        list.ScrollIntoView(row);
        list.UpdateLayout();
        (list.ItemContainerGenerator.ContainerFromItem(row) as ListViewItem)?.Focus();
    }

    /// A press below the last row of Recently deleted, People or Groups, as in the logins' list.
    private void ListMouseDown(object sender, MouseButtonEventArgs e)
    {
        if (Keyboard.Modifiers == ModifierKeys.None && IsBelowRows((ListView)sender, e))
        {
            model.Deselect();
        }
    }

    /// Whether a press is on the empty space below a list's last row, which selects none, as in
    /// File Explorer; not in the thin gaps between rows, nor on the scroll bar.
    private static bool IsBelowRows(ListView list, MouseButtonEventArgs e) =>
        list.ItemContainerGenerator.ContainerFromIndex(list.Items.Count - 1) is ListViewItem last
            && e.GetPosition(last).Y > last.ActualHeight
            && Ancestor<ScrollBar>(e.OriginalSource as DependencyObject) is null;

    /// Whether a change of selection came from a click or a key, rather than the list being
    /// given new rows, which drops those it no longer has; the model then picks again.
    private static bool Clicked(ListView list, SelectionChangedEventArgs e) =>
        e.AddedItems.Count > 0 || e.RemovedItems.Cast<object>().Any(list.Items.Contains);

    /// Puts the list's selection in step with the model's: one login, several, or none.
    private void ShowListSelection(ListView list, IReadOnlyList<object> wanted)
    {
        var selected = list.SelectedItems;
        if (selected.Count == wanted.Count)
        {
            if (wanted.Count == 0 || (wanted.Count == 1 && Equals(selected[0], wanted[0])))
            {
                return;
            }
            var shown = selected.Cast<object>().ToHashSet();
            if (wanted.All(shown.Contains))
            {
                return;
            }
        }
        syncingSelection = true;
        try
        {
            if (wanted.Count == 0)
            {
                selected.Clear();
            }
            else if (wanted.Count == 1)
            {
                list.SelectedItem = wanted[0];
            }
            else
            {
                var wantedSet = wanted.ToHashSet();
                var toRemove = new List<object>();
                foreach (var current in selected)
                {
                    if (!wantedSet.Contains(current))
                    {
                        toRemove.Add(current);
                    }
                }
                if (toRemove.Count == selected.Count)
                {
                    selected.Clear();
                    foreach (var item in wanted)
                    {
                        selected.Add(item);
                    }
                }
                else
                {
                    foreach (var item in toRemove)
                    {
                        selected.Remove(item);
                    }
                    var remaining = selected.Cast<object>().ToHashSet();
                    foreach (var item in wanted)
                    {
                        if (!remaining.Contains(item))
                        {
                            selected.Add(item);
                        }
                    }
                }
            }
        }
        finally
        {
            syncingSelection = false;
        }
    }

    /// The place whose logins the list last showed.
    private (NavKind? Kind, string? Folder, IReadOnlyList<string> Folders) placeListed = (null, null, []);

    /// Another place's logins: the one selected there in view, however far down, or the top of
    /// the list with none.
    private void ShowArrival()
    {
        if (!model.ShowsLogins || !LoginList.IsVisible)
        {
            return;
        }
        var place = (model.Section?.Kind, model.Section?.Folder, model.SeveralFolders);
        if (place.Kind == placeListed.Kind && place.Folder == placeListed.Folder && place.SeveralFolders.SequenceEqual(placeListed.Folders))
        {
            return;
        }
        placeListed = place;
        if ((model.HasSeveral ? model.Several[0] : model.Selected ?? model.ListRows.FirstOrDefault()) is { } row)
        {
            LoginList.ScrollIntoView(row);
        }
    }

    /// The keyboard came to a login's row, or to its page: it's being used, so it's no longer
    /// only the list's first. The list itself gets it when its rows are replaced.
    private void LoginTaken(object sender, KeyboardFocusChangedEventArgs e)
    {
        if (e.NewFocus is not ListView)
        {
            model.KeepSelected();
        }
    }

    /// The pane shown with several selected, and the list's selection.
    private void ShowSeveral()
    {
        ShowListSelection(LoginList, model.HasSeveral ? [.. model.Several] : model.Selected is { } one ? [one]
            : model.PickedFound is { } found ? [found] : []);
        ShowArrival();
        var several = model.HasSeveral && model.ShowsLogins;
        SeveralPanel.Visibility = Visible(several);
        if (!several)
        {
            return;
        }
        var icons = model.IconChanging;
        SeveralText.Text = icons is not null ? $"{icons.Doing}… {icons.Done:N0} of {icons.Total:N0}"
            : "Pick one to see it, or change them all at once.";
        SeveralActions.Visibility = Visible(icons is null);
        IconProgressPanel.Visibility = Visible(icons is not null);
        if (icons is not null)
        {
            IconProgressBar.Maximum = Math.Max(1, icons.Total);
            IconProgressBar.Value = icons.Done;
            StopIconsButton.Content = icons.Stopping ? "Stopping…" : "Stop";
            StopIconsButton.IsEnabled = !icons.Stopping;
        }
        ShareSeveralButton.IsEnabled = model.CanShareSeveral;
        MoveSeveralButton.IsEnabled = model.CanMoveSeveral;
        ArchiveSeveralButton.Content = model.UnarchivesSeveral ? "Unarchive" : "Archive…";
        ArchiveSeveralButton.ToolTip = model.UnarchivesSeveral
            ? "Bring these logins back into use"
            : "Archive these logins: their accounts are no longer in use";
        ArchiveSeveralButton.IsEnabled = model.CanArchiveSeveral;
        IconSeveralButton.IsEnabled = model.CanChangeSeveralIcons;
        DeleteSeveralButton.Content = model.DeleteSeveralTitle();
        DeleteSeveralButton.ToolTip = "Delete these logins for everyone who can open them (Del)";
        DeleteSeveralButton.IsEnabled = model.CanDeleteSeveral;
    }

    /// Recently deleted's selection, and its pane for several.
    private void ShowSeveralDeleted()
    {
        ShowListSelection(DeletedList,
            model.SeveralDeleted.Count > 1 ? [.. model.SeveralDeleted] : model.SelectedDeleted is { } one ? [one] : []);
        var count = model.SeveralDeleted.Count;
        SeveralDeletedPanel.Visibility = Visible(count > 1);
        if (count > 1)
        {
            var free = !model.DeletedBusy && model.Job is null;
            SeveralDeletedTitle.Text = $"{count:N0} logins selected";
            RecoverSeveralButton.Content = $"Recover {count:N0} logins";
            PurgeSeveralButton.Content = $"Delete {count:N0} for good…";
            RecoverSeveralButton.IsEnabled = PurgeSeveralButton.IsEnabled = free;
        }
    }

    // MARK: What can be done to them all

    private async void ShareSeveralClicked(object sender, RoutedEventArgs e) => await ShowShareSeveralAsync();

    private async void MoveSeveralClicked(object sender, RoutedEventArgs e)
    {
        if (!model.HasSeveral || !model.CanMoveSeveral)
        {
            return;
        }
        var count = model.Several.Count;
        var targets = model.SeveralMoveTargets();
        var picked = await PickAsync(
            $"Move {count:N0} logins", "Where they go: a few letters of a folder's name find it.", "Move", "No folders match",
            FolderPicks(targets.Select(target => target.Folder)));
        if (picked is null || !model.HasSeveral)
        {
            return;
        }
        var folder = targets.First(target => (target.Folder ?? "") == picked).Folder;
        // Asked first when that changes who has them besides you.
        if (await model.MoveSeveralQuestionAsync(folder) is { } question)
        {
            var to = folder is null ? "No folder" : $"“{folder}”";
            if (await AskAsync($"Move {count:N0} logins to {to}?", question, ["Move", "Cancel"]) != 0 || !model.HasSeveral)
            {
                return;
            }
        }
        await model.MoveSeveralAsync(folder);
    }

    private async void ArchiveSeveralClicked(object sender, RoutedEventArgs e)
    {
        if (!model.HasSeveral || !model.CanArchiveSeveral)
        {
            return;
        }
        if (model.UnarchivesSeveral)
        {
            await model.UnarchiveSeveralAsync();
            return;
        }
        if (!model.ServerTakesArchive)
        {
            model.Message = "Archiving logins needs your server on 0.27.0 or later.";
            return;
        }
        var archivable = model.Several.Where(row => AppModel.CanChange(row.Item) && row.Item.ArchivedAt is null).ToList();
        var title = archivable.Count == 1 ? $"Archive “{archivable[0].Name}”?" : $"Archive {archivable.Count:N0} logins?";
        var (answer, reason) = await AskForTextAsync(
            title, model.ArchiveSeveralConsequence(), "", "Why, such as Account closed (optional)", "Archive", optional: true);
        if (answer == 0 && model.HasSeveral)
        {
            await model.ArchiveSeveralAsync(reason);
        }
    }

    private void IconSeveralClicked(object sender, RoutedEventArgs e)
    {
        var menu = new ContextMenu();
        foreach (var item in IconMenuItems())
        {
            menu.Items.Add(item);
        }
        Open(menu, IconSeveralButton);
    }

    /// Use site icons, Paste image and Reset icons, for the pane's Icon button and the
    /// right-click menu, as the Mac's Icon menu has them.
    private List<Control> IconMenuItems()
    {
        var free = model.IconChanging is null;
        MenuItem Item(string header, string glyph, string? tip, bool enabled, RoutedEventHandler click)
        {
            var item = new MenuItem { Header = header, Icon = MenuIcons.Of(glyph), ToolTip = tip, IsEnabled = free && enabled };
            item.Click += click;
            return item;
        }
        return
        [
            Item("Use site icons", MenuIcons.SiteIcons, AppModel.UseSiteIconsTip, model.CanUseSeveralSiteIcons,
                async (_, _) => await model.UseSiteIconsAsync()),
            Item("Paste image", MenuIcons.Paste, "Puts the picture you copied on each of their tiles", model.CanChangeSeveralIcons,
                async (_, _) => await PasteImageOnSeveralAsync()),
            new Separator(),
            Item("Reset icons", MenuIcons.Reset, null, model.CanResetSeveralIcons, async (_, _) => await model.ResetIconsAsync()),
        ];
    }

    private async Task PasteImageOnSeveralAsync()
    {
        System.Windows.Media.Imaging.BitmapSource? picture = null;
        try
        {
            picture = SecureClipboard.HasPicture ? Clipboard.GetImage() : null;
        }
        catch (System.Runtime.InteropServices.COMException error)
        {
            // Another app keeps the clipboard.
            model.Message = AppModel.Describe(error);
            return;
        }
        if (picture is not null)
        {
            await model.PutPictureAsync(picture);
        }
        else
        {
            model.Message = "There's no picture to paste. Copy one first: from a web page, an image or a screenshot.";
        }
    }

    private void StopIconsClicked(object sender, RoutedEventArgs e) => model.StopChangingIcons();

    private async void DeleteSeveralClicked(object sender, RoutedEventArgs e) => await AskToDeleteSeveralAsync();

    /// Asks before deleting them; Enter cancels, as deleting one does.
    private async Task AskToDeleteSeveralAsync()
    {
        if (!model.HasSeveral || !model.CanDeleteSeveral || model.Job is not null)
        {
            return;
        }
        var keeps = await model.KeepsDeletedAsync();
        if (asking is not null || !model.HasSeveral || model.Phase != Phase.Unlocked)
        {
            return;
        }
        var answer = await AskAsync(model.DeleteSeveralTitle("?"), model.DeleteSeveralConsequence(keeps),
            [model.DeleteSeveralTitle(""), "Cancel"], accent: 1);
        if (answer == 0 && model.HasSeveral)
        {
            await model.DeleteSeveralAsync();
        }
    }

    /// Right-clicking one of several selected: a menu for them all, as on the Mac.
    private void LoginMenuOpening(object sender, ContextMenuEventArgs e)
    {
        if (!model.HasSeveral || sender is not ListViewItem { DataContext: LoginRow row } item || !model.Several.Contains(row))
        {
            return;
        }
        e.Handled = true;
        OpenSeveralMenu(item, PlacementMode.MousePoint);
    }

    private void OpenSeveralMenu(ListViewItem item, PlacementMode placement)
    {
        var menu = new ContextMenu { PlacementTarget = item, Placement = placement };
        MenuItem Add(string header, string glyph, RoutedEventHandler click, bool enabled, string gesture = "")
        {
            var entry = new MenuItem { Header = header, Icon = MenuIcons.Of(glyph), IsEnabled = enabled, InputGestureText = gesture };
            entry.Click += click;
            menu.Items.Add(entry);
            return entry;
        }
        Add("Share…", MenuIcons.Share, ShareSeveralClicked, model.CanShareSeveral);
        Add("Move to folder…", MenuIcons.Move, MoveSeveralClicked, model.CanMoveSeveral);
        Add(model.UnarchivesSeveral ? "Unarchive" : "Archive…", MenuIcons.Archive, ArchiveSeveralClicked, model.CanArchiveSeveral);
        var icon = new MenuItem { Header = "Icon", Icon = MenuIcons.Of(MenuIcons.Icon), IsEnabled = model.CanChangeSeveralIcons };
        foreach (var entry in IconMenuItems())
        {
            icon.Items.Add(entry);
        }
        menu.Items.Add(icon);
        menu.Items.Add(new Separator());
        Add(model.DeleteSeveralTitle(), MenuIcons.Delete, DeleteSeveralClicked, model.CanDeleteSeveral, gesture: "Del");
        menu.IsOpen = true;
#if DEBUG
        openMenu = menu;
#endif
    }

    // MARK: Recently deleted

    private async void RecoverSeveralClicked(object sender, RoutedEventArgs e) => await model.RecoverSeveralAsync();

    private async void PurgeSeveralClicked(object sender, RoutedEventArgs e) => await AskToPurgeSeveralAsync();

    /// Asks before deleting them for good; Enter cancels.
    private async Task AskToPurgeSeveralAsync()
    {
        var count = model.SeveralDeleted.Count;
        if (count < 2 || model.DeletedBusy || model.Job is not null)
        {
            return;
        }
        var answer = await AskAsync(
            $"Delete {count:N0} logins for good?",
            "They can't be recovered afterwards, by you or anyone they were shared with.",
            [$"Delete {count:N0} for good", "Cancel"], accent: 1);
        if (answer == 0 && model.SeveralDeleted.Count > 1)
        {
            await model.PurgeSeveralAsync();
        }
    }

#if DEBUG
    /// Several selected, for `--snapshot`: `several=<login>,<login>,…` selects them, then
    /// `ask=deleteseveral` or `ask=archiveseveral` asks, `severalmenu` opens the right-click
    /// menu, `iconmenu` the Icon button's, `sharing` the Share dialog, `icons` their icons
    /// changing part way, and `job` a job's dialog part way.
    internal async Task ShowDemoSeveralAsync(string[] options, string names)
    {
        var wanted = names.Split(',').Select(name => name.Trim()).ToHashSet();
        if (model.IsDeletedPage)
        {
            await model.ReloadDeletedAsync();
            model.SelectDeletedRows([.. model.DeletedRows.Where(row => wanted.Contains(row.Name))]);
        }
        else
        {
            model.SelectRows([.. model.Rows.Where(row => wanted.Contains(row.Name))]);
        }
        Update();
        UpdateLayout();
        if (options.Contains("ask=deleteseveral"))
        {
            _ = model.IsDeletedPage ? AskToPurgeSeveralAsync() : AskToDeleteSeveralAsync();
        }
        else if (options.Contains("ask=archiveseveral"))
        {
            ArchiveSeveralClicked(this, new RoutedEventArgs());
        }
        else if (options.Contains("iconmenu"))
        {
            IconSeveralClicked(this, new RoutedEventArgs());
        }
        else if (options.Contains("severalmenu")
            && LoginList.ItemContainerGenerator.ContainerFromItem(model.Several[0]) is ListViewItem item)
        {
            OpenSeveralMenu(item, PlacementMode.Bottom);
        }
        else if (options.Contains("sharing"))
        {
            await ShowShareSeveralAsync();
        }
        else if (options.Contains("icons"))
        {
            model.ShowDemoIconChange();
        }
        else if (options.Contains("job"))
        {
            model.ShowDemoJob(canStop: false);
        }
        await Task.Delay(200);
        UpdateLayout();
    }
#endif
}

/// A login in the Share dialog for several: greyed, with why, if it stays as it is.
internal sealed record ShareLoginRow(LoginRow Row, string? Stays)
{
    public override string ToString() => Spoken.Join(Row.ToString(), Stays);

    public double Opacity => Stays is null ? 1 : 0.5;
}
