using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Media;
using System.Windows.Threading;

namespace Keystead;

/// Logins dragged from the list onto a folder in the navigation pane, or No folder, as the
/// Mac's sidebar takes them, as messages onto a mailbox in Mail: a selected login brings the
/// rest of the selection. The folder is lit while the drag is over it (MainWindow.DragCard.cs),
/// and a closed one opens after a moment, as File Explorer's do. When the move changes who
/// has them besides you, a drop asks first, as Move to folder… does; otherwise they just
/// move. Logins you can't move don't drag, and folders you can only view, and levels, don't
/// take them. The drag carries their IDs, never their names or passwords. A folder you manage
/// drags too, as the Mac's do: onto another to go inside it, or onto the Folders heading to go
/// out to the top, asking first when anyone else can open it, as they see it move; its drag
/// carries a token, never its name. And the folders' chevrons and keys: Right opens a folder,
/// Left closes it or goes to the one it's inside.
public partial class MainWindow
{
    private const string LoginsFormat = "Keystead.Logins";
    private const string FolderFormat = "Keystead.Folder";

    /// Where a press on a folder's row began, for a drag once the pointer moves far enough.
    private Point? navDragStart;
    private NavEntry? navDragEntry;
    /// The folder being dragged, while it is, with the token its drag carries.
    private (string Folder, string Token)? activeDragFolder;

    /// Where a press on a login's row began, for a drag once the pointer moves far enough.
    private Point? dragStart;
    private LoginRow? dragRow;
    /// Pressed on one of several selected: they stay selected for a drag, and a click
    /// without one selects it alone, as File Explorer does.
    private bool pressedInSelection;
    private IReadOnlyList<Keystead.Core.ItemSummary>? activeDragLogins;
    private readonly DispatcherTimer openUnderDrag = new() { Interval = TimeSpan.FromMilliseconds(800) };
    private string? openingUnderDrag;

    private void LoginListMouseDown(object sender, MouseButtonEventArgs e)
    {
        dragStart = null;
        dragRow = null;
        pressedInSelection = false;
        if (Keyboard.Modifiers == ModifierKeys.None && IsBelowRows(LoginList, e))
        {
            model.Deselect();
            return;
        }
        if (model.Editor is not null || Ancestor<ListViewItem>(e.OriginalSource as DependencyObject) is not { DataContext: LoginRow row } item)
        {
            return;
        }
        dragStart = e.GetPosition(LoginList);
        dragRow = row;
        if (item.IsSelected && LoginList.SelectedItems.Count > 1 && Keyboard.Modifiers == ModifierKeys.None)
        {
            pressedInSelection = true;
            item.Focus();
            e.Handled = true;
        }
    }

    private void LoginListMouseMove(object sender, MouseEventArgs e)
    {
        if (dragStart is not { } start || dragRow is not { } row || e.LeftButton != MouseButtonState.Pressed)
        {
            return;
        }
        var now = e.GetPosition(LoginList);
        if (Math.Abs(now.X - start.X) < SystemParameters.MinimumHorizontalDragDistance
            && Math.Abs(now.Y - start.Y) < SystemParameters.MinimumVerticalDragDistance)
        {
            return;
        }
        dragStart = null;
        pressedInSelection = false;
        var ids = model.DraggedLogins(row.Id);
        if (ids.Count == 0)
        {
            return;
        }
        activeDragLogins = model.MovableLogins(ids);
        RaiseLoginsCard(row, activeDragLogins.Count);
        droppedOnPane = false;
        try
        {
            DragDrop.DoDragDrop(LoginList, new DataObject(LoginsFormat, string.Join("\n", ids)), DragDropEffects.Move);
        }
        finally
        {
            activeDragLogins = null;
            EndDrag();
            PutCardDown(back: !droppedOnPane);
            ShowDropOn(null);
            dragRow = null;
        }
    }

    private void LoginListMouseUp(object sender, MouseButtonEventArgs e)
    {
        if (pressedInSelection && dragRow is { } row)
        {
            model.SelectRows([row]);
        }
        pressedInSelection = false;
        dragStart = null;
        dragRow = null;
    }

    /// A press on a folder's row that can drag: not on its chevron, nor with a key held,
    /// which selects folders together, nor a double-click's second, which opens it. It's picked once it's let go, as the Mac's is and
    /// Windows 11's navigation view does: picked as it's pressed, every drag changed the page.
    private void NavDragPressed(object sender, MouseButtonEventArgs e)
    {
        navDragStart = null;
        navDragEntry = null;
        if (sender is ListViewItem { DataContext: NavEntry entry } && model.CanDragFolder(entry) && model.Editor is null
            && Keyboard.Modifiers == ModifierKeys.None && e.ClickCount == 1
            && !(e.OriginalSource is DependencyObject pressed && FindParent<Button>(pressed) is not null))
        {
            navDragStart = e.GetPosition(SectionList);
            navDragEntry = entry;
            e.Handled = true;
        }
    }

