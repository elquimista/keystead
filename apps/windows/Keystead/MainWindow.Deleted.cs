using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;

namespace Keystead;

/// Recently deleted: its page, recovering a login or deleting it for good, and Delete all…
/// with its dialog, as the Mac's Recently Deleted does them.
public partial class MainWindow
{
    private void ShowDeleted()
    {
        DeletedPane.Visibility = Visible(model.IsDeletedPage);
        DeletedEmpty.Visibility = Visible(model.DeletedRows.Count == 0);
        SearchAllButton.Visibility = Visible(model.DeletedSearch.Trim().Length > 0);
        NoDeletedSelection.Visibility = Visible(model.SelectedDeleted is null && model.DeletedRows.Count > 0
            && model.SeveralDeleted.Count < 2);
        DeletedDetailsPanel.Visibility = Visible(model.SelectedDeleted is not null);
        var free = !model.DeletedBusy && model.Job is null;
        DeletedBar.Visibility = Visible(model.DeletedBusy);
        RecoverLoginButton.IsEnabled = free;
        PurgeButton.IsEnabled = free;
        PurgeAllButton.IsEnabled = free && model.HasDeleted;

        ShowSeveralDeleted();

        var job = model.Job;
        var wasShown = JobOverlay.Visibility == Visibility.Visible;
        JobOverlay.Visibility = Visible(job is not null);
        if (job is not null)
        {
            JobTitle.Text = job.Title;
            JobBar.Maximum = Math.Max(1, job.Total);
            JobBar.Value = job.Done;
            JobText.Text = $"{job.Past} {job.Done:N0} of {job.Total:N0} {(job.Total == 1 ? "login" : "logins")}";
            JobFooter.Visibility = Visible(job.CanStop);
            StopJobButton.Content = job.Stopping ? "Stopping…" : "Stop";
            StopJobButton.IsEnabled = !job.Stopping;
            if (!wasShown && job.CanStop)
            {
                Dispatcher.BeginInvoke(() => StopJobButton.Focus());
            }
        }
        else if (wasShown)
        {
            if (model.IsDeletedPage)
            {
                DeletedList.Focus();
            }
            else if (model.ShowsLogins)
            {
                LoginList.Focus();
            }
        }
    }

    private void DeletedSearchChanged(object sender, TextChangedEventArgs e) =>
        DeletedSearchHint.Visibility = Visible(DeletedSearchBox.Text.Length == 0);

    /// Escape clears the search, then goes to the list, as the down arrow does.
    private void DeletedSearchKeyDown(object sender, KeyEventArgs e)
    {
        switch (e.Key)
        {
            case Key.Escape when DeletedSearchBox.Text.Length > 0:
                model.DeletedSearch = "";
                e.Handled = true;
                break;
            case Key.Escape:
            case Key.Down:
                FocusSelectedDeleted();
                e.Handled = true;
                break;
        }
    }

    /// Nothing deleted has what's typed: the logins may.
    private void SearchAllClicked(object sender, RoutedEventArgs e)
    {
        model.SearchAllLogins();
        SearchBox.Focus();
        SearchBox.CaretIndex = SearchBox.Text.Length;
    }

    private void FocusSelectedDeleted()
    {
        if (model.SelectedDeleted is { } row
            && DeletedList.ItemContainerGenerator.ContainerFromItem(row) is ListViewItem item)
        {
            item.Focus();
        }
        else
        {
            DeletedList.Focus();
        }
    }

    private async void RecoverLoginClicked(object sender, RoutedEventArgs e) => await model.RecoverSelectedAsync();

    private async void PurgeClicked(object sender, RoutedEventArgs e) => await AskToPurgeAsync();

    /// Recover in the right-click menu: the login, or all those selected together.
    private async void RecoverMenuClicked(object sender, RoutedEventArgs e) =>
        await (model.SeveralDeleted.Count > 1 ? model.RecoverSeveralAsync() : model.RecoverSelectedAsync());

