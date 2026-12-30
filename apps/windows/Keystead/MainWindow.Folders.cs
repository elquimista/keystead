using System.Windows;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;

namespace Keystead;

/// Folders, as on the Mac: New folder under them in the navigation pane (Ctrl+Shift+N), and
/// a folder's right-click menu: New folder inside…, Share… (Access… for someone who doesn't
/// manage it), Rename… and Delete folder….
public partial class MainWindow
{
    /// What ticking the ask dialog's box changes, while it shows one.
    private Action<bool>? askOptionChanged;

    /// Asks as `Ask` does, with a box to tick under it; `changed` says what ticking it
    /// changes, such as the text or the button.
    private Task<int> AskWithOption(
        string title, string text, string[] buttons, int accent, (string Text, string Hint)? input,
        Func<string, string?>? check, string option, bool ticked, Action<bool> changed)
    {
        var asked = Ask(title, text, buttons, accent, input, check);
        AskOption.Content = new TextBlock { Text = option, TextWrapping = TextWrapping.Wrap };
        AskOption.IsChecked = ticked;
        AskOption.Visibility = Visibility.Visible;
        askOptionChanged = changed;
        return asked;
    }

    private void AskOptionToggled(object sender, RoutedEventArgs e) => askOptionChanged?.Invoke(AskOption.IsChecked == true);

    /// A folder's menu, Recently deleted's or New folder's: made as it opens, for what you can do with it.
    private void NavMenuOpening(object sender, ContextMenuEventArgs e)
    {
        e.Handled = true;
        if (sender is ListViewItem item)
        {
            OpenNavMenu(item, PlacementMode.MousePoint);
        }
    }

    private void OpenNavMenu(ListViewItem item, PlacementMode placement)
    {
        // Nor of a folder on its way: the server doesn't know it by this name yet.
        if (item.DataContext is not NavEntry entry || model.Editor is not null || entry.Folder is { } going && model.IsMoving(going))
        {
            return;
        }
        var menu = new ContextMenu { PlacementTarget = item, Placement = placement };
        MenuItem Add(string header, string glyph, Func<Task> click, bool enabled = true, string gesture = "")
        {
            var entryItem = new MenuItem { Header = header, Icon = MenuIcons.Of(glyph), IsEnabled = enabled, InputGestureText = gesture };
            entryItem.Click += async (_, _) => await click();
            menu.Items.Add(entryItem);
            return entryItem;
        }
        if (entry is { Kind: NavKind.Folder, Folder: { } chosen } && model.SeveralFolders.Count > 1 && model.SeveralFolders.Contains(chosen))
        {
            // One of several selected together: they're deleted together, as on the Mac.
            var several = model.SeveralFolders.ToArray();
            Add($"Delete {several.Length} folders…", MenuIcons.Delete, () => AskToDeleteFoldersAsync(several), several.All(model.ManagesFolder));
        }
        else if (entry is { Kind: NavKind.Folder, IsLevel: true, Archived: false, Folder: { } level })
        {
            // A level that's no folder of its own: a folder can be made inside it.
            Add("New folder inside…", MenuIcons.NewFolder, () => NewFolderAsync(level));
        }
        else if (entry is { Kind: NavKind.Folder, IsLevel: false, Folder: { } folder })
        {
            var manages = model.ManagesFolder(folder);
            if (model.ArchivedFolderContaining(folder) is { } archived)
            {
                // In Archive: nothing new goes in, which would bring it back; Unarchive does.
                if (model.ManagesFolder(archived))
                {
                    Add(archived == folder ? "Unarchive folder" : $"Unarchive “{AppModel.LastPart(archived)}”",
                        MenuIcons.Archive, () => model.UnarchiveFolderAsync(archived));
                    menu.Items.Add(new Separator());
                }
            }
            else
            {
                Add("New folder inside…", MenuIcons.NewFolder, () => NewFolderAsync(folder));
            }
            Add(manages ? "Share…" : "Access…", manages ? MenuIcons.Share : MenuIcons.Access, () => ShowFolderShareAsync(folder));
            if (manages)
            {
                menu.Items.Add(new Separator());
                Add("Rename…", MenuIcons.Rename, () => RenameFolderAsync(folder));
                if (model.ArchivedFolderContaining(folder) is null)
                {
                    // Something to archive: an empty folder is for deleting.
                    Add("Archive folder…", MenuIcons.Archive, () => ArchiveFolderAsync(folder), model.CanArchiveFolder(folder));
                }
                Add("Delete folder…", MenuIcons.Delete, () => AskToDeleteFolderAsync(folder));
            }
        }
        else if (entry.Kind == NavKind.RecentlyDeleted)
        {
            // As the Recycle Bin has Empty Recycle Bin. The right-click has gone there already,
            // and its logins may still be on their way.
            Add("Delete all…", MenuIcons.Delete, () => ShowAndAskToPurgeAllAsync(entry),
                !model.DeletedBusy && model.Job is null && !model.ShowsNoneDeleted);
        }
        else if (entry.HasAdd)
        {
            Add("New folder…", MenuIcons.NewFolder, () => NewFolderAsync(parent: null), gesture: "Ctrl+Shift+N");
        }
        else
        {
            return;
        }
        menu.IsOpen = true;
#if DEBUG
        openMenu = menu;
#endif
    }