    /// The list keeps the mouse while it's pressed, to select every row it's dragged over:
    /// not here, where that went from folder to folder with one that can't be dragged.
    private void NavTookMouse(object sender, MouseEventArgs e)
    {
        if (ReferenceEquals(e.OriginalSource, SectionList))
        {
            SectionList.ReleaseMouseCapture();
        }
    }

    private void NavDragMoved(object sender, MouseEventArgs e)
    {
        if (e.LeftButton != MouseButtonState.Pressed)
        {
            // Let go outside the pane: not this row's click any more.
            navDragStart = null;
            navDragEntry = null;
        }
        if (navDragStart is not { } start || navDragEntry is not { Folder: { } folder } entry)
        {
            return;
        }
        var now = e.GetPosition(SectionList);
        if (Math.Abs(now.X - start.X) < SystemParameters.MinimumHorizontalDragDistance
            && Math.Abs(now.Y - start.Y) < SystemParameters.MinimumVerticalDragDistance)
        {
            return;
        }
        navDragStart = null;
        navDragEntry = null;
        var token = Guid.NewGuid().ToString("N");
        activeDragFolder = (folder, token);
        RaiseFolderCard(entry);
        droppedOnPane = false;
        try
        {
            DragDrop.DoDragDrop(SectionList, new DataObject(FolderFormat, token), DragDropEffects.Move);
        }
        finally
        {
            activeDragFolder = null;
            EndDrag();
            // One that was dropped slides from where it is (ShowDroppedAsync).
            if (!droppedOnPane)
            {
                PutCardDown(back: true);
                ShowDropOn(null);
            }
        }
    }

    /// Whether the last drag was dropped where something takes it.
    private bool droppedOnPane;

    private void EndDrag()
    {
        StopOpeningUnderDrag();
        scrollUnderDrag.Stop();
    }

    private void NavDragReleased(object sender, MouseButtonEventArgs e)
    {
        var pressed = navDragEntry;
        navDragStart = null;
        navDragEntry = null;
        // Let go without a drag: pressed now, as the list takes a press.
        if (pressed is not null && SectionList.ItemContainerGenerator.ContainerFromItem(pressed) is ListViewItem row)
        {
            row.RaiseEvent(new MouseButtonEventArgs(e.MouseDevice, e.Timestamp, MouseButton.Left) { RoutedEvent = MouseLeftButtonDownEvent, Source = row });
        }
    }

    private static IReadOnlyList<string>? DroppedLogins(IDataObject data) =>
        data.GetDataPresent(LoginsFormat) && data.GetData(LoginsFormat) is string ids
            ? ids.Split('\n', StringSplitOptions.RemoveEmptyEntries)
            : null;

    private void NavDragOver(object sender, DragEventArgs e)
    {
        e.Handled = true;
        var y = PointerIn(SectionList).Y;
        ScrollUnderDrag(y);
        e.Effects = AimDrag(y, e.Data) ? DragDropEffects.Move : DragDropEffects.None;
    }

    /// Lights the row at a height in the pane if it takes what's dragged, and has a closed
    /// folder there open after a moment.
    private bool AimDrag(double y, IDataObject? data = null)
    {
        if (NavEntryAt(y) is not { } entry)
        {
            ShowDropOn(null);
            StopOpeningUnderDrag();
            return false;
        }
        var takes = Takes(entry, data);
        ShowDropOn(takes ? entry : null);
        // Not the folder dragged, whose own folders it can't go into.
        if (entry is { Fold.Expanded: false, Folder: { } folder }
            && !(activeDragFolder is { Folder: var moving } && AppModel.Went(folder, moving, moving) is not null))
        {
            if (openingUnderDrag != folder)
            {
                openingUnderDrag = folder;
                openUnderDrag.Stop();
                openUnderDrag.Start();
            }
        }
        else
        {
            StopOpeningUnderDrag();
        }
        return takes;
    }

    private bool Takes(NavEntry entry, IDataObject? data) =>
        activeDragFolder is { Folder: var dragged } ? model.TakesFolder(entry, dragged)
            : activeDragLogins is { } dragging ? model.TakesMovableLogins(entry, dragging)
            : data is not null && DroppedLogins(data) is { } ids && model.TakesLogins(entry, ids);