    /// A deleted login's menu says how many it acts on, as on the Mac.
    private void DeletedMenuOpening(object sender, ContextMenuEventArgs e)
    {
        if (sender is ListViewItem { ContextMenu.Items: [MenuItem recover, MenuItem delete] })
        {
            var count = model.SeveralDeleted.Count;
            recover.Header = count > 1 ? $"Recover {count:N0} logins" : "Recover";
            delete.Header = count > 1 ? $"Delete {count:N0} logins…" : "Delete…";
            recover.IsEnabled = delete.IsEnabled = !model.DeletedBusy && model.Job is null;
        }
    }

    private void DeletedListMenuOpening(object sender, ContextMenuEventArgs e) => PurgeAllMenuItem.IsEnabled = PurgeAllButton.IsEnabled;

    /// Asks before deleting the selected login for good; Enter cancels, as deleting a login does.
    private async Task AskToPurgeAsync()
    {
        if (model.SeveralDeleted.Count > 1)
        {
            await AskToPurgeSeveralAsync();
            return;
        }
        if (model.SelectedDeleted is not { } row || model.DeletedBusy || model.Job is not null)
        {
            return;
        }
        var answer = await AskAsync(
            $"Delete “{row.Name}” for good?",
            "It can't be recovered afterwards, by you or anyone it was shared with.",
            ["Delete for good", "Cancel"], accent: 1);
        if (answer == 0 && model.SelectedDeleted?.Id == row.Id)
        {
            await model.PurgeSelectedAsync();
        }
    }

    private async void PurgeAllClicked(object sender, RoutedEventArgs e) => await AskToPurgeAllAsync();

    /// Delete all… in the navigation pane's menu: shows Recently deleted as it is now, so what
    /// would go is seen, then asks. With nothing there, its list says so.
    private async Task ShowAndAskToPurgeAllAsync(NavEntry deleted)
    {
        model.Section = deleted;
        await model.ReloadDeletedAsync();
        if (model.IsDeletedPage && asking is null)
        {
            await AskToPurgeAllAsync();
        }
    }

    private async Task AskToPurgeAllAsync()
    {
        var all = model.AllDeleted;
        if (all.Count == 0 || model.DeletedBusy || model.Job is not null)
        {
            return;
        }
        var one = all.Count == 1;
        var answer = await AskAsync(
            one ? $"Delete “{all[0].Name}” for good?" : $"Delete all {all.Count:N0} logins for good?",
            one
                ? "It can't be recovered afterwards, by you or anyone it was shared with."
                : "They can't be recovered afterwards, by you or anyone they were shared with.",
            [one ? "Delete for good" : $"Delete {all.Count:N0} for good", "Cancel"], accent: 1);
        if (answer == 0)
        {
            await model.PurgeAllAsync(all);
        }
    }

    private void StopJobClicked(object sender, RoutedEventArgs e) => model.StopJob();

    /// A job's dialog takes every key: Escape is Stop, for a job that can stop.
    private bool JobKeyPressed(KeyEventArgs e)
    {
        if (JobOverlay.Visibility != Visibility.Visible)
        {
            return false;
        }
        if (e.Key == Key.Escape)
        {
            model.StopJob();
            e.Handled = true;
        }
        return true;
    }

#if DEBUG
    /// Recently deleted for `--snapshot` (with `section=Recently deleted`): `ask=purge`,
    /// `ask=purgeall`, or `purging` (Delete all… part way, its dialog over the page).
    internal async Task ShowDemoDeletedAsync(string[] options)
    {
        await model.ReloadDeletedAsync();
        Update();
        UpdateLayout();
        if (options.Contains("ask=purge"))
        {
            _ = AskToPurgeAsync();
        }
        else if (options.Contains("ask=purgeall"))
        {
            PurgeAllClicked(this, new RoutedEventArgs());
        }
        else if (options.Contains("purging"))
        {
            model.ShowDemoJob();
        }
        await Task.Delay(200);
        UpdateLayout();
    }
#endif
}