    /// A new folder, or one inside `parent`, which starts out shared like it unless the box
    /// is unticked; after that, each folder has its own access.
    private async Task NewFolderAsync(string? parent)
    {
        if (model.Phase != Phase.Unlocked || model.Editor is not null || asking is not null)
        {
            return;
        }
        // Inside a level that's no folder, there's nothing to share it like.
        var level = parent is not null && !model.FolderExists(parent);
        var others = parent is null || level ? null : await model.FolderOthersTextAsync(parent);
        string Text(bool like) =>
            parent is null || !like ? "Only you can see a new folder until you share it."
            : others is null ? "It starts out shared like its parent; after that, each has its own access."
            : others.Length == 0 ? $"“{parent}” isn't shared with anyone else, so neither is this."
            : $"Shared with {others}. After that, each folder has its own access: sharing one doesn't share the other.";
        string? Check(string typed)
        {
            var name = typed.Trim();
            return name.Length == 0 ? "Type a name first."
                : model.FolderExists(parent is null ? name : $"{parent} / {name}") ? "There's already a folder with that name."
                : null;
        }
        var title = parent is null ? "New folder" : $"New folder in “{parent}”";
        var hint = parent is null ? "Name, such as Production" : "Name, such as Databases";
        int answer;
        if (parent is null || level)
        {
            answer = await Ask(title, Text(false), ["Create", "Cancel"], 0, ("", hint), Check);
        }
        else
        {
            answer = await AskWithOption(title, Text(true), ["Create", "Cancel"], 0, ("", hint), Check,
                $"Share it like “{parent}”", ticked: true, like => AskText.Text = Text(like));
        }
        var shareLike = AskOption.IsChecked == true;
        if (answer == 0 && await model.CreateFolderAsync(AskInput.Text, parent, shareLike) is { } problem)
        {
            model.Message = problem;
        }
    }

    /// Archives a folder as a whole, with one reason for its logins, after saying what that
    /// does, as the Mac's sheet does.
    private async Task ArchiveFolderAsync(string folder)
    {
        if (!model.CanArchiveFolder(folder) || model.Editor is not null || asking is not null)
        {
            return;
        }
        if (!model.ServerTakesArchive)
        {
            model.Message = "Archiving needs your server on 0.27.0 or later.";
            return;
        }
        var title = $"Archive “{AppModel.LastPart(folder)}”?";
        var (text, takesReason, archives) = model.ArchiveFolderText(folder);
        if (!archives)
        {
            await AskAsync(title, text, ["Close"]);
            return;
        }
        var reason = "";
        if (takesReason)
        {
            int answer;
            (answer, reason) = await AskForTextAsync(title, text, "", "Why, such as Contract ended (optional)", "Archive",
                optional: true);
            if (answer != 0)
            {
                return;
            }
        }
        else if (await AskAsync(title, text, ["Archive", "Cancel"]) != 0)
        {
            return;
        }
        if (await model.ArchiveFolderAsync(folder, reason) is { } problem)
        {
            model.Message = problem;
        }
    }