    private async void NavDrop(object sender, DragEventArgs e)
    {
        if (NavEntryAt(PointerIn(SectionList).Y) is not { } entry)
        {
            return;
        }
        // A folder from this window's drag: its token says so.
        if (activeDragFolder is { } dragged)
        {
            if (e.Data.GetData(FolderFormat) is string token && token == dragged.Token && model.TakesFolder(entry, dragged.Folder))
            {
                e.Handled = true;
                droppedOnPane = true;
                ShowDropOn(entry);
                await DropFolderAsync(dragged.Folder, entry.HasAdd ? null : entry.Folder);
            }
            return;
        }
        if (DroppedLogins(e.Data) is not { } ids || !model.TakesLogins(entry, ids))
        {
            return;
        }
        e.Handled = true;
        droppedOnPane = true;
        await DropLoginsAsync(ids, entry.Kind == NavKind.NoFolder ? null : entry.Folder);
    }

    /// Moves a folder dropped into another, or onto the Folders heading. It slides there at
    /// once, with a ring on its row until the server has it there too; asked first when anyone
    /// else can open it or a folder going with it. Goes back, saying why, if it can't go.
    private async Task DropFolderAsync(string folder, string? parent)
    {
        if (await ShowDroppedAsync(folder, parent) is not { } moving)
        {
            return;
        }
        var (plan, problem) = await model.FolderMoveAsync(folder, parent);
        if (plan is null)
        {
            await model.PutBackAsync(moving, SlideFolder);
            if (problem is not null)
            {
                model.Message = problem;
            }
            return;
        }
        // One question at a time, if several were dropped: another would answer it with Cancel.
        while (plan.SeenByOthers && asking is not null)
        {
            await Task.Delay(200);
        }
        // Locked meanwhile.
        if (!model.IsOnItsWay(moving))
        {
            return;
        }
        if (plan.SeenByOthers)
        {
            model.SetAsking(moving, true);
            var (title, text) = AppModel.FolderMoveWords(folder, parent, plan);
            if (await AskAsync(title, text, ["Move", "Cancel"]) != 0)
            {
                await model.PutBackAsync(moving, SlideFolder);
                return;
            }
            model.SetAsking(moving, false);
        }
        await FinishDroppedAsync(moving);
    }

    /// Slides it from under its card to where it's going. Where another has its name, it can't
    /// go: it goes back, its ring there until the server says so.
    private async Task<AppModel.FolderMoving?> ShowDroppedAsync(string folder, string? parent)
    {
        ShowDropOn(model.Sections.FirstOrDefault(entry => parent is null ? entry.HasAdd : entry.Kind == NavKind.Folder && entry.Folder == parent));
        var moving = await model.StartMovingAsync(folder, parent, SlideFolder);
        if (moving is not { IsShown: true } || !Animates)
        {
            PutCardDown(back: moving is { IsShown: false });
            ShowDropOn(null);
        }
        return moving;
    }

    private async Task FinishDroppedAsync(AppModel.FolderMoving moving)
    {
        if (await model.FinishMovingAsync(moving, SlideFolder) is { } why)
        {
            model.Message = why;
        }
    }

    /// Moves what was dropped, as Move to folder… does: asked first when that changes who
    /// has them besides you.
    private async Task DropLoginsAsync(IReadOnlyList<string> ids, string? folder)
    {
        var to = folder is null ? "No folder" : $"“{folder}”";
        if (model.HasSeveral && model.Several.Any(row => row.Id == ids[0]))
        {
            var count = model.Several.Count;
            if (await model.MoveSeveralQuestionAsync(folder) is { } question
                && (await AskAsync($"Move {count:N0} logins to {to}?", question, ["Move", "Cancel"]) != 0 || !model.HasSeveral))
            {
                return;
            }
            await model.MoveSeveralAsync(folder);
        }
        else if (model.Selected is { Item: var item } && item.Id == ids[0])
        {
            if (await model.MoveQuestionAsync(folder) is { } question
                && await AskAsync($"Move “{item.Name}” to {to}?", question, ["Move", "Cancel"]) != 0)
            {
                return;
            }
            if (model.Selected?.Id == item.Id)
            {
                await model.MoveSelectedAsync(folder);
            }
        }
    }

    private void OpenUnderDrag(object? sender, EventArgs e)
    {
        openUnderDrag.Stop();
        if (openingUnderDrag is { } folder
            && model.Sections.FirstOrDefault(entry => entry.Kind == NavKind.Folder && entry.Folder == folder) is { } entry)
        {
            Fold(entry, open: true);
        }
        openingUnderDrag = null;
    }

    private void StopOpeningUnderDrag()
    {
        openUnderDrag.Stop();
        openingUnderDrag = null;
    }

    // MARK: Opening and closing folders

    private void FoldClicked(object sender, RoutedEventArgs e)
    {
        if (sender is FrameworkElement { DataContext: NavEntry { Fold: { } fold } entry })
        {
            Fold(entry, !fold.Expanded);
        }
    }

    /// Double-clicking a folder that holds others, or Archive, opens or closes it, as its
    /// chevron does. Not on the chevron itself, where each of the two clicks counts.
    private void NavDoubleClicked(object sender, MouseButtonEventArgs e)
    {
        if (e.ChangedButton != MouseButton.Left || Keyboard.Modifiers != ModifierKeys.None
            || sender is not ListViewItem { DataContext: NavEntry { Fold: { } fold } entry }
            || e.OriginalSource is DependencyObject pressed && FindParent<Button>(pressed) is not null)
        {
            return;
        }
        // The second press doesn't start a drag as well.
        navDragStart = null;
        navDragEntry = null;
        Fold(entry, !fold.Expanded);
        e.Handled = true;
    }

    /// Opens or closes a folder, or Archive over the archived folders (MainWindow.Folding.cs
    /// moves the rows).
    private void Fold(NavEntry entry, bool open) => MoveRows(entry, () =>
    {
        if (entry.Kind == NavKind.Archive)
        {
            model.ShowsArchivedFolders = open;
        }
        else if (entry.Folder is { } folder)
        {
            model.SetFolderExpanded(folder, open);
        }
    });

    /// Right opens the folder selected, Left closes it, or on one that's closed or has none
    /// inside, goes to the folder it's inside, as tree views do.
    private void SectionListKeyDown(object sender, KeyEventArgs e)
    {
        if (Keyboard.Modifiers != ModifierKeys.None || model.Section is not { } entry
            || !(entry.Kind == NavKind.Folder || entry is { Kind: NavKind.Archive, Fold: not null }))
        {
            return;
        }
        if (e.Key == Key.Right && entry.Fold is { Expanded: false })
        {
            Fold(entry, open: true);
            e.Handled = true;
        }
        else if (e.Key == Key.Left)
        {
            if (entry.Fold is { Expanded: true })
            {
                Fold(entry, open: false);
            }
            else if (entry.Folder is { } folder)
            {
                model.ShowParentFolder(folder);
            }
            e.Handled = true;
        }
        if (e.Handled)
        {
            Dispatcher.BeginInvoke(DispatcherPriority.Input, () =>
            {
                if (SectionList.SelectedItem is { } selected)
                {
                    SectionList.ScrollIntoView(selected);
                    (SectionList.ItemContainerGenerator.ContainerFromItem(selected) as ListViewItem)?.Focus();
                }
            });
        }
    }

    private static T? Ancestor<T>(DependencyObject? element) where T : DependencyObject
    {
        while (element is not null and not T)
        {
            element = element is Visual or System.Windows.Media.Media3D.Visual3D
                ? VisualTreeHelper.GetParent(element)
                : LogicalTreeHelper.GetParent(element);
        }
        return element as T;
    }

#if DEBUG
    /// For snapshots: `dropon=<folder>` (or `none` for No folder, `heading` for the Folders
    /// heading) shows a drag over one, `dragging=<folder>` with that one's card just below its
    /// row; `askarchive=<folder>` asks to archive one;
    /// `movefolder=<folder>|<parent>` drops a folder into another (nothing after the bar: out
    /// to the top), asking first if anyone else can open it.
    internal void ShowDemoFolderTree(string[] options)
    {
        UpdateLayout();
        if (options.FirstOrDefault(option => option.StartsWith("movefolder=", StringComparison.Ordinal)) is { } moved)
        {
            var parts = moved["movefolder=".Length..].Split('|', 2);
            _ = DropFolderAsync(parts[0], parts.Length < 2 || parts[1].Length == 0 ? null : parts[1]);
        }
        if (options.FirstOrDefault(option => option.StartsWith("askarchive=", StringComparison.Ordinal)) is { } asked)
        {
            _ = ArchiveFolderAsync(asked["askarchive=".Length..]);
        }
        if (options.FirstOrDefault(option => option.StartsWith("dropon=", StringComparison.Ordinal)) is { } dropOn)
        {
            var folder = dropOn["dropon=".Length..];
            var entry = model.Sections.FirstOrDefault(each => each.Folder == folder || (each.Kind == NavKind.NoFolder && folder == "none")
                || (each.HasAdd && folder == "heading"));
            ShowDropOn(entry);
        }
        if (options.FirstOrDefault(option => option.StartsWith("dragging=", StringComparison.Ordinal)) is { } dragging
            && model.Sections.FirstOrDefault(each => each.Folder == dragging["dragging=".Length..]) is { } held)
        {
            RaiseFolderCard(held);
            PlaceCard(cardHome + new Vector(14, 22));
        }
    }
#endif
}