    /// Renames a folder; the folders inside it that you manage follow.
    private async Task RenameFolderAsync(string folder)
    {
        if (!model.ManagesFolder(folder) || model.Editor is not null || asking is not null)
        {
            return;
        }
        var text = "Everyone in it sees the new name. Name it “Parent / Name” to show it inside another folder; who "
            + "can open it stays the same.";
        var inside = model.FoldersInside(folder);
        text += inside switch
        {
            0 => "",
            1 => " The folder inside it is renamed too, if you manage it.",
            _ => $" The {inside} folders inside it are renamed too, where you manage them.",
        };
        var (answer, name) = await AskForTextAsync($"Rename “{folder}”", text, folder, "Name", "Rename", typed =>
            typed.Trim().Length == 0 ? "Type a name first."
            : typed.Trim() == folder ? "Type a new name first."
            : model.FolderExists(typed) ? "There's already a folder with that name."
            : null);
        if (answer == 0 && await model.RenameFolderAsync(folder, name) is { } problem)
        {
            model.Message = problem;
        }
    }

    /// Asks before deleting a folder: what goes with it, and with a box to tick, the
    /// folders inside it you manage too. Enter cancels, as deleting a login does.
    private Task AskToDeleteFolderAsync(string folder) => AskToDeleteFoldersAsync([folder]);

    /// Deletes one folder, or several selected together, asking once.
    private async Task AskToDeleteFoldersAsync(string[] folders)
    {
        if (!folders.All(model.ManagesFolder) || model.Editor is not null || asking is not null || model.Job is not null)
        {
            return;
        }
        if (await model.FolderDeletionAsync(folders) is not { } plan || asking is not null || model.Phase != Phase.Unlocked)
        {
            return;
        }
        var folder = folders[0];
        var title = folders.Length > 1 ? $"Delete {folders.Length} folders?" : $"Delete “{folder}”?";
        var them = folders.Length > 1 ? "them" : "it";
        var (action, text) = AppModel.DeleteFolderWords(plan, withInside: false);
        var managed = plan.Inside.Where(each => each.Manage).ToList();
        int answer;
        if (managed.Count > 0)
        {
            var logins = managed.Aggregate(0UL, (sum, each) => sum + each.Logins);
            var option = $"Also delete the {(managed.Count == 1 ? "folder" : $"{managed.Count} folders")} inside {them}"
                + (logins == 0 ? ""
                    : $", with {(managed.Count == 1 ? "its" : "their")} {(logins == 1 ? "1 login" : $"{logins:N0} logins")}");
            answer = await AskWithOption(title, text, [action, "Cancel"], 1, input: null, check: null,
                option, ticked: false, with =>
                {
                    var words = AppModel.DeleteFolderWords(plan, with);
                    AskText.Text = words.Text;
                    if (AskButtons.Children[0] is Button button)
                    {
                        button.Content = words.Action;
                    }
                });
        }
        else
        {
            answer = await AskAsync(title, text, [action, "Cancel"], accent: 1);
        }
        if (answer == 0)
        {
            await model.DeleteFolderAsync(folder, plan, withInside: managed.Count > 0 && AskOption.IsChecked == true);
        }
    }

#if DEBUG
    /// Folders for `--snapshot`: `newfolder`, `newfolderin=<folder>`, `renamefolder=<folder>`,
    /// `deletefolder=<folder>`, `sharefolder=<folder>` and `foldermenu=<folder>`.
    internal async Task ShowDemoFoldersAsync(string[] options)
    {
        string? Option(string name) =>
            options.FirstOrDefault(option => option.StartsWith(name + "=", StringComparison.Ordinal))?[(name.Length + 1)..];
        // The pane's rows, made again if a folder was just archived.
        UpdateLayout();
        if (options.Contains("newfolder"))
        {
            _ = NewFolderAsync(parent: null);
        }
        else if (Option("newfolderin") is { } parent)
        {
            _ = NewFolderAsync(parent);
        }
        else if (Option("renamefolder") is { } renamed)
        {
            _ = RenameFolderAsync(renamed);
        }
        else if (Option("deletefolder") is { } deleted)
        {
            _ = AskToDeleteFolderAsync(deleted);
        }
        else if (Option("sharefolder") is { } shared)
        {
            await ShowFolderShareAsync(shared);
        }
        else if (Option("foldermenu") is { } menu
            && SectionList.ItemContainerGenerator.ContainerFromItem(
                model.Sections.First(entry => entry.Folder == menu)) is ListViewItem item)
        {
            OpenNavMenu(item, PlacementMode.Bottom);
        }
        await Task.Delay(300);
        UpdateLayout();
    }
#endif
}
