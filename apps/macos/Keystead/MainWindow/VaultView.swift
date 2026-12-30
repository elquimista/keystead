import OSLog
import SwiftUI

/// The unlocked vault: folders, people and groups on the left, then a list, then the details.
struct VaultView: View {
    @Bindable var model: AppModel
    @State private var search = ""
    /// Recently Deleted's own search, which goes once it's left.
    @State private var deletedSearch = ""
    /// Whether a search is on, from a click in the search field or ⌘F until it's cancelled.
    @State private var searching = false
    /// A search looks in All Logins, wherever it's started: the first thing typed takes the
    /// list there, unless another sidebar row was picked while searching, which the search
    /// then stays in, even typed again, until it's cancelled.
    @State private var rowPickedWhileSearching = false
    /// Where a search that went to All Logins was started, to go back to once it's
    /// cancelled; none if another row was picked while searching, which it stays in.
    @State private var searchStart: SearchStart?
    /// The sidebar row is changing for a search, to All Logins or back, not picked.
    @State private var switchingForSearch = false

    var body: some View {
        NavigationSplitView {
            Sidebar(model: model)
                .navigationSplitViewColumnWidth(min: 180, ideal: 210)
        } content: {
            Group {
                switch model.section ?? .allLogins {
                case .people:
                    PeopleList(model: model)
                case .groups:
                    GroupList(model: model, selection: $model.selectedGroupID)
                case .recentlyDeleted:
                    DeletedList(
                        model: model, search: $deletedSearch, selection: $model.selectedDeletedIDs,
                        searchLogins: { searchLogins(for: deletedSearch) })
                case let section:
                    // A click on another login leaves one being edited, asking first
                    // whether to save its changes.
                    LoginList(
                        model: model, section: section, search: $search,
                        startedIn: searchStart?.section,
                        searchLogins: { searchLogins(for: search) },
                        selection: Binding(get: { model.selectedItemIDs }, set: model.selectInList))
                }
            }
            .background(SearchSession(model: model, text: searchText) { started in
                searching = started
                rowPickedWhileSearching = false
                if !started { goBackAfterSearch() }
            })
            // One field for every list, so it keeps the keyboard as a search started in People
            // goes to All Logins.
            .searchable(text: searchText, prompt: searchPrompt)
            // Room for a folder's name and its two buttons, so they stay on the list's side
            // of the toolbar like every other section's.
            .navigationSplitViewColumnWidth(min: 260, ideal: 260)
        } detail: {
            // In a view of its own, which alone depends on what's selected: a click in the
            // list redraws the pane, not this view, so the list isn't made again and doesn't
            // go through every one of its rows, a second or more with thousands of logins.
            DetailPane(model: model)
        }
        // Before the list's title, as Finder has them, and beside the sidebar button when the
        // sidebar is hidden. Views of their own, which alone read the history, so a click in
        // the list doesn't make this view again.
        .toolbar {
            ToolbarItem(placement: .navigation) { HistoryButton(model: model, forward: false) }
            ToolbarItem(placement: .navigation) { HistoryButton(model: model, forward: true) }
        }
        .overlay(alignment: .bottom) {
            Notices(model: model)
        }
        // The toolbar's search field, its text level with its magnifier.
        .background(RaisesToolbarSearchText())
        // A mouse's back and forward buttons, as Back and Forward.
        .background(MouseBackForward(model: model))
        // Move To's panel, over the window.
        .background(MovePanelPresenter(model: model, logins: model.moveAsked))
        // Logins dropped on a folder in the sidebar, or moved with Move To, when that changes
        // who has them: asked first.
        .alert(
            model.askedMove?.title ?? "",
            isPresented: Binding(get: { model.askedMove != nil }, set: { if !$0 { model.askedMove = nil } }),
            presenting: model.askedMove
        ) { move in
            Button("Move") { Task { await model.move(move) } }
            Button("Cancel", role: .cancel) {}
        } message: { move in
            Text(move.consequence)
        }
        .onChange(of: model.folders) {
            // A folder that's gone (renamed, or access removed) can't stay selected.
            model.unselectGoneFolders()
        }
        .onChange(of: search) { before, typed in
            // Typed into an empty field, as a search starts or after its text is cleared.
            guard before.trimmed.isEmpty, !typed.trimmed.isEmpty, !rowPickedWhileSearching
            else { return }
            // Archive searches its own logins, which All Logins leaves out.
            if let section = model.section, Self.listsLogins(section),
               !model.listsOnlyArchived(section)
            {
                searchLogins(for: typed)
            }
        }
        .onChange(of: model.section) { left, _ in
            let forSearch = switchingForSearch
            switchingForSearch = false
            if left == .recentlyDeleted { deletedSearch = "" }
            if !forSearch {
                // Picked while searching: the search stays in this row, cancelled too.
                searchStart = nil
                if searching || !search.trimmed.isEmpty {
                    rowPickedWhileSearching = true
                }
            }
            // All Logins, gone through by a search, keeps the selection it had before.
            if !(forSearch && left == .allLogins) {
                rememberSelection(in: left)
            }
            if forSearch && model.section == .allLogins {
                // Into a search's results: the selection stays, as typing does.
            } else if model.section == .health {
                // Shown at once, as any row is, from the check run after unlocking and each
                // sync; a fresh one follows behind it. With none yet, the list says it's
                // checking, and only then are failures shown.
                let shown = model.health != nil
                if shown { keepOrBringBackSelection() }
                Task {
                    await model.checkHealth(quietly: shown)
                    if model.health != nil { keepOrBringBackSelection() }
                }
            } else if model.section == .recentlyDeleted {
                // Fetched when shown, rather than with every sync.
                Task { await model.reloadDeleted() }
            } else {
                keepOrBringBackSelection()
            }
        }
    }
}


/// The details column: the login, person, group or deleted login selected, the logins
/// selected together, or what the list is for. A view of its own, which alone reads the
/// selection, so a click in the list doesn't make the window's other columns again.
private struct DetailPane: View {
    let model: AppModel

    /// What To Change and Password Health are for, under "No Login Selected" while their
    /// list has logins. Each row already says what's wrong with its login.
    private var sectionAbout: String? {
        switch model.section {
        case .archive where model.hasStandaloneArchivedLogins:
            "These logins' accounts are no longer in use. Each is kept as it was, for everyone "
                + "who has it; Unarchive brings one back."
        case .toChange where !model.toChangeByItem.isEmpty:
            "People who lost access may still know these passwords. Change each one at its "
                + "website, then save the new one here."
        case .health where model.healthCount > 0:
            "These logins you can change have a password that's easy to guess, used for "
                + "other logins too, or unchanged for over a year. Change each one at its "
                + "website, then save the new one here."
                + (model.health?.agesKnown == false
                    ? " Old ones show once your server is on 0.13.0." : "")
        default: nil
        }
    }

    var body: some View {
        // A login being edited stays, whatever's clicked, until it's saved or its changes
        // dropped: what was clicked shows behind the question about them.
        if let item = model.editedItem {
            LoginDetail(model: model, item: item)
                .id(item.id == AppModel.newLoginID ? model.newLoginStart.uuidString : item.id)
        } else if model.section == .people {
            if let id = model.selectedUserID, let user = model.user(id: id) {
                PersonDetail(model: model, user: user)
            } else if let invite = model.invites.first(where: { $0.id == model.selectedInviteID }) {
                InviteDetail(model: model, invite: invite)
                    .id(invite.id)
            } else {
                NothingSelected {
                    Text("Select a person")
                        .foregroundStyle(.secondary)
                }
                .toolbar { PersonActions(model: model, user: nil) }
            }
        } else if model.section == .recentlyDeleted {
            let chosen = model.selectedDeleted
            if chosen.count == 1 {
                DeletedDetail(model: model, login: chosen[0])
                    .id(chosen[0].id)
            } else if chosen.count > 1 {
                NothingSelected {
                    ContentUnavailableView {
                        Label("\(chosen.count) Logins Selected", systemImage: "trash")
                    } description: {
                        Text("Recover them for everyone who had them, or delete them for good.")
                    } actions: {
                        Button("Recover \(chosen.count) Logins") {
                            Task { await model.recover(chosen) }
                        }
                        Button("Delete \(chosen.count) Logins\u{2026}") { model.purgeAsked = chosen }
                    }
                }
                .toolbar { DeletedActions(model: model, logins: chosen) }
            } else {
                NothingSelected {
                    Text(model.recentlyDeleted.isEmpty ? "" : "Select a login")
                        .foregroundStyle(.secondary)
                }
                .toolbar { DeletedActions(model: model, logins: []) }
            }
        } else if model.section == .groups {
            if let group = model.groups.first(where: { $0.id == model.selectedGroupID }) {
                GroupDetail(model: model, group: group)
                    .id(group.id)
            } else {
                NothingSelected {
                    Text(model.groups.isEmpty ? "" : "Select a group")
                        .foregroundStyle(.secondary)
                }
                .toolbar { GroupActions(model: model, group: nil) }
            }
        } else if let item = model.selectedItem {
            LoginDetail(model: model, item: item)
                .id(item.id)
        } else {
            let several = model.selectedItems
            if !several.isEmpty {
                SeveralSelected(model: model, logins: several)
                    .toolbar { LoginActions(model: model, item: nil) }
            } else {
                NothingSelected {
                    ContentUnavailableView {
                        Label("No Login Selected", systemImage: "key.horizontal")
                    } description: {
                        if let about = sectionAbout {
                            Text(about)
                        }
                    }
                }
                .toolbar { LoginActions(model: model, item: nil) }
            }
        }
    }
}

/// Back or Forward, through the logins shown, as the View menu's (⌘[ and ⌘]).
private struct HistoryButton: View {
    let model: AppModel
    let forward: Bool

    var body: some View {
        Button {
            if forward { model.goForward() } else { model.goBack() }
        } label: {
            Label(forward ? "Forward" : "Back", systemImage: forward ? "chevron.right" : "chevron.left")
        }
        .help(forward ? "Show the login you went back from" : "Show the login you were on before")
        .disabled(forward ? !model.canGoForward : !model.canGoBack)
    }
}

/// A mouse's back and forward buttons, its fourth and fifth (numbered 3 and 4), as browsers
/// take them: Back and Forward, wherever the pointer is in the main window, unlocked or
/// setting up. A sheet over it keeps its own clicks.
struct MouseBackForward: NSViewRepresentable {
    let model: AppModel

    func makeNSView(context: Context) -> Watcher { Watcher(model: model) }
    func updateNSView(_ view: Watcher, context: Context) {}

    final class Watcher: NSView {
        private let model: AppModel
        private var monitor: Any?

        init(model: AppModel) {
            self.model = model
            super.init(frame: .zero)
        }

        required init?(coder: NSCoder) { fatalError("not used") }

        deinit {
            if let monitor { NSEvent.removeMonitor(monitor) }
        }

        // Behind everything, it never takes a click itself.
        override func hitTest(_ point: NSPoint) -> NSView? { nil }

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            if let monitor { NSEvent.removeMonitor(monitor) }
            monitor = nil
            guard window != nil else { return }
            monitor = NSEvent.addLocalMonitorForEvents(matching: .otherMouseUp) { [weak self] event in
                // Only plain values cross into the main actor; the event itself isn't Sendable.
                let button = event.buttonNumber
                let windowNumber = event.windowNumber
                guard button == 3 || button == 4 else { return event }
                let stepped = MainActor.assumeIsolated {
                    self?.step(forward: button == 4, in: windowNumber) ?? false
                }
                return stepped ? nil : event
            }
        }

        private func step(forward: Bool, in windowNumber: Int) -> Bool {
            guard let window, window.windowNumber == windowNumber, window.attachedSheet == nil
            else { return false }
            if forward { model.goForward() } else { model.goBack() }
            return true
        }
    }
}

/// Where a search that went to All Logins was started, and where All Logins' own list was
/// then, as it was before the search went through it.
private struct SearchStart {
    let section: AppModel.Section
    let allLoginsPlace: (row: Int, down: CGFloat)?
}

extension VaultView {
    /// What the search field has. People and Groups list everyone: what's typed there
    /// searches the logins too, in All Logins.
    fileprivate var searchText: Binding<String> {
        switch model.section ?? .allLogins {
        case .people, .groups:
            Binding(get: { "" }, set: { if !$0.trimmed.isEmpty { searchLogins(for: $0) } })
        case .recentlyDeleted: $deletedSearch
        default: $search
        }
    }

    fileprivate var searchPrompt: String {
        switch model.section ?? .allLogins {
        case .people: "Search logins and people"
        case .groups: "Search logins and groups"
        case .recentlyDeleted: "Search deleted logins"
        case let section where model.listsOnlyArchived(section): "Search archived logins"
        default: "Search logins"
        }
    }

    /// Takes a search to All Logins, noting where it started to go back there once it's
    /// cancelled. From People or Groups, those found show above the logins.
    fileprivate func searchLogins(for typed: String) {
        guard let section = model.section, section != .allLogins else { return }
        searchStart = SearchStart(
            section: section, allLoginsPlace: model.scrolledBySection[.allLogins])
        // From a page without logins, the one last shown elsewhere doesn't come up beside
        // the results.
        if !Self.listsLogins(section), model.editingItemID == nil {
            model.selectedItemIDs = []
        }
        rowPickedWhileSearching = false
        switchingForSearch = true
        search = typed
        model.section = .allLogins
    }

    /// Back where a search started, once it's cancelled, if it went to All Logins and no
    /// other row was picked while searching. All Logins' list stays as it was.
    fileprivate func goBackAfterSearch() {
        guard let start = searchStart else { return }
        searchStart = nil
        // Not to a folder that's gone meanwhile.
        let known = Set(model.folderChoices)
        guard model.section == .allLogins, start.section.folderNames.allSatisfy(known.contains)
        else { return }
        model.scrolledBySection[.allLogins] = start.allLoginsPlace
        switchingForSearch = true
        model.section = start.section
    }

    /// Whether a sidebar row shows logins, rather than people, groups or deleted logins.
    private static func listsLogins(_ section: AppModel.Section) -> Bool {
        switch section {
        case .people, .groups, .recentlyDeleted: false
        default: true
        }
    }

    /// Notes the logins selected in a list being left, to bring back on returning to it.
    fileprivate func rememberSelection(in left: AppModel.Section?) {
        let left = left ?? .allLogins
        // As it was when left: a login selected elsewhere in the same go, as following a link
        // to one does, isn't this list's.
        let logins = model.selectionLeft.flatMap { $0.section == left ? $0.logins : nil }
            ?? model.selectedItemIDs
        // A new login being added keeps what was selected before it as this list's.
        guard Self.listsLogins(left), logins != [AppModel.newLoginID] else { return }
        model.selectedBySection[left] = logins
    }

    /// After switching sections: the login you had stays selected if the list now shown has
    /// it; otherwise the one you last had in that list comes back, as Mail shows the message
    /// you were on in each mailbox; otherwise none, and the pane says what the list is for.
    /// The details never show a login the list doesn't. One that drops out of a list while
    /// you're on it, because you just changed it, stays.
    fileprivate func keepOrBringBackSelection() {
        let section = model.section ?? .allLogins
        guard Self.listsLogins(section) else { return }
        var listed = Set(model.listedItems(matching: search, in: section).map(\.id))
        if let newLogin = model.newLogin { listed.insert(newLogin.id) }
        if model.showsArchivedInFolders && search.trimmed.isEmpty {
            listed.formUnion(model.archivedLogins(in: section).map(\.id))
        }
        let kept = model.selectedItemIDs.intersection(listed)
        let chosen = kept.isEmpty ? (model.selectedBySection[section] ?? []).intersection(listed) : kept
        if chosen != model.selectedItemIDs {
            model.selectedItemIDs = chosen
        }
    }
}

/// A view put behind a SwiftUI list, to reach the AppKit table under it, for what SwiftUI
/// has no setting for.
private class BehindList: NSView {
    /// The list's table: the one under this on screen, so not the sidebar's or another
    /// column's, which a search up from here finds first while a new list is being set up.
    private(set) weak var table: NSTableView?

    /// Called when the table is found.
    func found(_ table: NSTableView) {}

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        guard window != nil else { return }
        lookForTable()
        // Its table usually comes a moment after this: looked for again when laid out,
        // before the window is drawn, and failing that, a little later.
        if table == nil { needsLayout = true }
        for delay in [0.0, 0.3] {
            DispatchQueue.main.asyncAfter(deadline: .now() + delay) { [weak self] in
                self?.lookForTable()
            }
        }
    }

    override func setFrameSize(_ newSize: NSSize) {
        super.setFrameSize(newSize)
        lookForTable()
        if table == nil { needsLayout = true }
    }

    override func layout() {
        super.layout()
        lookForTable()
    }

    private func lookForTable() {
        guard table == nil, let root = window?.contentView?.superview, bounds.width > 0
        else { return }
        let here = convert(bounds, to: nil)
        func tables(in view: NSView) -> [NSTableView] {
            ((view as? NSTableView).map { [$0] } ?? []) + view.subviews.flatMap(tables)
        }
        // The last one there: one being replaced may still be in the window.
        let under = tables(in: root).last { table in
            guard let scroll = table.enclosingScrollView else { return false }
            let there = scroll.convert(scroll.bounds, to: nil)
            return abs(there.width - here.width) < 1
                && there.contains(NSPoint(x: here.midX, y: here.midY))
        }
        guard let under else { return }
        table = under
        found(under)
    }
}

/// The detail pane with nothing picked: its message over an empty page like the ones shown
/// when something is, so the pane and its toolbar look the same either way. Over a column
/// with no scrolling page, macOS gives the toolbar a background and a line.
private struct NothingSelected<Message: View>: View {
    @ViewBuilder let message: Message

    var body: some View {
        Form {}
            .formStyle(.grouped)
            .overlay { message }
    }
}

private struct Sidebar: View {
    let model: AppModel

    var body: some View {
        // You, Sync and Lock under the list, set off by a line across the sidebar, as Xcode
        // sets off its navigator's filter bar. The list ends above it, so folders that don't
        // all fit scroll there rather than under you.
        VStack(spacing: 0) {
            folderMoveQuestion(list)
            if let identity = model.identity {
                Divider()
                footer(identity)
            }
        }
    }

    /// Room for triangles before the sidebar's rows, as AppKit leaves when one of them holds
    /// others; none when no folder has any inside.
    private var room: CGFloat {
        !model.archivedFolderRoots.isEmpty || model.folders.contains { $0.contains(FolderNode.separator) } ? 9 : 0
    }

    private var list: some View {
        // Several folders can be selected together, with ⌘- or ⇧-click, as Mail's mailboxes
        // can; other rows go alone.
        List(selection: Binding(get: { model.sidebarSelection }, set: model.selectInSidebar)) {
            // Every row always, empty or not, so none moves and each keeps its place (and
            // its ⌘ number); an empty one says so in its list.
            Label("All Logins", systemImage: "key")
                .padding(.leading, room)
                .tag(AppModel.Section.allLogins)
            Label("Shared with Me", systemImage: "shared.with.you")
                .padding(.leading, room)
                .tag(AppModel.Section.sharedWithMe)
            Label("To Change", systemImage: "exclamationmark.triangle")
                .padding(.leading, room)
                .badge(model.toChangeCount)
                .tag(AppModel.Section.toChange)
                .help("Passwords that people who lost access may still know")
            Label("Recently Deleted", systemImage: "trash")
                .padding(.leading, room)
                .tag(AppModel.Section.recentlyDeleted)
                .help("Logins deleted in the last 30 days, which can be brought back")
                .contextMenu {
                    // As the Trash in the Dock has Empty Trash.
                    Button("Delete All\u{2026}") { model.askToPurgeAll() }
                        .disabled(model.jobProgress != nil
                            || model.section == .recentlyDeleted && model.recentlyDeleted.isEmpty)
                }
            archiveRow
            if model.showsArchivedFolders {
                // Folders archived as a whole, under Archive, as Mail nests mailboxes in one.
                FolderRows(
                    model: model,
                    nodes: model.archivedFolderRoots.map { FolderNode.subtree($0, in: model.folders) }, room: room, depth: 1)
            }
            Label("Password Health", systemImage: "heart.text.square")
                .padding(.leading, room)
                .badge(model.healthCount)
                .tag(AppModel.Section.health)
                .help("Weak, reused and old passwords among the logins you can change")
            // Folders, under their heading, a row of its own (see FoldersHeading), not in a
            // section, which would set it off with a gap that a heading doesn't have.
            FoldersHeading(model: model)
            FolderRows(model: model, nodes: FolderNode.tree(model.foldersInUse), room: room)
            Label("No Folder", systemImage: "tray")
                .padding(.leading, room)
                .tag(AppModel.Section.noFolder)
                .help("Your logins in no folder: yours alone, unless you share one")
                .modifier(TakesDrops(model: model, place: .noFolder))
            Button {
                model.sheet = .newFolder(inside: nil)
            } label: {
                Label("New Folder…", systemImage: "plus")
                    .padding(.leading, room)
            }
            .buttonStyle(.plain)
            .foregroundStyle(.secondary)
            Section("Team") {
                // Circled, so both fit the sidebar's icon column: person.2 and person.3 are wider
                // than it and crowd their text.
                Label("People", systemImage: "person.circle")
                    .padding(.leading, room)
                    .badge(model.isOwner ? model.users.filter { !$0.approved }.count : 0)
                    .tag(AppModel.Section.people)
                Label("Groups", systemImage: "person.2.circle")
                    .padding(.leading, room)
                    .tag(AppModel.Section.groups)
            }
        }
        // The rows have menus of their own; this is for the double-click.
        .contextMenu(forSelectionType: AppModel.Section.self) { _ in
        } primaryAction: { rows in
            // The list counts Return as one too, which opens nothing in a sidebar.
            guard rows.count == 1, let row = rows.first, NSApp.currentEvent?.type != .keyDown else { return }
            openOrClose(row)
        }
        .onKeyPress(keys: [.leftArrow, .rightArrow]) { press in
            openWithArrow(right: press.key == .rightArrow, all: press.modifiers.contains(.option)) ? .handled : .ignored
        }
    }

    /// Double-clicking a folder that holds others, or Archive over archived folders, opens or
    /// closes it, as its triangle does; with ⌥, those inside it too.
    private func openOrClose(_ row: AppModel.Section) {
        if row == .archive {
            guard !model.archivedFolderRoots.isEmpty else { return }
            FolderTriangle.press { _ in model.showsArchivedFolders.toggle() }
        } else if let folder = row.folderName,
            model.folders.contains(where: { $0.hasPrefix(folder + FolderNode.separator) })
        {
            FolderTriangle.press { model.open(folder, !model.expandedFolders.contains(folder), all: $0) }
        }
    }

    /// Right opens the folder selected, or Archive; Left closes it, or on one that's closed or
    /// has none inside, goes to the folder it's inside, as in Finder's lists. With ⌥,
    /// those inside it too. False when there's nothing to do.
    private func openWithArrow(right: Bool, all: Bool) -> Bool {
        guard model.sidebarSelection.count == 1, let row = model.sidebarSelection.first else { return false }
        if row == .archive {
            guard !model.archivedFolderRoots.isEmpty, model.showsArchivedFolders != right else { return false }
            withAnimation(.folders) { model.showsArchivedFolders = right }
            return true
        }
        guard let folder = row.folderName else { return false }
        let holdsFolders = model.folders.contains { $0.hasPrefix(folder + FolderNode.separator) }
        if holdsFolders, model.expandedFolders.contains(folder) != right {
            withAnimation(.folders) { model.open(folder, right, all: all) }
            return true
        }
        guard !right else { return false }
        if model.archivedFolderRoots.contains(folder) {
            model.selectInSidebar([.archive])
        } else if let parent = FolderNode.parent(of: folder) {
            model.selectInSidebar([.folder(parent)])
        } else {
            return false
        }
        return true
    }

    private func folderMoveQuestion(_ list: some View) -> some View {
        // A folder dropped where anyone else would see it move: asked first. Here rather
        // than with the logins' question, as one view shows one alert.
        list.alert(
            model.askedFolderMove?.title ?? "",
            isPresented: Binding(
                get: { model.askedFolderMove != nil }, set: { if !$0 { model.askedFolderMove = nil } }),
            presenting: model.askedFolderMove
        ) { asked in
            Button("Move") { Task { await model.finish(asked.moving, into: asked.parent) } }
            Button("Cancel", role: .cancel) { Task { await model.putBack(asked.moving) } }
        } message: { asked in
            Text(asked.consequence)
        }
    }

    private var archiveRow: some View {
        let holdsFolders = !model.archivedFolderRoots.isEmpty
        return Label("Archive", systemImage: "archivebox")
            .modifier(FolderTriangle(holdsFolders ? model.showsArchivedFolders : nil) { _ in
                model.showsArchivedFolders.toggle()
            })
            .padding(.leading, room)
            .listRowBackground(holdsFolders ? FolderTriangle.Catcher { _ in model.showsArchivedFolders.toggle() } : nil)
            .tag(AppModel.Section.archive)
            .help("Logins whose accounts are no longer in use, and folders archived as a whole, kept as they were")
    }

    private func footer(_ identity: Identity) -> some View {
        HStack(spacing: 8) {
            // Your picture: a click opens the popover to change it.
            MyPicture(model: model, size: 28)
            // You, as People shows you; a click opens your page there. The server is
            // in the tooltip and Settings › Account, not cut off here.
            Button {
                model.section = .people
                model.selectedUserID = identity.userId
            } label: {
                HStack(spacing: 8) {
                    VStack(alignment: .leading, spacing: 1) {
                        Text(identity.name)
                            .lineLimit(1)
                        Text(identity.isOwner ? "Owner" : "Member")
                            .font(.caption)
                            .foregroundStyle(.secondary)
                            .lineLimit(1)
                    }
                    Spacer(minLength: 0)
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .help("Signed in to \(host(identity.server)). Show your page in People")
            // Syncing happens on its own; this shows it, and syncs now on a click. Out
            // of the toolbar, which stays for what's selected; also in the Vault menu.
            if model.isSyncing {
                ProgressView()
                    .controlSize(.small)
                    .frame(width: 16, height: 16)
                    .help("Syncing…")
            } else {
                Button {
                    Task { await model.refresh() }
                } label: {
                    Image(systemName: "arrow.clockwise")
                }
                .buttonStyle(.borderless)
                .help("Syncs on its own every few minutes. Sync now (⌘R)")
            }
            Button {
                model.lock()
            } label: {
                Image(systemName: "lock")
            }
            .buttonStyle(.borderless)
            .help("Lock \(appName) (⇧⌘L)")
        }
        .padding(10)
        // A shade darker than the list, so it reads as a place of its own.
        .background(Color.black.opacity(0.08))
    }
}

/// A folder in the sidebar's tree. Folders nest by name ("Engineering / Databases"); a step
/// that's no folder itself, only holds folders, shows as one all the same.
struct FolderNode: Identifiable {
    /// The full name, "Engineering / Databases".
    let id: String
    /// The last part, "Databases".
    let name: String
    let isFolder: Bool
    let children: [FolderNode]

    static let separator = " / "

    /// The last part of a folder's name, "Databases" for "Engineering / Databases".
    static func lastPart(of name: String) -> String {
        name.components(separatedBy: separator).last ?? name
    }

    /// The folder or level a folder is inside, "Engineering" for "Engineering / Databases";
    /// nil at the top.
    static func parent(of name: String) -> String? {
        name.range(of: separator, options: .backwards).map { String(name[..<$0.lowerBound]) }
    }

    static func tree(_ folders: [String]) -> [FolderNode] {
        build(folders.map { $0.components(separatedBy: separator) }, under: [])
    }

    /// A folder and the folders inside it, named from it: an archived folder in Archive,
    /// "Old Agency" for "Clients / Old Agency".
    static func subtree(_ root: String, in folders: [String]) -> FolderNode {
        let path = root.components(separatedBy: separator)
        let inside = folders.filter { $0.hasPrefix(root + separator) }
            .map { Array($0.components(separatedBy: separator).dropFirst(path.count)) }
        return FolderNode(
            id: root, name: path.last ?? root, isFolder: folders.contains(root),
            children: build(inside, under: path))
    }

    private static func build(_ paths: [[String]], under prefix: [String]) -> [FolderNode] {
        var rests: [String: [[String]]] = [:]
        for path in paths where !path.isEmpty {
            rests[path[0], default: []].append(Array(path.dropFirst()))
        }
        return rests.keys
            .sorted { $0.localizedStandardCompare($1) == .orderedAscending }
            .map { head in
                let below = rests[head] ?? []
                return FolderNode(
                    id: (prefix + [head]).joined(separator: separator), name: head,
                    isFolder: below.contains(where: \.isEmpty),
                    children: build(below.filter { !$0.isEmpty }, under: prefix + [head]))
            }
    }
}

/// Folders in the sidebar, each after the one it's inside and stepped in by its depth, those
/// inside a closed one left out. One flat list, not disclosure groups in one another: as the
/// sidebar appeared, those opened a level at a time, and the slides overlapping could leave a
/// row stepped in as another one was, or drawn twice, until something else changed; and
/// moving a folder could leave one closed that should be open, or crash the app inside
/// SwiftUI. All reproduced in the Mac VM (`-shuffleFolders`, see DebugSnapshots.swift).
private struct FolderRows: View {
    let model: AppModel
    let nodes: [FolderNode]
    let room: CGFloat
    var depth = 0

    private struct Shown: Identifiable {
        let node: FolderNode
        let depth: Int
        /// The folder's own ID, which a move or a new name leaves it, so its row slides to its
        /// new place; a level that's no folder has only its name.
        let id: String
    }

    private var shown: [Shown] {
        var rows: [Shown] = []
        func add(_ nodes: [FolderNode], _ depth: Int) {
            for node in nodes {
                rows.append(Shown(node: node, depth: depth, id: model.folderIDs[node.id] ?? node.id))
                if model.expandedFolders.contains(node.id) { add(node.children, depth + 1) }
            }
        }
        add(nodes, depth)
        return rows
    }

    var body: some View {
        ForEach(shown) { row in
            FolderRow(model: model, node: row.node, indent: room + CGFloat(row.depth) * 13, atTop: row.depth == 0)
        }
    }
}

extension Animation {
    /// Folders opening and closing in the sidebar, as long as AppKit's take.
    static let folders = Animation.easeInOut(duration: 0.2)
}

/// The triangle beside a sidebar row that holds folders: a click opens or closes it, with
/// ⌥ those inside it too, as Finder's do. Drawn just before the row's icon, where a
/// disclosure group has it, which for a row at the top is outside its content: a click there
/// lands on the row's background (`Catcher`).
struct FolderTriangle: ViewModifier {
    /// Whether it's open; nil for a row that holds no folders, which has none.
    let open: Bool?
    let toggle: (_ all: Bool) -> Void

    init(_ open: Bool?, toggle: @escaping (_ all: Bool) -> Void) {
        self.open = open
        self.toggle = toggle
    }

    static let width: CGFloat = 16

    @MainActor
    static func press(_ toggle: (_ all: Bool) -> Void) {
        withAnimation(.folders) { toggle(NSEvent.modifierFlags.contains(.option)) }
    }

    func body(content: Content) -> some View {
        content
            .overlay(alignment: .leading) {
                if let open {
                    Image(systemName: "chevron.right")
                        .font(.system(size: 9.5, weight: .semibold))
                        .rotationEffect(.degrees(open ? 90 : 0))
                        // Where AppKit draws one, open and closed, as measured in the Mac VM.
                        .offset(x: open ? -0.5 : 0.25, y: open ? 0.5 : 0.75)
                        .frame(width: Self.width, height: 28)
                        .contentShape(Rectangle())
                        .onTapGesture { Self.press(toggle) }
                        .offset(x: 1 - Self.width)
                        .accessibilityHidden(true)
                }
            }
            .accessibilityValue(open.map { $0 ? "Open" : "Closed" } ?? "")
            .accessibilityActions {
                if let open {
                    Button(open ? "Close" : "Open") { toggle(false) }
                }
            }
    }

    /// Takes the clicks on a top row's triangle, at the left of its background.
    struct Catcher: View {
        let toggle: (_ all: Bool) -> Void

        var body: some View {
            HStack(spacing: 0) {
                Color.clear
                    .frame(width: 27)
                    .contentShape(Rectangle())
                    .onTapGesture { FolderTriangle.press(toggle) }
                Spacer(minLength: 0)
            }
        }
    }
}

private struct FolderRow: View {
    let model: AppModel
    let node: FolderNode
    /// How far it's stepped in: as far as a disclosure group steps in what's inside it.
    let indent: CGFloat
    /// Not inside another: its triangle is outside its content (see `FolderTriangle`).
    let atTop: Bool

    var body: some View {
        // A level that isn't a folder, only holds folders (imports before 0.23.0 left these),
        // shows and acts as one: a login or folder put in it, or sharing, renaming or
        // deleting it, makes it a folder of yours first.
        let folder = node.id
        let holdsFolders = !node.children.isEmpty
        let toggle: (Bool) -> Void = { model.open(folder, !model.expandedFolders.contains(folder), all: $0) }
        Label(node.name, systemImage: "folder")
            .modifier(FolderTriangle(holdsFolders ? model.expandedFolders.contains(folder) : nil, toggle: toggle))
            .padding(.leading, indent)
            .tag(AppModel.Section.folder(folder))
            .contextMenu {
                // Right-clicking one of several selected folders acts on them all, as
                // in Mail and Finder; any other row, on that row alone.
                let several = model.selectedFolders
                if several.count > 1 && several.contains(folder) {
                    Button("Delete \(several.count) Folders\u{2026}", role: .destructive) {
                        model.show(.deleteFolders(several), making: several)
                    }
                    .disabled(!several.allSatisfy(model.manages(folder:)))
                } else {
                    // Not one on its way: the server doesn't know it by this name yet.
                    menu(for: folder).disabled(model.isMoving(folder: folder))
                }
            }
            .modifier(TakesDrops(
                model: model, place: .folder(folder), drags: (folder, indent), opens: holdsFolders,
                triangle: holdsFolders && atTop ? toggle : nil))
            .overlay(alignment: .trailing) {
                // Moved here, until the server has it here too, as a moved login's row says.
                if model.showsMoving(folder: folder) {
                    ProgressView()
                        .controlSize(.small)
                        .help("Moving\u{2026}")
                        .accessibilityLabel("Moving")
                }
            }
    }

    @ViewBuilder
    private func menu(for folder: String) -> some View {
        if let archived = model.archivedFolder(containing: folder) {
            // In Archive: nothing new goes in, which would bring it back; Unarchive does.
            if model.manages(folder: archived) {
                Button(archived == folder
                    ? "Unarchive Folder"
                    : "Unarchive \u{201C}\(FolderNode.lastPart(of: archived))\u{201D}"
                ) {
                    Task { await model.unarchiveFolder(archived) }
                }
                Divider()
            }
        } else {
            Button("New Login in \u{201C}\(node.name)\u{201D}") {
                model.startNewLogin(in: folder)
            }
            .disabled(model.folderRoles[folder] == .view)
            Button("New Folder Inside…") { model.sheet = .newFolder(inside: folder) }
        }
        if model.manages(folder: folder) {
            Button("Share \u{201C}\(node.name)\u{201D}…") {
                model.show(.share(folder: folder, user: nil), making: [folder])
            }
        }
        Button("Access…") { model.show(.manageFolder(folder), making: [folder]) }
        if model.manages(folder: folder) {
            Divider()
            Button("Rename…") { model.show(.renameFolder(folder), making: [folder]) }
            if model.archivedFolder(containing: folder) == nil {
                // Something to archive: an empty folder is for deleting.
                Button("Archive Folder…") { model.sheet = .archiveFolder(folder) }
                    .disabled(!model.hasLogins(inside: folder))
            }
            Button("Delete Folder…", role: .destructive) {
                model.show(.deleteFolders([folder]), making: [folder])
            }
        }
    }
}

/// Each sidebar row's list keeps its own place: back in a row, its list is scrolled to where
/// it was, as Mail's are for each mailbox. A login selected out of view, such as one kept from
/// the row before, is scrolled to the middle of the list, unless another selected one is
/// already in view. Done on the list's table, as SwiftUI can't read or set where a list is
/// scrolled to before macOS 15.
/// ⇧↩ copies the selected login's username, ⌥↩ its one-time code and ⇧⌘↩ its URL, as in
/// quick search; ↩ copies its password, as the list's primary action. Only while the list
/// has the focus.
private struct CopiesWithReturn: NSViewRepresentable {
    let model: AppModel

    func makeNSView(context: Context) -> Watcher {
        Watcher(model: model)
    }

    func updateNSView(_ watcher: Watcher, context: Context) {}

    final class Watcher: BehindList {
        private let model: AppModel
        private var monitor: Any?

        init(model: AppModel) {
            self.model = model
            super.init(frame: .zero)
        }

        required init?(coder: NSCoder) { fatalError("not used") }

        deinit {
            if let monitor { NSEvent.removeMonitor(monitor) }
        }

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            if let monitor { NSEvent.removeMonitor(monitor) }
            monitor = nil
            guard window != nil else { return }
            monitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [weak self] event in
                // Only plain values cross into the main actor; the event itself isn't Sendable.
                let returnKey = event.keyCode == 36 || event.keyCode == 76
                let modifiers = event.modifierFlags.intersection([.command, .option, .control, .shift])
                let windowNumber = event.windowNumber
                guard returnKey, [.shift, .option, [.shift, .command]].contains(modifiers) else { return event }
                let copied = MainActor.assumeIsolated {
                    self?.copies(modifiers == .shift ? .username : modifiers == .option ? .oneTimeCode : .url,
                                 in: windowNumber) ?? false
                }
                return copied ? nil : event
            }
        }

        private enum ReturnCopy { case username, oneTimeCode, url }

        private func copies(_ what: ReturnCopy, in windowNumber: Int) -> Bool {
            guard let window, window.windowNumber == windowNumber, let table,
                  window.firstResponder === table, let item = model.selectedItem
            else { return false }
            switch what {
            case .username: model.copyUsername(of: item)
            case .oneTimeCode: Task { await model.copyOneTimeCode(of: item) }
            case .url:
                if item.url.isEmpty {
                    NSSound.beep()
                } else {
                    model.copyURL(of: item)
                }
            }
            return true
        }
    }
}

/// The list's place, kept with the selection read here rather than in the list's body: a
/// list whose body read it would go through every one of its rows again on each click, a
/// second or more with thousands of logins.
private struct ListPlace: View {
    let model: AppModel
    let section: AppModel.Section
    let selection: Binding<Set<ItemSummary.ID>>
    /// Rows before the logins: people or groups a search found, with the headings.
    var leading = 0
    let items: [ItemSummary]
    /// Rows after a folded section's heading, such as a folder's archived logins, opened.
    var trailing: [ItemSummary] = []
    /// Headings in the list, which are rows of its table too.
    var headings = 0
    let query: String

    var body: some View {
        let selected = selection.wrappedValue
        let after = leading + items.count + headings
        KeepsListsPlace(
            model: model, section: section, selection: selected,
            rows: after + trailing.count, query: query,
            selectedRows: selected.isEmpty ? []
                : items.indices.filter { selected.contains(items[$0].id) }.map { $0 + leading }
                + trailing.indices.filter { selected.contains(trailing[$0].id) }.map { $0 + after })
    }
}

private struct KeepsListsPlace: NSViewRepresentable {
    let model: AppModel
    let section: AppModel.Section
    let selection: Set<ItemSummary.ID>
    let rows: Int
    /// What's searched for, if anything: a search's results start at the top, and aren't
    /// remembered as where the row's list was.
    let query: String
    /// Where the selected logins are in the list. Worked out here, as a new list's table
    /// doesn't have a selected row that's out of view selected yet.
    let selectedRows: [Int]

    func makeNSView(context: Context) -> Keeper {
        Keeper(model: model, section: section)
    }

    func updateNSView(_ keeper: Keeper, context: Context) {
        keeper.update(
            section: section, rows: rows, selectedRows: selectedRows,
            selection: selection, query: query)
    }

    final class Keeper: BehindList {
        private let model: AppModel
        private var section: AppModel.Section
        private var selection: Set<ItemSummary.ID>?
        var rows = 0
        var selectedRows: [Int] = []
        private var query = ""
        private var searching: Bool { !query.isEmpty }
        /// What's to happen once the table has the rows SwiftUI is giving it.
        private var onceRowsAreIn: (() -> Void)?
        private var placed = false
        private var observers: [NSObjectProtocol] = []
        /// Whether the list being replaced had the keyboard focus, for the next one to take.
        private static var listHadFocus = false
        /// Whether this list's table had the focus when it went: its table goes before this
        /// does, leaving the focus with the window, as it would when the list is replaced.
        private var focusWentWithTable = false
        private var watchingFocus: NSKeyValueObservation?

        init(model: AppModel, section: AppModel.Section) {
            self.model = model
            self.section = section
            super.init(frame: .zero)
        }

        required init?(coder: NSCoder) { fatalError("not used") }

        deinit {
            observers.forEach(NotificationCenter.default.removeObserver)
        }

        override func viewWillMove(toWindow newWindow: NSWindow?) {
            if newWindow == nil, focusWentWithTable {
                Self.listHadFocus = true
            }
            super.viewWillMove(toWindow: newWindow)
        }

        func update(
            section newSection: AppModel.Section, rows newRows: Int,
            selectedRows newSelectedRows: [Int], selection newSelection: Set<ItemSummary.ID>,
            query newQuery: String
        ) {
            let sectionChanged = newSection != section
            let queryChanged = newQuery != query
            let selectionChanged = newSelection != selection
            rows = newRows
            selectedRows = newSelectedRows
            selection = newSelection
            query = newQuery

            if sectionChanged {
                section = newSection
                placed = false
                onceRowsAreIn = nil
                placeOnceRowsAreIn()
                DispatchQueue.main.async { [weak self] in self?.placeOnceRowsAreIn() }
                return
            }
            if selectionChanged, placed {
                DispatchQueue.main.async { [weak self] in self?.revealSelection() }
            }
            if queryChanged, placed {
                // Once the table has them: a search's results from the top. Cancelled, the
                // whole list shows the login picked from them, and that's where it is now.
                onceRowsAreIn = query.isEmpty
                    ? { [weak self] in
                        self?.revealSelection()
                        self?.remember()
                    }
                    : { [weak self] in self?.showTop() }
                DispatchQueue.main.async { [weak self] in self?.runOnceRowsAreIn() }
            }
        }

        override func found(_ table: NSTableView) {
            // Unless something else has taken it, such as the sidebar row just clicked.
            if Self.listHadFocus, let window, window.firstResponder === window {
                window.makeFirstResponder(table)
            }
            Self.listHadFocus = false
            watchingFocus = window?.observe(\.firstResponder, options: [.old, .new]) {
                [weak self, weak table] window, change in
                MainActor.assumeIsolated {
                    guard let table, change.oldValue.flatMap({ $0 }) === table else { return }
                    self?.focusWentWithTable = change.newValue.flatMap { $0 } === window
                }
            }
            // Placed as soon as its rows are in, before the list is first drawn.
            table.postsFrameChangedNotifications = true
            observers.append(NotificationCenter.default.addObserver(
                forName: NSView.frameDidChangeNotification, object: table, queue: nil
            ) { [weak self] _ in
                MainActor.assumeIsolated {
                    self?.placeOnceRowsAreIn()
                    // After the table's done reloading, its rows' heights in.
                    DispatchQueue.main.async { self?.runOnceRowsAreIn() }
                }
            })
            if let clip = table.enclosingScrollView?.contentView {
                clip.postsBoundsChangedNotifications = true
                observers.append(NotificationCenter.default.addObserver(
                    forName: NSView.boundsDidChangeNotification, object: clip, queue: nil
                ) { [weak self] _ in
                    MainActor.assumeIsolated { self?.remember() }
                })
            }
            placeOnceRowsAreIn()
        }

        private func runOnceRowsAreIn() {
            guard let action = onceRowsAreIn, let table, table.numberOfRows == rows else { return }
            onceRowsAreIn = nil
            if isShown { action() }
        }

        /// Whether this is the list shown, rather than one being replaced, as All Logins is
        /// when a cancelled search goes back where it started.
        private var isShown: Bool {
            (model.section ?? .allLogins) == section
        }

        private func placeOnceRowsAreIn() {
            guard !placed, let table, let scroll = table.enclosingScrollView else { return }
            if rows == 0 && table.numberOfRows == 0 {
                placed = true
                return
            }
            guard table.numberOfRows > 0, (rows == 0 || table.numberOfRows == rows) else { return }
            placed = true
            // A search's results, from the top.
            let place = searching ? nil : model.scrolledBySection[section]
            if let place, place.row < table.numberOfRows {
                setTop(of: scroll) { table.rect(ofRow: place.row).minY + place.down }
            } else {
                showTop()
            }
            // A login brought from another row is shown. Back with the one this row was left
            // with, it's left where it was, even if scrolled away from.
            if !searching, place == nil || selection ?? [] != model.selectedBySection[section] ?? [] {
                revealSelection()
                // Again once the rows around it are drawn: rows not drawn yet have estimated
                // heights, which can leave it cut off at the bottom.
                DispatchQueue.main.async { [weak self] in self?.revealSelection() }
            }
            DispatchQueue.main.async { [weak self] in self?.selectRowsOutOfView() }
            // From now on, wherever it's scrolled to is this row's place.
            remember()
        }

        private func remember() {
            // Not while the list is taken down or switching sections, nor in a search's
            // results, which aren't the row's list.
            guard placed, !searching, isShown, let table, let scroll = table.enclosingScrollView,
                  scroll.documentView != nil
            else { return }
            let top = scroll.contentView.bounds.minY + scroll.contentInsets.top
            let rows = table.rows(in: NSRect(x: 0, y: top, width: table.bounds.width, height: 1))
            guard rows.length > 0 else { return }
            let row = rows.location
            model.scrolledBySection[section] = (row, top - table.rect(ofRow: row).minY)
        }

        /// Selects the selected logins' rows in a new list's table, which leaves those out of
        /// view unselected until they're shown: the arrow keys would start from nowhere.
        private func selectRowsOutOfView() {
            guard let table, table.selectedRowIndexes.isEmpty, table.numberOfRows == rows
            else { return }
            let selected = IndexSet(selectedRows.filter { $0 < rows })
            if !selected.isEmpty {
                table.selectRowIndexes(selected, byExtendingSelection: false)
            }
        }

        private func showTop() {
            guard let scroll = table?.enclosingScrollView else { return }
            setTop(of: scroll) { 0 }
        }

        /// Scrolls to the first selected row, in the middle, when no selected row is in view.
        private func revealSelection() {
            let selected = selectedRows.filter { $0 < table?.numberOfRows ?? 0 }
            guard let table, let scroll = table.enclosingScrollView, let first = selected.first
            else { return }
            let clip = scroll.contentView.bounds
            let insets = scroll.contentInsets
            let shownHeight = clip.height - insets.top - insets.bottom
            let shown = NSRect(
                x: 0, y: clip.minY + insets.top, width: clip.width, height: shownHeight)
            let anyInView = selected.contains { row in
                let rect = table.rect(ofRow: row)
                return rect.minY >= shown.minY && rect.maxY <= shown.maxY
            }
            guard !anyInView else { return }
            setTop(of: scroll) { table.rect(ofRow: first).midY - shownHeight / 2 }
        }

        /// Scrolls so the list's top, under the toolbar, is at `y` in its rows, kept within
        /// them. Twice: rows not shown yet have estimated heights until they're laid out.
        private func setTop(of scroll: NSScrollView, to y: () -> CGFloat) {
            let clip = scroll.contentView
            for _ in 0..<2 {
                let highest = -scroll.contentInsets.top
                let height = scroll.documentView?.frame.height ?? 0
                let lowest = max(highest, height - clip.bounds.height + scroll.contentInsets.bottom)
                let wanted = y() - scroll.contentInsets.top
                clip.scroll(to: NSPoint(x: clip.bounds.minX, y: min(max(wanted, highest), lowest)))
                scroll.reflectScrolledClipView(clip)
                scroll.layoutSubtreeIfNeeded()
            }
        }
    }
}

// MARK: - Logins

/// Tells when a search starts, with a click in the search field or ⌘F, and when it ends:
/// cancelled with Escape, the field's clear button, or by clicking away from it empty.
/// Escape cancels it wherever the focus is in the window, as in the field: in the list, the
/// sidebar or the login's page. Not while a login is edited, whose Cancel it is. Put inside
/// what's searchable.
private struct SearchSession: View {
    @Environment(\.isSearching) private var isSearching
    @Environment(\.dismissSearch) private var dismissSearch
    let model: AppModel
    @Binding var text: String
    var startedOrEnded: (Bool) -> Void = { _ in }

    var body: some View {
        EscapeCancelsSearch(
            active: isOn && model.editingItemID == nil,
            cancel: cancel,
            // The field clears itself; SwiftUI doesn't always say its search is over.
            cancelledInField: {
                if model.editingItemID == nil { startedOrEnded(false) }
            })
            .onChange(of: isSearching) { _, searching in startedOrEnded(searching) }
            .onChange(of: model.searchesEnded) { if isOn { cancel() } }
    }

    private var isOn: Bool { isSearching || !text.isEmpty }

    private func cancel() {
        text = ""
        dismissSearch()
        startedOrEnded(false)
    }
}

/// Escape pressed in the window: outside its text fields while `active`, it's `cancel`led
/// here; in the toolbar's search field, which clears itself, `cancelledInField` follows.
private struct EscapeCancelsSearch: NSViewRepresentable {
    let active: Bool
    let cancel: () -> Void
    let cancelledInField: () -> Void

    func makeNSView(context: Context) -> Watcher {
        Watcher()
    }

    func updateNSView(_ watcher: Watcher, context: Context) {
        watcher.active = active
        watcher.cancel = cancel
        watcher.cancelledInField = cancelledInField
    }

    final class Watcher: NSView {
        var active = false
        var cancel: () -> Void = {}
        var cancelledInField: () -> Void = {}
        private var monitor: Any?

        deinit {
            if let monitor { NSEvent.removeMonitor(monitor) }
        }

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            if let monitor { NSEvent.removeMonitor(monitor) }
            monitor = nil
            guard window != nil else { return }
            monitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [weak self] event in
                // Only plain values cross into the main actor; the event itself isn't Sendable.
                let escape = event.keyCode == 53
                    && event.modifierFlags.intersection([.command, .option, .control, .shift]).isEmpty
                let windowNumber = event.windowNumber
                guard escape else { return event }
                let cancelled = MainActor.assumeIsolated {
                    self?.cancelsSearch(in: windowNumber) ?? false
                }
                return cancelled ? nil : event
            }
        }

        /// Whether Escape is taken here, not passed on.
        private func cancelsSearch(in windowNumber: Int) -> Bool {
            guard let window, window.windowNumber == windowNumber, window.attachedSheet == nil
            else { return false }
            if let editor = window.firstResponder as? NSTextView {
                // The search field clears itself; other fields keep their own Escape, as
                // does one putting together a character from several keys.
                if !editor.hasMarkedText(), let field = editor.delegate as? NSSearchField,
                   field === ToolbarSearch.searchItem(in: window)?.searchField
                {
                    DispatchQueue.main.async { [weak self] in self?.cancelledInField() }
                }
                return false
            }
            guard active else { return false }
            cancel()
            return true
        }
    }
}

/// How many a list has, under its title as Mail counts a mailbox's messages, or how many a
/// search found. Nothing for an empty list, which says so itself.
private func countText(_ count: Int, one: String, many: String, searching: Bool) -> String {
    if searching { return count == 0 ? "None found" : "\(count.formatted()) found" }
    return count == 0 ? "" : count == 1 ? "1 \(one)" : "\(count.formatted()) \(many)"
}

private struct LoginList: View {
    let model: AppModel
    let section: AppModel.Section
    @Binding var search: String
    /// Where the search that came here started, if not in All Logins: from People or Groups,
    /// those it finds show above the logins.
    let startedIn: AppModel.Section?
    /// Takes what's typed to All Logins, from an archived list where nothing matches.
    let searchLogins: () -> Void
    @Binding var selection: Set<ItemSummary.ID>
    /// The found person or group the arrow keys are on; Return opens it.
    @State private var pickedMatch: TeamMatch.ID?

    private var folder: String? {
        if case .folder(let folder) = section { return folder }
        return nil
    }

    private var title: String {
        switch section {
        // Its own name: the sidebar shows where it sits, and the whole path leaves no room
        // for the folder's buttons.
        case .folder(let folder):
            folder.components(separatedBy: FolderNode.separator).last ?? folder
        case .folders(let folders): "\(folders.count) Folders"
        case .sharedWithMe: "Shared with Me"
        case .noFolder: "No Folder"
        case .toChange: "To Change"
        case .health: "Password Health"
        case .archive: "Archive"
        case .allLogins, .people, .groups, .recentlyDeleted: "All Logins"
        }
    }

    var body: some View {
        let saved = model.listedItems(matching: search, in: section)
        // A new login being added comes first, as Contacts puts a new card.
        let items = (model.newLogin.map { [$0] } ?? []) + saved
        // Rows only, like every other list; what a section is for shows in the login pane
        // until one is picked. The list stays when it's empty, under the empty state: a
        // column without one gets a toolbar background and a line the others don't have.
        // On Password Health, logins whose every problem you ignore go at the end, folded
        // under their own heading, as Reminders keeps completed ones.
        let ignored = section == .health ? items.filter(isIgnored) : []
        let shown = ignored.isEmpty ? items : items.filter { !isIgnored($0) }
        // Read once here, not by each row: SwiftUI goes through every row on each click in
        // the list, and thousands of rows each reading the model add up to a second or more.
        let busy = RowsBusy(moving: model.movingIDs, changingIcons: model.iconChange?.waiting ?? [])
        // In a folder, its archived logins at the end, folded, as Ignored is on Password
        // Health: what it had shows, while its list is what's in use. Not in a search's
        // results, which leave archived logins out.
        let archived = search.trimmed.isEmpty ? model.archivedLogins(in: section) : []
        let archivedOpen = model.showsArchivedInFolders
        // The people or groups found, a few at most, above the logins, so a long list of
        // those can't push them out of sight; no headings when there are none.
        let team = section == .allLogins ? teamMatches(search, on: startedIn, model: model) : []
        List(selection: team.isEmpty ? $selection : selection(with: team)) {
            if team.isEmpty {
                rows(shown, busy: busy)
            } else {
                Section(startedIn == .groups ? "Groups" : "People") {
                    ForEach(team) { TeamMatchRow(model: model, match: $0) }
                }
                if !shown.isEmpty {
                    Section("Logins") { rows(shown, busy: busy) }
                }
            }
            if !ignored.isEmpty {
                let open = model.showsIgnoredHealth
                Section {
                    if open { rows(ignored, busy: busy) }
                } header: {
                    foldedHeading(
                        "\(ignored.count) Ignored", open: open,
                        help: open
                            ? "Hide the logins whose problems you ignore"
                            : "Show the logins whose problems you ignore"
                    ) { model.showsIgnoredHealth.toggle() }
                }
            }
            if !archived.isEmpty {
                Section {
                    if archivedOpen { rows(archived, busy: busy) }
                } header: {
                    foldedHeading(
                        "\(archived.count) Archived", open: archivedOpen,
                        help: archivedOpen
                            ? "Hide the archived logins"
                            : "Show the logins archived here: accounts no longer in use"
                    ) { model.showsArchivedInFolders.toggle() }
                }
            }
        }
        .background(CopiesWithReturn(model: model))
        .background(ListPlace(
            model: model, section: section, selection: $selection,
            leading: team.isEmpty ? 0 : team.count + (shown.isEmpty ? 1 : 2), items: items,
            trailing: archivedOpen ? archived : [], headings: archived.isEmpty ? 0 : 1,
            query: search.trimmed))
        // The new login has none of these until it's saved.
        .contextMenu(forSelectionType: ItemSummary.ID.self) { ids in
            // The Login menu's items, for the logins clicked.
            let chosen = ids.count == 1
                ? ids.compactMap(model.item(id:))
                : (saved.filter { ids.contains($0.id) } + archived.filter { ids.contains($0.id) })
            if !chosen.isEmpty {
                LoginMenuItems(model: model, logins: chosen)
            }
        } primaryAction: { ids in
            // Double-click or Return copies the password, or opens the person or group found.
            if let match = team.first(where: { ids.contains($0.id) }) {
                open(match)
            } else if ids.count == 1, let id = ids.first, let item = model.item(id: id) {
                Task { await model.copyPassword(of: item) }
            }
        }
        // ⌘C and Delete while the list has focus; text fields keep their own.
        .onCommand(#selector(NSText.copy(_:))) {
            if let item = model.selectedItem {
                Task { await model.copyPassword(of: item) }
            }
        }
        .onDeleteCommand {
            let several = model.selectedItems
            if several.count > 1 {
                if several.contains(where: { $0.role != .view }) {
                    model.sheet = .deleteLogins(several)
                }
            } else if let item = model.selectedItem, item.role != .view {
                model.sheet = .deleteLogin(item)
            }
        }
        // Logins added or deleted slide in and out on short lists; typing a search or changing
        // thousands of rows doesn't animate.
        .animation(shown.count < 200 ? .snappy(duration: 0.25) : nil, value: model.items.count)
        // Logins dropped on a folder: moved on screen at once, sliding out of a folder's list.
        .animation(shown.count < 200 ? .snappy(duration: 0.25) : nil, value: model.movesShown)
        .overlay {
            // A folder whose logins are all archived shows their heading instead.
            if shown.isEmpty && archived.isEmpty && team.isEmpty {
                emptyState
            }
        }
        .navigationTitle(title)
        // Those in the list itself: not a login still being added, nor those folded at its
        // end, whose heading counts them.
        .navigationSubtitle(countText(
            team.count + shown.count - (model.newLogin == nil ? 0 : 1), one: "login",
            many: "logins", searching: !search.trimmed.isEmpty))
        .toolbar {
            // Always there, so the toolbar keeps one layout in every section; greyed out
            // where a new login wouldn't show up in the list (Password Health, To Change,
            // Shared with Me) or the folder is view only. It goes in the folder shown.
            ToolbarItem {
                let place = model.newLoginPlace
                Button {
                    if let place { model.startNewLogin(in: place) }
                } label: {
                    Label("New Login", systemImage: "plus")
                }
                .help(place != nil ? "Add a login here" : "New logins go in All Logins or a folder")
                .disabled(place == nil)
            }
            if let folder {
                ToolbarItem {
                    Button {
                        model.show(.manageFolder(folder), making: [folder])
                    } label: {
                        Label("Access", systemImage: "person.2")
                    }
                    .help("Who has access to \u{201C}\(folder)\u{201D}")
                }
            }
        }
    }

    /// The list's selection with people or groups found in it: a click on one opens it, and
    /// the arrow keys go through them as through the logins.
    private func selection(with team: [TeamMatch]) -> Binding<Set<String>> {
        Binding(
            get: { pickedMatch.map { [$0] } ?? selection },
            set: { ids in
                guard let match = team.first(where: { ids.contains($0.id) }) else {
                    pickedMatch = nil
                    selection = ids
                    return
                }
                pickedMatch = match.id
                selection = []
                let event = NSApp.currentEvent?.type
                if event == .leftMouseDown || event == .leftMouseUp { open(match) }
            })
    }

    /// Goes to a person or group found, on their own page: selected there, and the search
    /// ended, which goes back to that page, where it started.
    private func open(_ match: TeamMatch) {
        pickedMatch = nil
        switch match {
        case .user(let user):
            model.selectedUserID = user.id
            model.selectedInviteID = nil
        case .invite(let invite):
            model.selectedUserID = nil
            model.selectedInviteID = invite.id
        case .group(let group):
            model.selectedGroupID = group.id
        }
        model.endSearch()
    }

    /// A folded section's heading, Ignored on Password Health or Archived in a folder. A
    /// section's own arrow shows only under the pointer; this one is always there, so the
    /// heading reads as something to open.
    private func foldedHeading(
        _ title: String, open: Bool, help: String, toggle: @escaping () -> Void
    ) -> some View {
        Button {
            withAnimation(.snappy(duration: 0.2)) { toggle() }
        } label: {
            HStack(spacing: 4) {
                Image(systemName: "chevron.right")
                    .font(.caption2.weight(.semibold))
                    .rotationEffect(.degrees(open ? 90 : 0))
                Text(title)
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .foregroundStyle(.secondary)
        .help(help)
        .accessibilityValue(open ? "Open" : "Folded")
    }

    /// On Password Health, whether you ignore every problem with this login's password.
    private func isIgnored(_ item: ItemSummary) -> Bool {
        model.health(for: item).map { $0.unignored.isEmpty } ?? false
    }

    /// Logins whose rows show they're waiting: being moved to a folder, or for a new icon.
    struct RowsBusy {
        let moving: Set<ItemSummary.ID>
        let changingIcons: Set<ItemSummary.ID>
    }

    private func rows(_ items: [ItemSummary], busy: RowsBusy) -> some View {
        ForEach(items) { item in
            // The new login's row follows what's typed into it, "New Login" until it's named.
            let new = item.id == AppModel.newLoginID
            let name = new ? (model.newLoginName.isEmpty ? "New Login" : model.newLoginName) : item.name
            // A copy's tile looks as its login's does.
            let look = new ? model.newLoginCopying ?? item : item
            HStack(spacing: 10) {
                // Grey for an archived one, as not in use, while its name stays easy to read.
                LoginTile(
                    name: name, url: new ? model.newLoginURL : item.url, size: 28,
                    muted: item.isArchived, color: look.tileColor, icon: look.tileIcon,
                    imageID: look.tileImageId, itemID: look.id)
                    .overlay(alignment: .bottomTrailing) { SignInBadge(item: look, tileSize: 28) }
                VStack(alignment: .leading, spacing: 1) {
                    HStack(alignment: .firstTextBaseline, spacing: 6) {
                        Text(name)
                            .lineLimit(1)
                        // On Password Health, what's wrong: on the name's line, as Mail puts a
                        // message's date beside its sender, so the line under it still says
                        // which login it is.
                        if section == .health, !busy.moving.contains(item.id),
                           let entry = model.health(for: item)
                        {
                            Spacer(minLength: 0)
                            // Greyed, under Ignored, with what you ignore.
                            let ignored = entry.unignored.isEmpty
                            Text(ignored
                                ? "Ignored: " + HealthWords.short(entry.ignored).lowercased()
                                : HealthWords.short(entry.unignored))
                                .font(.caption)
                                .foregroundStyle(ignored ? AnyShapeStyle(.secondary) : AnyShapeStyle(.orange))
                                .lineLimit(1)
                                .layoutPriority(1)
                                .help(HealthWords.detail(entry, ignored ? entry.ignored : entry.unignored))
                        }
                    }
                    let subtitle = subtitle(for: item)
                    if !subtitle.isEmpty {
                        Text(subtitle)
                            .font(.caption)
                            .foregroundStyle(.secondary)
                            .lineLimit(1)
                    }
                }
                // Dropped on a folder, until the server has it there; or waiting for its
                // icon to change, with several.
                if busy.moving.contains(item.id) {
                    Spacer(minLength: 0)
                    ProgressView()
                        .controlSize(.small)
                        .help("Moving\u{2026}")
                } else if busy.changingIcons.contains(item.id) {
                    Spacer(minLength: 0)
                    ProgressView()
                        .controlSize(.small)
                        .help("Changing its icon\u{2026}")
                }
            }
            .padding(.vertical, 3)
            .opacity(section == .health && isIgnored(item) ? 0.6 : 1)
            // Onto a folder in the sidebar; not the new login, which isn't saved yet.
            .modifier(DragsToFolders(model: model, item: item, enabled: !new))
        }
    }

    /// How it signs in, if not with a password, its username, and outside a folder's own
    /// list, where the login lives. On To Change, who lost access instead; on Password
    /// Health, what's wrong shows beside it.
    private func subtitle(for item: ItemSummary) -> String {
        if section == .archive || item.isArchived {
            // Why and when, rather than the username: in Archive, and folded in a folder.
            let when = item.archivedAt.map { "Archived \(date($0))" } ?? ""
            return [item.archiveReason, when].filter { !$0.isEmpty }.joined(separator: " \u{00B7} ")
        }
        if section == .toChange {
            let entries = model.toChange(for: item)
            let names = ListFormatter.localizedString(byJoining: entries.map(\.userName))
            return "\(names) lost access \(day(entries.first?.since ?? 0))"
        }
        return item.subtitle(place: folder == nil ? item.place : "")
    }

    /// What Password Health checked, when it found nothing.
    private static func checked(_ count: UInt32) -> String {
        switch count {
        case 0: "You have no logins you can change yet."
        case 1: "Checked the login you can change: its password isn't weak, reused or old."
        default:
            "Checked the \(count) logins you can change: none has a weak, reused or old "
                + "password."
        }
    }

    /// What Password Health checked, when all it found is what you ignore.
    private static func checkedIgnoring(_ count: UInt32) -> String {
        count == 1
            ? "Checked the login you can change: you ignore what's wrong with its password."
            : "Checked the \(count) logins you can change: the only problems are ones you ignore."
    }

    private var emptyNote: String {
        if case .folders(let folders) = section {
            return "The \(folders.count) folders have no logins of their own."
        }
        guard let folder else { return "You have no logins yet." }
        let holdsFolders = model.folders.contains { $0.hasPrefix(folder + FolderNode.separator) }
        return holdsFolders
            ? "\u{201C}\(folder)\u{201D} has no logins of its own, only folders."
            : "\u{201C}\(folder)\u{201D} is empty."
    }

    @ViewBuilder
    private var emptyState: some View {
        if !search.trimmed.isEmpty && model.listsOnlyArchived(section) {
            ContentUnavailableView {
                Label("Not in \(section == .archive ? "Archive" : "This Folder")", systemImage: "magnifyingglass")
            } description: {
                Text("No login archived here matches \u{201C}\(search.trimmed)\u{201D}.")
            } actions: {
                Button("Search All Logins", action: searchLogins)
            }
        } else if !search.trimmed.isEmpty {
            ContentUnavailableView.search(text: search)
        // Titles short enough for one line in the list's 260 points.
        } else if section == .toChange {
            ContentUnavailableView(
                "All clear", systemImage: "checkmark.shield",
                description: Text("When someone loses access, the passwords they could see show "
                    + "up here."))
        } else if section == .health {
            if let health = model.health {
                ContentUnavailableView(
                    "All healthy", systemImage: "checkmark.shield",
                    description: Text(health.logins.isEmpty
                        ? Self.checked(health.checked)
                        : Self.checkedIgnoring(health.checked)))
            } else {
                ProgressView("Checking passwords…")
            }
        } else if section == .sharedWithMe {
            ContentUnavailableView(
                "Nothing shared", systemImage: "shared.with.you",
                description: Text("Logins people share with you one by one show up here."))
        } else if section == .archive && !model.archivedFolders.isEmpty {
            ContentUnavailableView(
                "Only folders", systemImage: "archivebox",
                description: Text("Archive has no logins of its own, only folders: each lists "
                    + "its logins, under Archive in the sidebar."))
        } else if section == .archive {
            ContentUnavailableView(
                "Nothing archived", systemImage: "archivebox",
                description: Text("Archive a login whose account is closed or blocked to keep it "
                    + "here, as it was, out of your lists."))

        } else if model.items.isEmpty && model.folders.isEmpty && !model.hasSynced {
            // On a new Mac, until the first sync brings them.
            ProgressView("Getting your logins\u{2026}")
        } else if model.items.isEmpty && model.folders.isEmpty {
            ContentUnavailableView {
                Label("No logins yet", systemImage: "key")
            } description: {
                Text(
                    model.isOwner
                        ? "Add a login; only you can see it until you share it. For logins your "
                            + "team needs, create a folder, for example \u{201C}Production\u{201D}, "
                            + "and share it."
                        : "Logins shared with you show up here once the owner approves you. You "
                            + "can also add your own.")
            } actions: {
                Button("New Login") { model.startNewLogin(in: nil) }
                Button("New Folder…") { model.sheet = .newFolder(inside: nil) }
            }
        } else if section == .noFolder {
            // After the states for no logins at all, which say more.
            ContentUnavailableView {
                Label("No logins here", systemImage: "tray")
            } description: {
                Text("Logins you add outside folders show up here, yours alone until you share "
                    + "one.")
            } actions: {
                Button("New Login") { model.startNewLogin(in: nil) }
            }
        } else {
            ContentUnavailableView {
                Label("No logins yet", systemImage: "key")
            } description: {
                Text(emptyNote)
            } actions: {
                Button("New Login") { model.startNewLogin(in: folder) }
            }
        }
    }
}

/// As tall as a push button: each row of a login's page, viewing or editing it, with a
/// button or without, is the same height, so nothing moves when editing starts.
let loginRowHeight: CGFloat = 20

private struct LoginDetail: View {
    let model: AppModel
    let item: ItemSummary
    /// The password and notes, decrypted only once asked for.
    @State private var details: LoginDetails?
    @State private var showsPassword = false
    @State private var showsNotes = false
    /// Custom fields shown, by name.
    @State private var shownFields: Set<String> = []
    @State private var hiding: Task<Void, Never>?
    @State private var error: String?

    var body: some View {
        if model.editingItemID == item.id {
            LoginEditor(model: model, item: item)
        } else {
            viewing
        }
    }

    private var viewing: some View {
        Form {
            // What's wrong with the password, under the title, where a long login can't push
            // it out of sight; the fields under it.
            let facts = PasswordWarning.Facts(model: model, item: item)
            let ignored = model.health(for: item).flatMap { $0.ignored.isEmpty ? nil : $0 }
            if item.isArchived || facts != nil || ignored != nil {
                Section {
                    // Why it's archived, first, with Unarchive.
                    if item.isArchived {
                        ArchivedNote(model: model, item: item)
                    }
                    if let facts {
                        PasswordWarning(model: model, item: item, facts: facts, error: $error)
                    }
                    if let ignored {
                        IgnoredHealthNote(model: model, item: item, entry: ignored, error: $error)
                    }
                } header: {
                    LoginHeader(item: item)
                }
                if let note = signInNote {
                    Section { fields } footer: { FormFooter(note) }
                } else {
                    Section { fields }
                }
            } else if let note = signInNote {
                Section {
                    fields
                } header: {
                    LoginHeader(item: item)
                } footer: {
                    FormFooter(note)
                }
            } else {
                Section {
                    fields
                } header: {
                    LoginHeader(item: item)
                }
            }
            // The logins that sign in with this one, by Sign in with Google or a code or link sent
            // to its mailbox: what's behind it when it changes or someone leaves.
            let signingIn = model.signingInLogins(for: item.id)
            if !signingIn.isEmpty {
                Section {
                    ForEach(signingIn) { login in
                        SigningInRow(model: model, login: login)
                    }
                } header: {
                    Text("Used to sign in to")
                } footer: {
                    FormFooter("Logins of yours that need this one. Others may use it too.")
                }
            }
            // Shown without asking, like the name: secrets go in the notes.
            if !item.description.isEmpty {
                Section("Description") {
                    LinesRow {
                        Text(item.description)
                            .textSelection(.enabled)
                    }
                    .frame(minHeight: loginRowHeight)
                }
            }
            Section("Notes") {
                LinesRow {
                    if showsNotes {
                        let notes = details?.notes ?? ""
                        Text(notes.isEmpty ? "No notes" : notes)
                            .foregroundStyle(notes.isEmpty ? .tertiary : .primary)
                            .textSelection(.enabled)
                    } else {
                        Text("Hidden")
                            .foregroundStyle(.secondary)
                    }
                } accessory: { hovering in
                    RevealButton(what: "notes", shown: showsNotes, emphasized: hovering) {
                        await reveal(\.showsNotes)
                    }
                }
                .frame(minHeight: loginRowHeight)
            }
            RelatedSection(model: model, item: item)
            LoginPlace(item: item) { model.showFolder(of: item.id) }
            if let error {
                Text(error)
                    .foregroundStyle(.red)
            }
        }
        .formStyle(.grouped)
        .toolbar { LoginActions(model: model, item: item) }
        #if DEBUG
        .task(id: model.demoShowsNotes) {
            if model.demoShowsNotes != showsNotes { await reveal(\.showsNotes) }
        }
        #endif
        .onChange(of: item) {
            // The login may have changed; don't keep showing the old password or notes.
            details = nil
            showsPassword = false
            showsNotes = false
            shownFields = []
        }
        .onChange(of: model.localRevision) {
            details = nil
            showsPassword = false
            showsNotes = false
            shownFields = []
        }
    }

    /// What to do when the login holding its mailbox or account isn't one you can open:
    /// who can help, before you're left waiting for a code you won't see.
    private var signInNote: String? {
        guard item.signsIn, !item.signInLogin.isEmpty,
              model.item(id: item.signInLogin) == nil,
              !model.recentlyDeleted.contains(where: { $0.itemId == item.signInLogin })
        else { return nil }
        let who = item.owner.map { "\($0), who shared this login," } ?? "Whoever manages it"
        return item.signsInByEmail
            ? "The code or link goes to a mailbox whose login you can\u{2019}t open. \(who) can send it to you or share that login."
            : "It signs in with a \(item.signInName) account whose login you can\u{2019}t open. \(who) can share that login with you."
    }

    /// The login's fields: URL, username, password, one-time code and custom fields.
    private var fields: some View {
        Group {
            if !item.url.isEmpty {
                FieldRow("URL", copyHelp: "Copy URL", valueCopies: false) {
                    model.copy(item.url, as: "URL", of: item)
                } value: {
                    if let url = webURL(item.url) {
                        Link(item.url, destination: url)
                            // In the system's link colour, over the row's grey for values.
                            .foregroundStyle(Color(nsColor: .linkColor))
                            .help("Open in your browser")
                    } else {
                        Text(item.url)
                    }
                }
            }
            if item.signsIn {
                // How it signs in, in place of the username and password: the address the
                // code goes to, or the account to pick in the site's chooser.
                FieldRow(
                    item.signInLabel,
                    copyHelp: item.signsInByEmail ? "Copy address" : "Copy account",
                    copy: item.username.isEmpty ? nil : { model.copyUsername(of: item) }
                ) {
                    Text(item.username)
                }
                if !item.signInLogin.isEmpty {
                    LinkedLoginRow(model: model, item: item)
                }
            }
            if !item.username.isEmpty, !item.signsIn {
                FieldRow("Username", copyHelp: "Copy username") {
                    model.copyUsername(of: item)
                } value: {
                    Text(item.username)
                }
            }
            // Named as the login names it: "Passcode", "PIN". One that signs in another way
            // has none to show.
            if !item.signsIn {
                FieldRow(
                    item.passwordName, copyHelp: "Copy \(item.passwordWord) (cleared after 30 seconds)"
                ) {
                    Task { await model.copyPassword(of: item) }
                } value: {
                    // Some sign-ins have none: shown, it says so in grey, as an empty field's
                    // hint would, so it can't pass for the password itself.
                    if showsPassword, details?.password.isEmpty ?? false {
                        Text("No password")
                            .foregroundStyle(.tertiary)
                    } else {
                        Text(showsPassword ? details?.password ?? "" : "••••••••••••")
                            .font(.system(.body, design: .monospaced))
                    }
                } accessory: { hovering in
                    RevealButton(what: item.passwordWord, shown: showsPassword, emphasized: hovering) {
                        await reveal(\.showsPassword)
                    }
                }
            }
            if item.hasOneTimeCode {
                OneTimeCodeRow(model: model, item: item)
            }
            // Each as hidden as the password, shown and copied the same way; one shown
            // rather than hidden as the username is.
            ForEach(item.fields, id: \.self) { name in
                if let value = item.shownField(name) {
                    FieldRow(name, copyHelp: "Copy \(name)") {
                        model.copy(value, as: name, of: item)
                    } value: {
                        Text(value)
                    }
                } else {
                    hiddenField(name)
                }
            }
        }
        .frame(minHeight: loginRowHeight)
    }

    /// A custom field as hidden as the password, shown and copied the same way.
    private func hiddenField(_ name: String) -> some View {
        FieldRow(name, copyHelp: "Copy \(name) (cleared after 30 seconds)") {
            Task { await model.copyField(name, of: item) }
        } value: {
            Text(shownFields.contains(name) ? value(of: name) : "••••••••••••")
                .font(.system(.body, design: .monospaced))
        } accessory: { hovering in
            RevealButton(what: name, shown: shownFields.contains(name), emphasized: hovering) {
                await reveal(field: name)
            }
        }
    }

    /// A custom field's value, once decrypted.
    private func value(of name: String) -> String {
        details?.fields.first { $0.name == name }?.value ?? ""
    }

    /// Shows or hides a custom field, decrypting the details the first time.
    private func reveal(field name: String) async {
        if shownFields.contains(name) {
            shownFields.remove(name)
            return
        }
        do {
            if details == nil {
                details = try await model.details(of: item)
            }
            shownFields.insert(name)
            error = nil
            hideLater()
        } catch let failure {
            error = describe(failure)
        }
    }

    /// Shows or hides the password or the notes, decrypting both the first time.
    private func reveal(_ shown: ReferenceWritableKeyPath<LoginDetail, Bool>) async {
        if self[keyPath: shown] {
            self[keyPath: shown] = false
            return
        }
        do {
            if details == nil {
                details = try await model.details(of: item)
            }
            self[keyPath: shown] = true
            error = nil
            hideLater()
        } catch let failure {
            error = describe(failure)
        }
    }

    /// A password or notes shown stay up for a minute after the last one was shown, then
    /// hide, and what was decrypted for them goes.
    private func hideLater() {
        hiding?.cancel()
        hiding = Task {
            try? await Task.sleep(for: .seconds(60))
            guard !Task.isCancelled else { return }
            showsPassword = false
            showsNotes = false
            shownFields = []
            details = nil
        }
    }
}

/// Text that can run to several lines, such as notes, in a section of its own under its
/// name: it reads from the left, as notes do in Contacts, rather than hugging the right like
/// one-line values. A button for it ends the row on the right, like every other row's.
private struct LinesRow<Value: View, Accessory: View>: View {
    let value: Value
    let accessory: (Bool) -> Accessory
    @State private var hovering = false

    init(@ViewBuilder value: () -> Value, @ViewBuilder accessory: @escaping (Bool) -> Accessory) {
        self.value = value()
        self.accessory = accessory
    }

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            value
                .frame(maxWidth: .infinity, alignment: .leading)
            accessory(hovering)
        }
        .onHover { hovering = $0 }
        .animation(.easeOut(duration: 0.15), value: hovering)
    }
}

extension LinesRow where Accessory == EmptyView {
    init(@ViewBuilder value: () -> Value) {
        self.init(value: value, accessory: { _ in EmptyView() })
    }
}

/// How a login signs in, while editing it: Password, as most do, an emailed code, or an
/// account elsewhere: Google, Apple, Microsoft, GitHub, or another, named as you like.
private struct SignInPicker: View {
    @Binding var signIn: String
    let enabled: Bool
    @State private var naming = false
    @State private var name = ""

    /// The item that asks for another account's name.
    private static let other = "other:"
    /// The longest such a name may be (keystead-client's MAX_ACCOUNT_NAME).
    private static let longest = 40
    private static let accounts = signInAccounts()

    var body: some View {
        Picker("Sign in with", selection: Binding(get: { signIn }) { chosen in
            if chosen == Self.other {
                name = signIn.hasPrefix(Self.other) ? signInName(with: signIn) : ""
                naming = true
            } else {
                signIn = chosen
            }
        }) {
            Text("Password").tag("")
            Text("Code or Link by Email").tag("email")
            Divider()
            ForEach(Self.accounts, id: \.self) { account in
                Text(signInName(with: account)).tag(account)
            }
            // Another account, or one a newer app named, as this login has it.
            if !signIn.isEmpty, signIn != "email", !Self.accounts.contains(signIn) {
                Text(signInName(with: signIn)).tag(signIn)
            }
            Divider()
            Text("Other Account\u{2026}").tag(Self.other)
        }
        .pickerStyle(.menu)
        .frame(minHeight: loginRowHeight)
        .disabled(!enabled)
        .help(enabled
            ? "How you sign in to this website or service"
            : "Signing in without a password needs your server on 0.27.0 or later")
        .alert("Other Account", isPresented: $naming) {
            TextField("Name", text: $name, prompt: Text("Okta"))
            Button("Cancel", role: .cancel) {}
            Button("OK") {
                let chosen = String(name.trimmed.prefix(Self.longest))
                if !chosen.isEmpty { signIn = Self.other + chosen }
            }
        } message: {
            Text("The account this login signs in with, such as your company\u{2019}s.")
        }
    }
}

/// Which login holds the mailbox or account a login signs in with, while editing it: a short
/// pop-up of the logins that may (on a mail service's site, or on that account's own, with
/// the address or account typed above once there is one), each with its tile and address.
/// Choose Another Login… searches them all, for one it doesn't know.
private struct SignInLoginPicker: View {
    let model: AppModel
    let item: ItemSummary
    let signIn: String
    @Binding var login: String
    let candidates: [ItemSummary.ID]
    @State private var choosing = false

    /// The item that opens the sheet.
    private static let another = "choose-another"

    private var label: String {
        signIn == "email" ? "Mailbox login" : "\(signInName(with: signIn)) login"
    }

    var body: some View {
        let offered = candidates.compactMap(model.item(id:))
        // One chosen from them all shows too, after those offered.
        let chosen = !login.isEmpty && !candidates.contains(login) ? model.item(id: login) : nil
        var first = [LoginPopUp.Choice(id: "", title: "None")]
        // One it's linked to that you can't open stays, as it is.
        if !login.isEmpty, model.item(id: login) == nil {
            first.append(LoginPopUp.Choice(id: login, title: "A Login You Can\u{2019}t Open"))
        }
        let logins = (offered + [chosen].compactMap { $0 }).map(LoginPopUp.Choice.init)
        return LabeledContent(label) {
            LoginPopUp(
                sections: [first, logins, [LoginPopUp.Choice(id: Self.another, title: "Choose Another Login\u{2026}")]]
                    .filter { !$0.isEmpty },
                selected: login
            ) { picked in
                if picked == Self.another { choosing = true } else { login = picked }
            }
            .fixedSize()
        }
        .frame(minHeight: loginRowHeight)
        .help(signIn == "email"
            ? "The login of the mailbox the code or link goes to, if it\u{2019}s in Keystead"
            : "The login of the account it signs in with, if it\u{2019}s in Keystead")
        #if DEBUG
        .onChange(of: model.demoShowsLoginChooser, initial: true) {
            choosing = model.demoShowsLoginChooser
        }
        #endif
        .sheet(isPresented: $choosing) {
            LoginChooser(
                model: model,
                title: signIn == "email" ? "Choose the Mailbox\u{2019}s Login"
                    : "Choose the \(signInName(with: signIn)) Login",
                message: signIn == "email" ? "The login of the mailbox the code or link goes to."
                    : "The login of the \(signInName(with: signIn)) account it signs in with.",
                excluding: item.id
            ) { picked in login = picked }
        }
    }
}

/// A pop-up of logins, as AppKit draws one: each with its tile and, under its name, its
/// address (on macOS 14.4 and later; before, in its help tag). SwiftUI's pop-up shows
/// neither in its menu.
private struct LoginPopUp: NSViewRepresentable {
    struct Choice {
        let id: String
        let title: String
        var detail = ""
        var image: NSImage?

        init(id: String, title: String) {
            self.id = id
            self.title = title
        }

        @MainActor
        init(_ login: ItemSummary) {
            id = login.id
            title = login.name
            detail = login.username
            let renderer = ImageRenderer(content: LoginTile(login, size: 16))
            renderer.scale = NSScreen.main?.backingScaleFactor ?? 2
            image = renderer.nsImage
        }
    }

    /// The choices, with a separator between each section.
    let sections: [[Choice]]
    let selected: String
    let choose: (String) -> Void

    final class Coordinator: NSObject {
        var choose: (String) -> Void
        init(choose: @escaping (String) -> Void) { self.choose = choose }

        @objc func picked(_ sender: NSPopUpButton) {
            if let id = sender.selectedItem?.representedObject as? String { choose(id) }
        }
    }

    func makeCoordinator() -> Coordinator { Coordinator(choose: choose) }

    func makeNSView(context: Context) -> NSPopUpButton {
        let button = NSPopUpButton(frame: .zero, pullsDown: false)
        // Set before the target and action, which the cell keeps.
        button.cell = SnugPopUpCell(textCell: "", pullsDown: false)
        // As wide as its longest item, it shows the one picked beside its arrows, as SwiftUI's
        // pop-ups do, not adrift in the space a longer one would take.
        button.alignment = .right
        button.imageHugsTitle = true
        button.target = context.coordinator
        button.action = #selector(Coordinator.picked(_:))
        return button
    }

    func updateNSView(_ button: NSPopUpButton, context: Context) {
        context.coordinator.choose = choose
        let menu = NSMenu()
        for (index, section) in sections.enumerated() {
            if index > 0 { menu.addItem(.separator()) }
            for choice in section {
                let item = NSMenuItem(title: choice.title, action: nil, keyEquivalent: "")
                item.representedObject = choice.id
                item.image = choice.image
                if !choice.detail.isEmpty {
                    if #available(macOS 14.4, *) {
                        item.subtitle = choice.detail
                    } else {
                        item.toolTip = choice.detail
                    }
                }
                menu.addItem(item)
            }
        }
        button.menu = menu
        // What's linked shows, even after Choose Another Login… was picked to open the sheet.
        let shown = menu.items.firstIndex { ($0.representedObject as? String) == selected }
        button.selectItem(at: shown ?? 0)
    }
}

/// A pop-up's cell that draws what's picked as close to the arrows as SwiftUI's own pop-ups
/// do, measured on screen: AppKit's leaves 2.5 points more.
private final class SnugPopUpCell: NSPopUpButtonCell {
    override func drawingRect(forBounds rect: NSRect) -> NSRect {
        super.drawingRect(forBounds: rect).offsetBy(dx: 2.5, dy: 0)
    }
}

/// Choose Another Login…: every login you can open, searched as quick search searches, to
/// link one the pop-up doesn't offer, as Choose Application… lists them all.
private struct LoginChooser: View {
    let model: AppModel
    let title: String
    let message: String
    /// The login being edited, which can't sign in with itself.
    let excluding: ItemSummary.ID
    /// Logins already chosen, such as those already related, left out too.
    var leavingOut: Set<ItemSummary.ID> = []
    /// Logins that sign in another way are offered too: any login can be related, while
    /// a mailbox or account a login signs in with has its own password.
    var offersSignIns = false
    let choose: (ItemSummary.ID) -> Void
    @Environment(\.dismiss) private var dismiss
    @State private var query = ""
    /// The logins offered for what's typed: worked out once per keystroke, not each time
    /// the arrows pick another.
    @State private var logins: [ItemSummary] = []
    @State private var picked: ItemSummary.ID?

    /// The logins to offer, as quick search finds them for what's typed: every word, or each
    /// word's letters in order ("dreg" for Domain registrar), the best first; by name before
    /// anything is typed. Archived ones aren't, as quick search doesn't find them.
    private func offered() -> [ItemSummary] {
        let candidates = model.quickSearch(query, limit: 300).filter {
            $0.id != excluding && $0.id != AppModel.newLoginID && !leavingOut.contains($0.id)
                && (offersSignIns || !$0.signsIn)
        }
        return Array(candidates.prefix(250))
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            VStack(alignment: .leading, spacing: 4) {
                Text(title)
                    .font(.headline)
                Text(message)
                    .foregroundStyle(.secondary)
            }
            ChooserSearchField(text: $query) { step in
                // The arrows pick, as in quick search, while the field keeps the typing.
                guard !logins.isEmpty else { return }
                let index = logins.firstIndex { $0.id == picked } ?? (step > 0 ? -1 : logins.count)
                picked = logins[min(max(index + step, 0), logins.count - 1)].id
            } submit: {
                if let picked { finish(picked) }
            }
            ScrollViewReader { proxy in
                List(logins, selection: $picked) { login in
                    // The letters typed in bold, as quick search shows why a login came up.
                    let found = SearchHighlight(login, query: query)
                    HStack(spacing: 10) {
                        LoginTile(login, size: 24)
                        VStack(alignment: .leading, spacing: 1) {
                            Text(found.name)
                                .lineLimit(1)
                            Text(found.detail)
                                .font(.caption)
                                .foregroundStyle(.secondary)
                                .lineLimit(1)
                        }
                    }
                    .padding(.vertical, 2)
                }
                .listStyle(.bordered(alternatesRowBackgrounds: false))
                .contextMenu(forSelectionType: ItemSummary.ID.self) { _ in
                } primaryAction: { ids in
                    // A double-click chooses.
                    if let id = ids.first { finish(id) }
                }
                // The login the arrows pick stays in view.
                .onChange(of: picked) {
                    if let picked { proxy.scrollTo(picked) }
                }
            }
            .frame(height: 240)
            .overlay {
                if logins.isEmpty {
                    Text(query.trimmed.isEmpty ? "No logins to choose." : "No logins match.")
                        .foregroundStyle(.secondary)
                }
            }
            HStack {
                Spacer()
                Button("Cancel", role: .cancel) { dismiss() }
                    .keyboardShortcut(.cancelAction)
                Button("Choose") { if let picked { finish(picked) } }
                    .keyboardShortcut(.defaultAction)
                    .disabled(picked == nil)
            }
        }
        .padding(20)
        .frame(width: 440)
        .onChange(of: query, initial: true) {
            // The best match picked as it's typed, as in quick search, so Return chooses it.
            logins = offered()
            picked = logins.first?.id
        }
        .onChange(of: model.itemsRevision) {
            // Synced while it's open: what's picked stays picked while it's still offered.
            logins = offered()
            if !logins.contains(where: { $0.id == picked }) { picked = logins.first?.id }
        }
        #if DEBUG
        .onChange(of: [query, picked ?? ""] + logins.map(\.id), initial: true) {
            model.demoChooser = "\(logins.count) listed, first \(logins.prefix(4).map(\.name)), picked "
                + (logins.first { $0.id == picked }?.name ?? "none")
        }
        #endif
    }

    private func finish(_ id: ItemSummary.ID) {
        choose(id)
        dismiss()
    }
}

/// The standard search field, for Choose Another Login…: the arrows pick a login and Return
/// chooses it, while the field keeps the typing.
private struct ChooserSearchField: NSViewRepresentable {
    @Binding var text: String
    let move: (Int) -> Void
    let submit: () -> Void

    final class Coordinator: NSObject, NSSearchFieldDelegate {
        var parent: ChooserSearchField
        init(_ parent: ChooserSearchField) { self.parent = parent }

        func controlTextDidChange(_ notification: Notification) {
            guard let field = notification.object as? NSSearchField else { return }
            parent.text = field.stringValue
        }

        func control(_ control: NSControl, textView: NSTextView, doCommandBy selector: Selector) -> Bool {
            switch selector {
            case #selector(NSResponder.moveUp(_:)): parent.move(-1)
            case #selector(NSResponder.moveDown(_:)): parent.move(1)
            case #selector(NSResponder.insertNewline(_:)): parent.submit()
            default: return false
            }
            return true
        }
    }

    func makeCoordinator() -> Coordinator { Coordinator(self) }

    func makeNSView(context: Context) -> NSSearchField {
        let field = NSSearchField()
        field.placeholderString = "Search logins"
        field.sendsSearchStringImmediately = true
        field.delegate = context.coordinator
        // Ready to type, as the sheet opens.
        DispatchQueue.main.async { field.window?.makeFirstResponder(field) }
        return field
    }

    func updateNSView(_ field: NSSearchField, context: Context) {
        context.coordinator.parent = self
        if field.stringValue != text { field.stringValue = text }
    }
}

/// The login that holds the mailbox or account a login signs in with: a click shows it, as
/// System Settings' rows open a page. One you can't open says so.
private struct LinkedLoginRow: View {
    let model: AppModel
    let item: ItemSummary

    var body: some View {
        LabeledContent(item.signsInByEmail ? "Mailbox login" : "\(item.signInName) login") {
            if let login = model.item(id: item.signInLogin) {
                Button {
                    model.showLogin(login.id)
                } label: {
                    HStack(spacing: 6) {
                        LoginTile(login, size: 18)
                        Text(login.name)
                            .lineLimit(1)
                        Image(systemName: "chevron.right")
                            .font(.system(size: 11, weight: .semibold))
                            .foregroundStyle(.secondary)
                            .frame(width: 18)
                    }
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .help("Show \u{201C}\(login.name)\u{201D}")
            } else if model.recentlyDeleted.contains(where: { $0.itemId == item.signInLogin }) {
                Text("Deleted")
                    .foregroundStyle(.tertiary)
            } else {
                Text("Not shared with you")
                    .foregroundStyle(.tertiary)
            }
        }
        .frame(minHeight: loginRowHeight)
    }
}

/// A login that signs in with the one shown, under Used to sign in to: a click shows it.
private struct SigningInRow: View {
    let model: AppModel
    let login: ItemSummary

    var body: some View {
        Button {
            model.showLogin(login.id)
        } label: {
            HStack(spacing: 10) {
                LoginTile(login, size: 24)
                VStack(alignment: .leading, spacing: 1) {
                    Text(login.name)
                        .lineLimit(1)
                    Text(login.signsInByEmail
                        ? "Code or link sent to \(login.username.isEmpty ? "its address" : login.username)"
                        : "Sign in with \(login.signInName)")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                }
                Spacer(minLength: 0)
                Image(systemName: "chevron.right")
                    .font(.system(size: 11, weight: .semibold))
                    .foregroundStyle(.secondary)
                    .frame(width: 18)
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .help("Show \u{201C}\(login.name)\u{201D}")
    }
}

/// A related login being edited: which, by id, and its label.
struct EditedRelated: Identifiable {
    let id = UUID()
    var login: String
    var label: String

    init(login: String, label: String = "") {
        self.login = login
        self.label = label
    }

    init(_ related: RelatedLogin) {
        self.init(login: related.login, label: related.label)
    }

    /// As it's saved, its label trimmed.
    var relatedLogin: RelatedLogin { RelatedLogin(login: login, label: label.trimmed) }
}

/// The logins a login goes with, each a row that opens it, then the logins of yours that
/// link to it: what depends on it, such as the logins whose phone number is on this VoIP
/// account, to think of before closing it. Archived ones too, after the rest, as an old
/// account linked to the one that replaced it. One you can't open says so.
private struct RelatedSection: View {
    let model: AppModel
    let item: ItemSummary

    var body: some View {
        let linking = model.linkingLogins(for: item)
        if !item.related.isEmpty || !linking.isEmpty {
            Section {
                ForEach(item.related, id: \.login) { related in
                    RelatedRow(model: model, loginID: related.login, label: related.label)
                }
                ForEach(linking) { login in
                    RelatedRow(
                        model: model, loginID: login.id,
                        label: login.related.first { $0.login == item.id }?.label ?? "")
                }
            } header: {
                Text("Related")
            } footer: {
                FormFooter(item.related.isEmpty
                    ? "Logins of yours that link to this one: think of them before closing it. "
                        + "Others may link to it too."
                    : linking.isEmpty
                        ? "Logins this one goes with. A click opens one."
                        : "Logins this one goes with, then logins of yours that link to it.")
            }
        }
    }
}

/// A related login: its tile, name, label and username, which tells apart two accounts at
/// the same place, a click showing it, as System Settings' rows open a page. An archived one,
/// in grey, says so; one you can't open, shared without it, says that.
private struct RelatedRow: View {
    let model: AppModel
    let loginID: ItemSummary.ID
    let label: String

    var body: some View {
        if let login = model.item(id: loginID) {
            Button {
                model.showLogin(login.id)
            } label: {
                HStack(spacing: 10) {
                    LoginTile(login, size: 24)
                    VStack(alignment: .leading, spacing: 1) {
                        Text(login.name)
                            .lineLimit(1)
                        let detail = [label, login.username, login.isArchived ? "Archived" : ""]
                            .filter { !$0.isEmpty }
                            .joined(separator: " \u{00B7} ")
                        if !detail.isEmpty {
                            Text(detail)
                                .font(.caption)
                                .foregroundStyle(.secondary)
                                .lineLimit(1)
                        }
                    }
                    Spacer(minLength: 0)
                    Image(systemName: "chevron.right")
                        .font(.system(size: 11, weight: .semibold))
                        .foregroundStyle(.secondary)
                        .frame(width: 18)
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .help("Show \u{201C}\(login.name)\u{201D}")
        } else {
            LabeledContent(label.isEmpty ? "Related login" : label) {
                Text("Not shared with you")
                    .foregroundStyle(.secondary)
            }
            .help("Shared with you without the login it goes with")
        }
    }
}

/// What the list of logins chooses a related login for: a new row, or another login for a row.
private enum RelatedChoice: Identifiable {
    case adding
    case replacing(UUID)

    var id: String {
        switch self {
        case .adding: "adding"
        case .replacing(let row): row.uuidString
        }
    }
}

/// Related logins while editing: a row each, its label typed on the left, as a custom
/// field's name is, the login in a pop-up on the right, and remove; Add Related Login…
/// opens the list of your logins, searched, as Choose Another Login… does
/// (`RelatedChooser`). There once the login has one.
private struct RelatedEditor: View {
    let model: AppModel
    @Binding var related: [EditedRelated]
    /// The server keeps related logins.
    let enabled: Bool
    @Binding var choosing: RelatedChoice?
    var labelFocus: FocusState<EditedRelated.ID?>.Binding
    /// The end of this part, to scroll to.
    static let end = "related-end"

    var body: some View {
        Section {
            ForEach($related) { $link in
                RelatedEditorRow(model: model, link: $link, labelFocus: labelFocus) {
                    choosing = .replacing(link.id)
                } remove: {
                    related.removeAll { $0.id == link.id }
                }
                .frame(minHeight: loginRowHeight)
            }
            // Flush right, as Add Field is.
            HStack {
                Spacer()
                Button("Add Related Login\u{2026}") { choosing = .adding }
                    .disabled(!enabled || related.count >= 20)
                    .help(enabled
                        ? "Link another login this one goes with, such as the VoIP account its phone number is on"
                        : "Related logins need your server on 0.27.0 or later")
            }
            .frame(minHeight: loginRowHeight)
        } header: {
            Text("Related")
        } footer: {
            FormFooter(enabled
                ? "Say what each is to this login, such as Phone number or Recovery email."
                : "Related logins need your server on 0.27.0 or later.")
                .id(Self.end)
        }
    }
}

/// The list of your logins, searched, for a related login: a new row, or another login for
/// one there is. On the whole form, as a login's first one is asked for before Related shows.
private struct RelatedChooser: ViewModifier {
    let model: AppModel
    let item: ItemSummary
    @Binding var related: [EditedRelated]
    @Binding var choosing: RelatedChoice?
    var labelFocus: FocusState<EditedRelated.ID?>.Binding
    /// Scrolls to Related, which has a new row.
    let reveal: () -> Void
    /// The row added from the list of logins, whose label takes the keyboard once the list
    /// has gone, so what it is to this login can be typed at once.
    @State private var added: EditedRelated.ID?

    func body(content: Content) -> some View {
        content
        #if DEBUG
        .onChange(of: model.demoShowsRelatedChooser, initial: true) {
            choosing = model.demoShowsRelatedChooser ? .adding : nil
        }
        #endif
        .sheet(item: $choosing, onDismiss: {
            // Once the sheet has gone, which hands the keyboard back to what had it before.
            guard let row = added else { return }
            added = nil
            DispatchQueue.main.async {
                labelFocus.wrappedValue = row
                reveal()
            }
        }) { purpose in
            LoginChooser(
                model: model,
                title: "Choose a Related Login",
                message: "Another login this one goes with, such as the VoIP account its phone number is on.",
                excluding: item.id,
                leavingOut: Set(related.map(\.login)),
                offersSignIns: true
            ) { picked in
                switch purpose {
                case .adding:
                    let link = EditedRelated(login: picked)
                    related.append(link)
                    added = link.id
                case .replacing(let row):
                    if let index = related.firstIndex(where: { $0.id == row }) {
                        related[index].login = picked
                    }
                }
            }
        }
    }
}

/// One related login while editing.
private struct RelatedEditorRow: View {
    let model: AppModel
    @Binding var link: EditedRelated
    var labelFocus: FocusState<EditedRelated.ID?>.Binding
    let chooseAnother: () -> Void
    let remove: () -> Void

    /// The pop-up item that opens the list of logins.
    private static let another = "choose-another"

    var body: some View {
        HStack(spacing: 8) {
            TextField("Label", text: $link.label, prompt: Text("Label"))
                .labelsHidden()
                .multilineTextAlignment(.leading)
                .focused(labelFocus, equals: link.id)
            LoginPopUp(
                sections: [
                    [model.item(id: link.login).map(LoginPopUp.Choice.init)
                        ?? LoginPopUp.Choice(id: link.login, title: "A Login You Can\u{2019}t Open")],
                    [LoginPopUp.Choice(id: Self.another, title: "Choose Another Login\u{2026}")],
                ],
                selected: link.login
            ) { picked in
                if picked == Self.another { chooseAnother() } else { link.login = picked }
            }
            .fixedSize()
            Button(action: remove) {
                Image(systemName: "minus.circle")
            }
            .buttonStyle(.borderless)
            .help("Remove this related login")
        }
    }
}

/// Where a login lives and who has it, under its fields, while viewing or editing it.
private struct LoginPlace: View {
    let item: ItemSummary
    /// Goes to its folder; nil while editing, when a click would leave what's typed.
    var showFolder: (() -> Void)?

    var body: some View {
        Section {
            Group {
                // A login shared with you may sit in a folder of theirs you can't see.
                if item.folder != nil || !item.sharedWithMe {
                    LoginFolderRow(folder: item.folder, show: showFolder)
                }
                if let owner = item.owner {
                    LabeledContent("Shared by", value: owner)
                }
                if item.folder == nil && item.owner == nil && !item.sharedWithMe {
                    LabeledContent(
                        "Shared with",
                        value: item.sharedWithAll.isEmpty ? "No one yet" : sharedWith)
                } else if !item.sharedWithAll.isEmpty {
                    LabeledContent("Also shared with", value: sharedWith)
                }
                if item.role != .manage {
                    LabeledContent("Your access", value: item.role.label)
                }
            }
            .frame(minHeight: loginRowHeight)
        }
    }

    /// People by name, then groups, marked as groups.
    private var sharedWith: String {
        ListFormatter.localizedString(
            byJoining: item.sharedWith + item.sharedWithGroups.map { "\($0) (group)" })
    }
}

/// The folder a login is in, with its icon beside it, or None. A click goes there, as one on
/// a related login shows it.
private struct LoginFolderRow: View {
    let folder: String?
    let show: (() -> Void)?

    var body: some View {
        if let folder, let show {
            Button(action: show) {
                HStack(spacing: 10) {
                    Text("Folder")
                    Spacer(minLength: 0)
                    name(folder)
                    Image(systemName: "chevron.right")
                        .font(.system(size: 11, weight: .semibold))
                        .foregroundStyle(.secondary)
                        .frame(width: 18)
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .help("Show \u{201C}\(folder)\u{201D}")
        } else {
            LabeledContent("Folder") {
                if let folder {
                    name(folder)
                } else {
                    Text("None")
                }
            }
        }
    }

    private func name(_ folder: String) -> some View {
        HStack(spacing: 6) {
            Image(systemName: "folder")
                .foregroundStyle(.tint)
                .accessibilityHidden(true)
            Text(folder)
                .foregroundStyle(.secondary)
        }
    }
}

/// A login edited in place, as Passwords and Contacts edit: the detail pane's rows, in the
/// same order, become fields, with Cancel and Save beside its name. The password and notes
/// stay hidden until shown, as when viewing. Its folder and who has it stay as they are
/// (Move To… and Share… change those).
private struct LoginEditor: View {
    let model: AppModel
    let item: ItemSummary
    /// How far into its border the name field's text starts: the field reaches out that far
    /// so the name stays where the title was.
    private static let nameInset: CGFloat = 4
    @State private var name: String
    @State private var username: String
    @State private var url: String
    @State private var description: String
    /// What the login calls its password: "Password", or a name of its own.
    @State private var passwordName: String
    /// The tile's colour and icon, as the login keeps them (see `TileLook`).
    @State private var tileColor: String
    @State private var tileIcon: String
    @State private var showsTilePicker = false
    /// The server keeps them (0.26.0 and later); until it's known, as if it does.
    @State private var canTile = true
    /// Its website's icon, as the login keeps it (loaded when editing starts), and whether
    /// it was changed here: one fetched, or taken away.
    @State private var tileImage: Data?
    @State private var tileImageChanged = false
    /// The server keeps website icons (0.27.0 and later).
    @State private var canUseWebsiteIcon = true
    /// The server keeps such a name (0.25.0 and later); until it's known, as if it does.
    @State private var canNamePassword = true
    /// How it signs in: empty for its password, `email`, an account such as `google`, or
    /// `other:` and a name; and the login holding that mailbox or account, by id, or empty.
    @State private var signIn: String
    @State private var signInLogin: String
    /// The server keeps how a login signs in (0.27.0 and later).
    @State private var canSignIn = true
    /// The logins offered first for holding the mailbox or account, by id.
    @State private var signInCandidates: [ItemSummary.ID] = []
    /// Other logins it goes with, each with a label.
    @State private var related: [EditedRelated]
    /// The server keeps related logins, and fields shown rather than hidden (0.27.0 and later).
    @State private var canRelate = true
    @State private var password = ""
    @State private var notes = ""
    @State private var oneTimeCode = ""
    @State private var fields: [EditedField] = []
    /// The password, notes, one-time code setup and custom fields as they were, once
    /// decrypted; until then there's nothing to edit or save.
    @State private var original: LoginDetails?
    /// A copy's login's password, notes, one-time code setup and custom fields, as they
    /// were copied.
    @State private var copied: LoginDetails?
    @State private var showsNotes = false
    /// The description and the notes have their boxes: they say something, or a button by Add
    /// Field asked for one. A box stays once it's there, emptied or not, so nothing moves
    /// while typing; one asked for has the keyboard.
    @State private var describes: Bool
    @State private var hasNotes = false
    @State private var asked: Set<String> = []
    @State private var choosingRelated: RelatedChoice?
    @State private var saving = false
    @State private var error: String?
    /// The description or the notes has the focus: Return starts a new line there, and
    /// Save takes ⌘Return instead until it's left.
    @State private var typingLines = false
    @FocusState private var nameFocused: Bool
    @FocusState private var passwordFocused: Bool
    /// The custom field whose name has the keyboard: a new one's, once Add Field adds it.
    @FocusState private var fieldNameFocused: EditedField.ID?
    /// The related login whose label has the keyboard: a new one's, once it's chosen.
    @FocusState private var relatedFocused: EditedRelated.ID?

    init(model: AppModel, item: ItemSummary) {
        self.model = model
        self.item = item
        // A copy starts with what its login has, and its own name; `item` stays empty, so
        // it all counts as changed, and Save adds it as it is.
        let copying = item.id == AppModel.newLoginID ? model.newLoginCopying : nil
        let from = copying ?? item
        _name = State(initialValue: copying == nil ? item.name : model.newLoginName)
        _username = State(initialValue: from.username)
        _url = State(initialValue: from.url)
        _description = State(initialValue: from.description)
        _describes = State(initialValue: !from.description.isEmpty)
        _passwordName = State(initialValue: from.passwordName)
        _tileColor = State(initialValue: from.tileColor)
        _tileIcon = State(initialValue: from.tileIcon)
        _signIn = State(initialValue: from.signIn)
        _signInLogin = State(initialValue: from.signInLogin)
        _related = State(initialValue: from.related.map(EditedRelated.init))
        #if DEBUG
        _showsTilePicker = State(initialValue: model.demoShowsTilePicker)
        #endif
    }

    private var changed: Bool {
        name.trimmed != item.name || username.trimmed != item.username || url.trimmed != item.url
            || description.trimmed != item.description || passwordName != item.passwordName
            || tileColor != item.tileColor || tileIcon != item.tileIcon || tileImageChanged
            || signIn != item.signIn || signInLogin != item.signInLogin
            || related.map(\.relatedLogin) != item.related
            || password != original?.password || notes != original?.notes
            || oneTimeCode.trimmed != original?.oneTimeCode
            || fields.map(\.loginField) != original?.fields
    }

    /// A custom field with a value needs a name, said here rather than after Save.
    private var unnamedField: Bool {
        fields.contains { $0.name.trimmed.isEmpty && !$0.value.isEmpty }
    }

    /// Why Save can't be used yet, when something is missing; a login needs only a name.
    /// Not a password: some sign-ins have none, such as with an emailed code.
    private var missing: String? {
        if name.trimmed.isEmpty { return "A login needs a name." }
        if unnamedField { return "Each custom field needs a name." }
        return nil
    }

    private var canSave: Bool {
        original != nil && changed && !saving && missing == nil
    }

    /// A login being added, not saved yet: it starts empty, or as a copy, and Save adds it.
    private var isNew: Bool { item.id == AppModel.newLoginID }

    /// The login this new one copies, after Duplicate.
    private var copying: ItemSummary? { isNew ? model.newLoginCopying : nil }

    var body: some View {
        Group {
            if original != nil {
                form
            } else if let error {
                NothingSelected {
                    Label(error, systemImage: "exclamationmark.triangle.fill")
                        .foregroundStyle(.red)
                }
            } else {
                NothingSelected {
                    ProgressView()
                }
            }
        }
        // The toolbar keeps its buttons, greyed out until Cancel or Save.
        .toolbar { LoginActions(model: model, item: item) }
        .task {
            await load()
            let abilities = await model.editorAbilities()
            canNamePassword = abilities.namesPasswords
            canTile = abilities.tiles
            canUseWebsiteIcon = abilities.websiteIcons
            canSignIn = abilities.signIn
            canRelate = abilities.related
            if let copying {
                // The copy keeps the same icon: saved with it, as one chosen here is.
                if !copying.tileImageId.isEmpty, !tileImageChanged,
                   let image = await model.tileImage(of: copying.id)
                {
                    tileImage = image
                    tileImageChanged = true
                }
            } else if !item.tileImageId.isEmpty, !tileImageChanged {
                tileImage = await model.tileImage(of: item.id)
            }
        }
        // Logins that may hold the mailbox or account, for the pop-up, as it changes.
        .task(id: signIn.isEmpty ? "" : "\(signIn)\n\(username.trimmed)") {
            guard !signIn.isEmpty else { return }
            if !username.trimmed.isEmpty {
                try? await Task.sleep(for: .milliseconds(120))
                if Task.isCancelled { return }
            }
            signInCandidates = await model.signInCandidates(
                with: signIn, username: username.trimmed, itemID: item.id)
        }
        // So a click elsewhere knows whether to ask about them.
        .onChange(of: original != nil && changed, initial: true) { _, changed in
            model.editingChanged = changed
        }
        // A new login's row in the list follows its name and site.
        .onChange(of: name) { if isNew { model.newLoginName = name.trimmed } }
        .onChange(of: url) { if isNew { model.newLoginURL = url.trimmed } }
        #if DEBUG
        .onChange(of: model.demoShowsNotes, initial: true) { showsNotes = model.demoShowsNotes }
        #endif
        // Asked as a document's window asks when it closes with changes.
        .alert(
            isNew
                ? (name.trimmed.isEmpty
                    ? "Do you want to save this new login?"
                    : "Do you want to save the new login \u{201C}\(name.trimmed)\u{201D}?")
                : "Do you want to save the changes you made to \u{201C}\(item.name)\u{201D}?",
            // Each button clears it, with what to do next in hand.
            isPresented: Binding(get: { model.leaving != nil }, set: { _ in })
        ) {
            Button("Save") { Task { await saveAndLeave() } }
            Button("Don't Save") {
                let leaving = model.leaving
                model.stopEditing()
                leaving?.then()
            }
            Button("Cancel", role: .cancel) {
                let leaving = model.leaving
                model.leaving = nil
                leaving?.back()
            }
        } message: {
            Text(isNew ? "It will be lost if you don't save it." : "Your changes will be lost if you don't save them.")
        }
    }

    private var form: some View {
        ScrollViewReader { page in
            fieldsForm(page)
                .modifier(RelatedChooser(
                    model: model, item: item, related: $related, choosing: $choosingRelated,
                    labelFocus: $relatedFocused
                ) {
                    reveal(RelatedEditor.end, on: page)
                })
        }
    }

    /// What the login can have besides, flush right, as each row ends: a field, and each part
    /// it hasn't got yet, which opens below ready to type. In two rows where one is too wide,
    /// whichever way fits, no name cut off.
    private func additions(_ page: ScrollViewProxy) -> some View {
        ViewThatFits(in: .horizontal) {
            HStack(spacing: 8) {
                addField
                addDescription(page)
                addNotes(page)
                addRelated
            }
            VStack(alignment: .trailing, spacing: 8) {
                HStack(spacing: 8) {
                    addField
                    addDescription(page)
                    addNotes(page)
                }
                addRelated
            }
            VStack(alignment: .trailing, spacing: 8) {
                HStack(spacing: 8) {
                    addField
                    addDescription(page)
                }
                HStack(spacing: 8) {
                    addNotes(page)
                    addRelated
                }
            }
        }
        .labelStyle(.titleAndIcon)
        .frame(maxWidth: .infinity, alignment: .trailing)
        .padding(.vertical, 4)
    }

    /// Scrolls to the end of a part just opened, so all of it shows: a moment later, once the
    /// form has laid it out, as until then there's nowhere to scroll to.
    private func reveal(_ end: String, on page: ScrollViewProxy) {
        Task {
            try? await Task.sleep(for: .milliseconds(100))
            withAnimation(.easeOut(duration: 0.15)) { page.scrollTo(end) }
        }
    }

    private var addField: some View {
        Button("Field", systemImage: "plus") {
            let added = EditedField()
            fields.append(added)
            // Its name ready to type, once its row is there.
            DispatchQueue.main.async { fieldNameFocused = added.id }
        }
        .help("A field of its own, such as a PIN or a recovery code, hidden like the password unless unlocked")
        .accessibilityLabel("Add Field")
    }

    @ViewBuilder
    private func addDescription(_ page: ScrollViewProxy) -> some View {
        if !describes {
            Button("Description", systemImage: "plus") {
                asked.insert(DescriptionField.end)
                describes = true
                reveal(DescriptionField.end, on: page)
            }
            .help("What this login is for, shown and searched like the name")
            .accessibilityLabel("Add Description")
        }
    }

    @ViewBuilder
    private func addNotes(_ page: ScrollViewProxy) -> some View {
        if !hasNotes {
            Button("Notes", systemImage: "plus") {
                asked.insert(NotesField.end)
                // Nothing to hide yet: ready to type.
                showsNotes = true
                hasNotes = true
                reveal(NotesField.end, on: page)
            }
            .help("Notes, hidden like the password, and not searched")
            .accessibilityLabel("Add Notes")
        }
    }

    @ViewBuilder
    private var addRelated: some View {
        if related.isEmpty {
            Button("Related Login\u{2026}", systemImage: "plus") { choosingRelated = .adding }
                .disabled(!canRelate)
                .help(canRelate
                    ? "Link another login this one goes with, such as the VoIP account its phone number is on"
                    : "Related logins need your server on 0.27.0 or later")
                .accessibilityLabel("Add Related Login")
        }
    }

    private func fieldsForm(_ page: ScrollViewProxy) -> some View {
        Form {
            Section {
                Group {
                    LabeledContent("URL") {
                        TextField("URL", text: $url, prompt: Text("Optional"))
                            .labelsHidden()
                            .multilineTextAlignment(.trailing)
                    }
                    SignInPicker(signIn: $signIn, enabled: canSignIn)
                    // The address the code goes to, or the account to pick, for one that
                    // signs in another way.
                    let usernameLabel = signIn.isEmpty ? "Username"
                        : signIn == "email" ? "Code or link sent to" : "Account"
                    LabeledContent(usernameLabel) {
                        TextField(usernameLabel, text: $username, prompt: Text("Optional"))
                            .labelsHidden()
                            .multilineTextAlignment(.trailing)
                    }
                    if signIn.isEmpty {
                        LoginPasswordField(
                            title: passwordName, password: $password, focus: $passwordFocused,
                            name: $passwordName, canName: canNamePassword)
                    } else {
                        SignInLoginPicker(
                            model: model, item: item, signIn: signIn, login: $signInLogin,
                            candidates: signInCandidates)
                    }
                    OneTimeCodeField(setup: $oneTimeCode, saved: copied?.oneTimeCode ?? original?.oneTimeCode)
                    if !fields.isEmpty {
                        FieldList(
                            fields: $fields, canShow: canRelate, nameFocus: $fieldNameFocused,
                            move: { id, step in moveField(id, by: step) }
                        ) { id in
                            fields.removeAll { $0.id == id }
                        }
                    }
                    additions(page)
                }
                .frame(minHeight: loginRowHeight)
            } header: {
                HStack(spacing: 14) {
                    // A click chooses its colour and icon, as Reminders' list icon does.
                    Button {
                        showsTilePicker = true
                    } label: {
                        LoginTile(
                            name: name.trimmed.isEmpty ? (isNew ? "New Login" : item.name) : name,
                            url: url, size: 52, color: tileColor, icon: tileIcon,
                            image: tileImage.flatMap(NSImage.init(data:)))
                            .overlay(alignment: .bottomTrailing) {
                                Image(systemName: "chevron.down.circle.fill")
                                    .font(.system(size: 14))
                                    .foregroundStyle(.white, Color.accentColor)
                                    .offset(x: 4, y: 4)
                                    .opacity(canTile ? 1 : 0)
                            }
                    }
                    .buttonStyle(.plain)
                    .disabled(!canTile)
                    .help(canTile
                        ? "Choose this login\u{2019}s colour and icon"
                        : "Colours and icons need your server on 0.26.0 or later")
                    .popover(isPresented: $showsTilePicker, arrowEdge: .bottom) {
                        TilePicker(
                            model: model, name: name.trimmed.isEmpty ? item.name : name, url: url,
                            canUseWebsiteIcon: canUseWebsiteIcon, color: $tileColor, icon: $tileIcon,
                            image: Binding(get: { tileImage }) { image in
                                tileImage = image
                                tileImageChanged = true
                            })
                    }
                    VStack(alignment: .leading, spacing: 2) {
                        // Laid out as the title is while viewing, the field and buttons over
                        // it: the field's border goes around the name, and nothing else moves.
                        Text(name.isEmpty ? " " : name)
                            .font(.title2.weight(.semibold))
                            .lineLimit(1)
                            .hidden()
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .overlay {
                                // Cancel and Save with the login they're about, beside its
                                // name, as Passwords puts Save with the password it edits.
                                HStack(spacing: 8) {
                                    TextField("Name", text: $name, prompt: Text("Name"))
                                        .labelsHidden()
                                        .font(.title2.weight(.semibold))
                                        .textFieldStyle(.roundedBorder)
                                        .focused($nameFocused)
                                        .padding(.leading, -Self.nameInset)
                                    Button("Cancel") { model.stopEditing() }
                                        .keyboardShortcut(.cancelAction)
                                        .help(isNew ? "Don't add this login" : "Put everything back as it was")
                                        .fixedSize()
                                    Button("Save") { Task { await save() } }
                                        .keyboardShortcut(typingLines ? .saveWhileTypingLines : .defaultAction)
                                        .buttonStyle(.borderedProminent)
                                        .disabled(!canSave)
                                }
                            }
                        Text(url.trimmed.isEmpty ? item.place : host(url.trimmed))
                            .font(.subheadline)
                            .foregroundStyle(.secondary)
                            .lineLimit(1)
                    }
                }
                .textCase(nil)
                .padding(.bottom, 10)
            } footer: {
                if let footnote {
                    FormFooter(footnote, color: missing != nil || error != nil ? .orange : nil)
                }
            }
            if describes {
                DescriptionField(
                    description: $description, typing: $typingLines,
                    takesKeyboard: asked.contains(DescriptionField.end))
            }
            if hasNotes {
                NotesField(
                    notes: $notes, typing: $typingLines, shown: $showsNotes,
                    takesKeyboard: asked.contains(NotesField.end))
            }
            if !related.isEmpty {
                RelatedEditor(
                    model: model, related: $related, enabled: canRelate, choosing: $choosingRelated,
                    labelFocus: $relatedFocused)
            }
            LoginPlace(item: item)
        }
        .formStyle(.grouped)
        .disabled(saving)
    }

    /// What to know while editing: what went wrong, what's missing for Save, or the website
    /// for a new password.
    private var footnote: String? {
        if let error { return error }
        // A new login says what's missing once something's typed, not while it's empty.
        if let missing, !isNew || changed { return missing }
        if !isNew, let original, password != original.password {
            return "Change it on the website or service too, if you haven't already."
        }
        return nil
    }

    /// Moves a custom field up (-1) or down (1), as ⌥⌘↑ and ⌥⌘↓ do in its name; its name
    /// keeps the keyboard.
    private func moveField(_ id: EditedField.ID, by step: Int) {
        guard let from = fields.firstIndex(where: { $0.id == id }), fields.indices.contains(from + step)
        else { return }
        withAnimation(.easeOut(duration: 0.15)) {
            fields.move(fromOffsets: IndexSet(integer: from), toOffset: step > 0 ? from + 2 : from - 1)
        }
    }

    private func load() async {
        do {
            let empty = LoginDetails(password: "", notes: "", oneTimeCode: "", fields: [])
            if let copying { copied = try await model.details(of: copying) }
            let details = isNew ? copied ?? empty : try await model.details(of: item)
            password = details.password
            notes = details.notes
            oneTimeCode = details.oneTimeCode
            fields = details.fields.map(EditedField.init)
            // A new login's changes are all it has, a copy's too.
            original = isNew ? empty : details
            hasNotes = !notes.isEmpty
            // Once the fields are there.
            DispatchQueue.main.async {
                if model.editingPassword { passwordFocused = true } else { nameFocused = true }
            }
        } catch let failure {
            error = describe(failure)
        }
    }

    /// Saves, then goes where the click that asked was going; if it can't be saved, the
    /// editor stays, saying why, and what was clicked is unselected again.
    private func saveAndLeave() async {
        let leaving = model.leaving
        model.leaving = nil
        if canSave, await save() {
            leaving?.then()
        } else {
            leaving?.back()
        }
    }

    /// Whether it's saved: false, with why, if it couldn't be.
    @discardableResult
    private func save() async -> Bool {
        saving = true
        defer { saving = false }
        let edited = LoginFields(
            name: name.trimmed, username: username.trimmed, url: url.trimmed,
            password: password, notes: notes, oneTimeCode: oneTimeCode.trimmed,
            fields: fields.map(\.loginField), description: description.trimmed,
            passwordLabel: passwordName == "Password" ? "" : passwordName,
            tileColor: tileColor, tileIcon: tileIcon,
            // Only what changed here: the icon the login keeps stays otherwise, loaded or not.
            tileImage: tileImageChanged ? (tileImage ?? Data()) : nil,
            // With a way to sign in, the password and its name are left out.
            signIn: signIn, signInLogin: signIn.isEmpty ? "" : signInLogin,
            related: related.map(\.relatedLogin))
        do {
            // Added where it was started, then shown, selected, in the list.
            if isNew {
                let id = try await model.addLogin(folder: item.folder, edited)
                model.stopEditing()
                model.selectedItemIDs = [id]
                return true
            }
            let conflict = try await model.update(item, edited)
            // Someone else changed it first: theirs shows, with why, and nothing was saved.
            if let conflict { model.say(conflict) }
            model.stopEditing()
            return true
        } catch let failure {
            error = describe(failure)
            return false
        }
    }
}

/// The pane shown with several logins selected: how many, then Share, Move To, Archive
/// (Unarchive when they're all archived), the Icon pull-down (as the Icon submenu) and
/// Delete; a picture dragged onto it goes on all of them. While their icons change, how far
/// it's got, with Stop.
private struct SeveralSelected: View {
    let model: AppModel
    let logins: [ItemSummary]
    @State private var dropTargeted = false

    private var dropping: Bool {
        #if DEBUG
        if model.demoShowsDropTarget { return true }
        #endif
        return dropTargeted && logins.contains(where: model.canPutPicture)
    }

    var body: some View {
        NothingSelected {
            ContentUnavailableView {
                Label("\(logins.count) Logins Selected", systemImage: "key.horizontal")
            } description: {
                if let change = model.iconChange {
                    Text("\(Self.doing(change.kind))\u{2026} \(change.done) of \(change.total)")
                } else if dropping {
                    let taking = logins.filter(model.canPutPicture).count
                    Text(taking == logins.count
                        ? "Drop the picture to use it for all \(taking)."
                        : "Drop the picture to use it for the \(taking) you can change.")
                } else {
                    Text("Pick one to see it, or change them all at once.")
                }
            } actions: {
                if let change = model.iconChange {
                    VStack(spacing: 12) {
                        ProgressView(value: Double(change.done), total: Double(max(change.total, 1)))
                            .frame(width: 220)
                        Button(change.stopping ? "Stopping\u{2026}" : "Stop") {
                            model.stopChangingIcons()
                        }
                        .disabled(change.stopping)
                        .fixedSize()
                    }
                } else if !dropping {
                    // One column, each as wide as the widest, in the Login menu's order. A row
                    // doesn't fit the pane when the window is at its narrowest.
                    VStack(spacing: 10) {
                        shareButton
                        moveButton
                        archiveButton
                        iconMenu
                        deleteButton
                    }
                    .fixedSize()
                }
            }
        }
        .overlay {
            if dropping {
                RoundedRectangle(cornerRadius: 12)
                    .strokeBorder(Color.accentColor, style: StrokeStyle(lineWidth: 3, dash: [8, 5]))
                    .background(Color.accentColor.opacity(0.08), in: RoundedRectangle(cornerRadius: 12))
                    .padding(14)
                    .allowsHitTesting(false)
            }
        }
        .onDrop(of: [.image, .fileURL], isTargeted: $dropTargeted) { providers in
            guard model.iconChange == nil, logins.contains(where: model.canPutPicture) else { return false }
            return PictureDrops.load(providers) { picture in model.usePicture(picture, on: logins) }
        }
    }

    private var editing: Bool { model.editingItemID != nil }

    /// They're all archived, so Archive is Unarchive, as in the toolbar.
    private var unarchives: Bool { !logins.isEmpty && logins.allSatisfy(\.isArchived) }

    private var iconMenu: some View {
        IconPullDown(entries: IconMenuItems.entries(model: model, logins: logins))
            .frame(maxWidth: .infinity)
            .disabled(!logins.contains(where: model.canPutPicture))
    }

    private var shareButton: some View {
        Button("Share\u{2026}") { model.sheet = .shareLogins(logins) }
            .frame(maxWidth: .infinity)
            .help("Share these logins with someone or a group")
            .disabled(editing || !logins.contains { $0.role == .manage })
    }

    private var moveButton: some View {
        Button("Move To\u{2026}") { model.askWhereToMove(logins) }
            .frame(maxWidth: .infinity)
            .help("Move these logins to another folder")
            .disabled(editing || !logins.contains(where: model.canMove))
    }

    private var archiveButton: some View {
        Button(unarchives ? "Unarchive" : "Archive\u{2026}") {
            if unarchives {
                Task { await model.unarchive(logins) }
            } else {
                model.sheet = .archiveLogins(logins)
            }
        }
        .frame(maxWidth: .infinity)
        .help(unarchives
            ? "Bring these logins back into use"
            : "Archive these logins: their accounts are no longer in use")
        .disabled(editing || (unarchives
            ? !logins.contains { $0.role != .view }
            : !logins.contains { $0.role != .view && !$0.isArchived }))
    }

    private var deleteButton: some View {
        Button(AppModel.deleteLoginsTitle(logins)) {
            model.sheet = .deleteLogins(logins)
        }
        .frame(maxWidth: .infinity)
        .disabled(logins.allSatisfy { $0.role == .view })
    }

    private static func doing(_ kind: AppModel.IconChange.Kind) -> String {
        switch kind {
        case .websiteIcons: "Getting site icons"
        case .picture: "Putting the picture on them"
        case .reset: "Resetting icons"
        }
    }
}

/// One of the Icon submenu's items.
struct IconMenuEntry {
    let title: String
    let help: String?
    let enabled: Bool
    let action: () -> Void
}

/// The Icon submenu's items, in the Login menu, the right-click menu and the pane shown with
/// several selected (as AppKit menu items there): for one login or all those selected.
struct IconMenuItems: View {
    let model: AppModel
    let logins: [ItemSummary]

    /// The items, in order; nil is the line between them.
    @MainActor
    static func entries(model: AppModel, logins: [ItemSummary]) -> [IconMenuEntry?] {
        [
            IconMenuEntry(
                title: logins.count > 1 ? "Use Site Icons" : "Use Site Icon",
                help: AppModel.useSiteIconsHelp,
                enabled: logins.contains(where: model.canUseWebsiteIcon),
                action: { model.useWebsiteIcons(logins) }),
            // Always there: it says so if nothing copied is a picture, as the menu bar's menus
            // aren't asked again when the clipboard changes.
            IconMenuEntry(
                title: "Paste Image",
                help: logins.count > 1
                    ? "Puts the picture you copied on each of their tiles"
                    : "Puts the picture you copied on its tile",
                enabled: logins.contains(where: model.canPutPicture),
                action: { model.pasteImage(on: logins) }),
            nil,
            IconMenuEntry(
                title: logins.count > 1 ? "Reset Icons" : "Reset Icon",
                help: nil,
                enabled: logins.contains(where: model.canResetIcon),
                action: { model.resetIcons(logins) }),
        ]
    }

    var body: some View {
        ForEach(Array(Self.entries(model: model, logins: logins).enumerated()), id: \.offset) { _, entry in
            if let entry {
                if let help = entry.help {
                    Button(entry.title, action: entry.action)
                        .disabled(!entry.enabled)
                        .help(help)
                } else {
                    Button(entry.title, action: entry.action)
                        .disabled(!entry.enabled)
                }
            } else {
                Divider()
            }
        }
    }
}

/// The Icon pull-down in the pane shown with several selected. AppKit's pull-down, as
/// SwiftUI's Menu is, but with its title centred on the bezel, as the push buttons above and
/// below it centre theirs; SwiftUI's always puts it at the left.
private struct IconPullDown: NSViewRepresentable {
    let entries: [IconMenuEntry?]

    final class Coordinator: NSObject {
        var actions: [() -> Void] = []

        @objc func picked(_ item: NSMenuItem) {
            if actions.indices.contains(item.tag) { actions[item.tag]() }
        }
    }

    func makeCoordinator() -> Coordinator { Coordinator() }

    func makeNSView(context: Context) -> NSPopUpButton {
        let button = NSPopUpButton(frame: .zero, pullsDown: true)
        button.cell = CentredPullDownCell(textCell: "", pullsDown: true)
        button.alignment = .center
        // As wide as the column, as the buttons are.
        button.setContentHuggingPriority(.defaultLow, for: .horizontal)
        return button
    }

    func updateNSView(_ button: NSPopUpButton, context: Context) {
        let coordinator = context.coordinator
        let menu = NSMenu()
        menu.autoenablesItems = false
        // A pull-down shows its first item as its title.
        menu.addItem(withTitle: "Icon", action: nil, keyEquivalent: "")
        coordinator.actions = []
        for entry in entries {
            guard let entry else {
                menu.addItem(.separator())
                continue
            }
            let item = NSMenuItem(title: entry.title, action: #selector(Coordinator.picked(_:)), keyEquivalent: "")
            item.target = coordinator
            item.tag = coordinator.actions.count
            item.isEnabled = entry.enabled
            item.toolTip = entry.help
            coordinator.actions.append(entry.action)
            menu.addItem(item)
        }
        button.menu = menu
        button.isEnabled = context.environment.isEnabled
    }
}

/// A pull-down's cell with its title centred on the whole bezel rather than at its left.
private final class CentredPullDownCell: NSPopUpButtonCell {
    override func titleRect(forBounds rect: NSRect) -> NSRect {
        let base = super.titleRect(forBounds: rect)
        let width = min(attributedTitle.size().width + 2, rect.width)
        // The bezel's middle, not the frame's: AppKit leaves 3 points of frame on its left
        // and 4 on its right.
        let insets = controlView?.alignmentRectInsets ?? NSEdgeInsets()
        let middle = rect.minX + insets.left + (rect.width - insets.left - insets.right) / 2
        let centred = NSRect(x: middle - width / 2, y: base.minY, width: width, height: base.height)
        // On whole pixels, not whole points: the pull-down may sit on a half point.
        return controlView?.backingAlignedRect(centred, options: .alignAllEdgesNearest) ?? centred
    }
}

/// What can be done with logins: the Login menu's items, and the same ones, in the same
/// order and greyed out the same way, in a login's right-click menu. Each item is for one
/// login, except Share, Move To, Archive, Icon and Delete, which take several.
struct LoginMenuItems: View {
    let model: AppModel
    /// The one login selected or clicked, or several.
    let logins: [ItemSummary]
    /// In the menu bar, with the items' keyboard shortcuts, which a right-click menu
    /// leaves out, as Finder's does.
    var inMenuBar = false

    private var item: ItemSummary? { logins.count == 1 ? logins[0] : nil }
    private var editing: Bool { model.editingItemID != nil }

    private func shortcut(_ key: KeyEquivalent, _ modifiers: EventModifiers = .command) -> KeyboardShortcut? {
        inMenuBar ? KeyboardShortcut(key, modifiers: modifiers) : nil
    }

    var body: some View {
        // Copy Password can't show ⌘C: the Edit menu's Copy has it.
        Button("Copy \(item?.passwordName ?? "Password")") {
            if let item { Task { await model.copyPassword(of: item) } }
        }
        // One that signs in another way has none.
        .disabled(item == nil || item?.signsIn == true)
        Button("Copy Username") {
            if let item { model.copyUsername(of: item) }
        }
        .keyboardShortcut(shortcut("c", [.command, .shift]))
        .disabled(item?.username.isEmpty ?? true)
        Button("Copy One-Time Code") {
            if let item { Task { await model.copyOneTimeCode(of: item) } }
        }
        .keyboardShortcut(shortcut("c", [.command, .option]))
        .disabled(!(item?.hasOneTimeCode ?? false))
        Button("Copy URL") {
            if let item { model.copyURL(of: item) }
        }
        .keyboardShortcut(shortcut("u", [.command, .shift]))
        .disabled(item?.url.isEmpty ?? true)
        Divider()
        Button("Edit") {
            if let item { model.startEditing(item) }
        }
        .keyboardShortcut(shortcut("e"))
        .disabled(item == nil || item?.role == .view || editing)
        // As Finder's: a copy to change and save, even of one you can only view, whose
        // password you can copy anyway.
        Button("Duplicate") {
            if let item { model.duplicate(item) }
        }
        .keyboardShortcut(shortcut("d"))
        .disabled(item == nil || editing)
        Button(item?.role == .manage || item == nil ? "Share\u{2026}" : "Access\u{2026}") {
            if let item {
                model.sheet = .shareLogin(item)
            } else if logins.count > 1 {
                model.sheet = .shareLogins(logins)
            }
        }
        .disabled(item == nil && (logins.count < 2 || editing || !logins.contains { $0.role == .manage }))
        Button("History\u{2026}") {
            if let item { model.sheet = .history(item) }
        }
        .keyboardShortcut(shortcut("y"))
        .disabled(item == nil || item?.role == .view)
        Button("Move To\u{2026}") { model.askWhereToMove(logins) }
            .disabled(!logins.contains(where: model.canMove) || editing)
        // Unarchive for archived ones, Archive… for the rest, as Mail's Archive is.
        if !logins.isEmpty, logins.allSatisfy(\.isArchived) {
            Button("Unarchive") { Task { await model.unarchive(logins) } }
                .disabled(!logins.contains { $0.role != .view } || editing)
        } else {
            Button("Archive\u{2026}") { model.sheet = .archiveLogins(logins) }
                .disabled(!logins.contains { $0.role != .view && !$0.isArchived } || editing)
        }
        // As Mail's Flag submenu: for one login or all those selected.
        Menu("Icon") { IconMenuItems(model: model, logins: logins) }
            .disabled(editing || model.iconChange != nil || !logins.contains(where: model.canPutPicture))
        Divider()
        if logins.count > 1 {
            Button(AppModel.deleteLoginsTitle(logins), role: .destructive) {
                model.sheet = .deleteLogins(logins)
            }
            .disabled(logins.allSatisfy { $0.role == .view })
        } else {
            Button("Delete\u{2026}", role: .destructive) {
                if let item { model.sheet = .deleteLogin(item) }
            }
            .disabled(item == nil || item?.role == .view)
        }
    }
}

/// A login's buttons in the toolbar, each one click away as Mail's are: Edit, Share (or
/// Access), Move To, Archive and Delete, then More, as Finder's Action button, with
/// Duplicate, History and Icon. With no login selected, or while one is edited in place,
/// they're there all the same, greyed out, so the toolbar keeps one layout and the list's
/// New Login button stays put. With several selected, Move To, Archive, Delete and Icon
/// take them all.
private struct LoginActions: ToolbarContent {
    let model: AppModel
    let item: ItemSummary?

    /// Shares it, rather than only seeing who can open it. With none selected, Share.
    private var manages: Bool { (item?.role ?? .manage) == .manage }
    private var editing: Bool { model.editingItemID != nil }
    private var canEdit: Bool { !editing && (item.map { $0.role != .view } ?? false) }
    /// Logins selected together, which Delete takes.
    private var several: [ItemSummary] {
        item == nil && model.selectedItems.count > 1 ? model.selectedItems : []
    }
    /// The one login or the several the toolbar acts on.
    private var chosen: [ItemSummary] { item.map { [$0] } ?? several }
    /// They're all archived, so the Archive button is Unarchive.
    private var unarchives: Bool { !chosen.isEmpty && chosen.allSatisfy(\.isArchived) }

    var body: some ToolbarContent {
        ToolbarItemGroup(placement: .primaryAction) {
            Button {
                if let item { model.startEditing(item) }
            } label: {
                Label("Edit", systemImage: "pencil")
            }
            .help("Edit this login")
            .disabled(!canEdit)
            Button {
                if let item {
                    model.sheet = .shareLogin(item)
                } else if !several.isEmpty {
                    model.sheet = .shareLogins(several)
                }
            } label: {
                Label(
                    manages ? "Share" : "Access",
                    systemImage: manages ? "person.crop.circle.badge.plus" : "person.2")
            }
            .help(!several.isEmpty ? "Share these logins"
                : manages ? "Share this login" : "Who can open this login")
            .disabled(editing || (item == nil && !several.contains { $0.role == .manage }))
            Button {
                model.askWhereToMove(item.map { [$0] } ?? several)
            } label: {
                Label("Move To\u{2026}", systemImage: "folder")
            }
            .help(several.isEmpty ? "Move this login to another folder" : "Move these logins to another folder")
            .disabled(editing || !(item.map(model.canMove) ?? several.contains(where: model.canMove)))
            // As Mail's toolbar has Archive; for archived logins, Unarchive.
            Button {
                if unarchives {
                    Task { await model.unarchive(chosen) }
                } else if !chosen.isEmpty {
                    model.sheet = .archiveLogins(chosen)
                }
            } label: {
                Label(
                    unarchives ? "Unarchive" : "Archive\u{2026}",
                    systemImage: unarchives ? "tray.and.arrow.up" : "archivebox")
            }
            .help(unarchives
                ? (chosen.count > 1 ? "Bring these logins back into use" : "Bring this login back into use")
                : (chosen.count > 1 ? "Archive these logins: their accounts are no longer in use"
                    : "Archive this login: its account is no longer in use"))
            .disabled(editing || (unarchives
                ? !chosen.contains { $0.role != .view }
                : !chosen.contains { $0.role != .view && !$0.isArchived }))
            Button {
                if let item {
                    model.sheet = .deleteLogin(item)
                } else if !several.isEmpty {
                    model.sheet = .deleteLogins(several)
                }
            } label: {
                Label("Delete\u{2026}", systemImage: "trash")
            }
            .help(several.isEmpty ? "Delete this login" : "Delete these logins")
            .disabled(editing || (item.map { $0.role == .view }
                ?? (several.isEmpty || several.allSatisfy { $0.role == .view })))
            // As Finder's Action button: what's needed less often, in one menu, so the search
            // field keeps its room beside the toolbar's buttons.
            Menu {
                Button("Duplicate") {
                    if let item { model.duplicate(item) }
                }
                .disabled(item == nil)
                Button("History\u{2026}") {
                    if let item { model.sheet = .history(item) }
                }
                .disabled(!canEdit)
                Menu("Icon") { IconMenuItems(model: model, logins: chosen) }
                    .disabled(model.iconChange != nil || !chosen.contains(where: model.canPutPicture))
            } label: {
                Label("More", systemImage: "ellipsis.circle")
            }
            .help(several.isEmpty ? "Duplicate this login, see its history or change its icon" : "These logins' icons")
            .disabled(editing || chosen.isEmpty)
        }
    }
}

/// A login's tile, name, and website or where it lives, above its fields.
private struct LoginHeader: View {
    let item: ItemSummary

    var body: some View {
        PageHeader(title: item.name, subtitle: item.url.isEmpty ? item.place : host(item.url)) {
            // Marked as in the list, for one that signs in without a password.
            LoginTile(item, size: 52)
                .overlay(alignment: .bottomTrailing) { SignInBadge(item: item, tileSize: 52) }
        }
    }
}

/// Why a login is archived, under its title: its account is no longer in use, and it's kept
/// as it was. Unarchive brings it back into use, for anyone who can edit it.
private struct ArchivedNote: View {
    let model: AppModel
    let item: ItemSummary

    var body: some View {
        HStack(alignment: .top, spacing: 8) {
            Image(systemName: "archivebox.fill")
                .foregroundStyle(.secondary)
            VStack(alignment: .leading, spacing: 2) {
                Text(item.archiveReason.isEmpty ? "Archived" : "Archived: \(item.archiveReason)")
                    .fontWeight(.semibold)
                Text((item.archivedAt.map { "Archived \(day($0)). " } ?? "")
                    + "It stays here, as it was, for everyone who has it.")
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
            Spacer(minLength: 8)
            if item.role != .view {
                Button("Unarchive") { Task { await model.unarchive([item]) } }
                    .help("Bring it back into use, in its folder, for everyone who has it")
            }
        }
    }
}

/// What's wrong with a login's password, under its title, wherever it's opened: people who
/// lost access may still know it (To Change), and it's weak, reused or old (Password
/// Health), each login sharing it a link to that login. Change Password edits it in place,
/// ready to type or generate a new one; Keep It takes it off To Change; Ignore stops Password
/// Health warning about what it says now, on each of your Macs.
private struct PasswordWarning: View {
    /// What there is to say about a login's password, if anything.
    struct Facts {
        let exposures: [ToChange]
        /// What Password Health found, if there's anything you don't ignore.
        let health: HealthLogin?
        /// That, without what you ignore.
        let problems: [HealthProblem]

        @MainActor
        init?(model: AppModel, item: ItemSummary) {
            exposures = model.toChange(for: item)
            let entry = model.health(for: item)
            problems = entry?.unignored ?? []
            health = problems.isEmpty ? nil : entry
            if exposures.isEmpty && health == nil { return nil }
        }
    }

    let model: AppModel
    let item: ItemSummary
    let facts: Facts
    @Binding var error: String?

    var body: some View {
        HStack(alignment: .top, spacing: 8) {
            Image(systemName: "exclamationmark.triangle.fill")
                .foregroundStyle(.orange)
            VStack(alignment: .leading, spacing: 4) {
                Text(title)
                    .fontWeight(.medium)
                    .fixedSize(horizontal: false, vertical: true)
                Text(details)
                    .font(.callout)
                    .fixedSize(horizontal: false, vertical: true)
                    .environment(\.openURL, OpenURLAction { url in
                        guard url.scheme == Self.linkScheme, let id = url.host() else { return .discarded }
                        model.showLogin(id)
                        return .handled
                    })
            }
            Spacer(minLength: 8)
            VStack(alignment: .trailing, spacing: 6) {
                Button("Change Password") { model.startEditing(item, password: true) }
                if !facts.exposures.isEmpty {
                    Button("Keep It") {
                        Task {
                            do {
                                try await model.dismissToChange(of: item)
                            } catch let failure {
                                error = describe(failure)
                            }
                        }
                    }
                    .help("Take it off To Change without changing the password")
                }
                if facts.health != nil {
                    Button("Ignore") {
                        Task {
                            do {
                                try await model.ignoreHealth(of: item)
                            } catch let failure {
                                error = describe(failure)
                            }
                        }
                    }
                    .help("Stop warning that this \(item.passwordWord) is "
                        + "\(HealthWords.adjectives(facts.problems)), on each of your Macs")
                }
            }
        }
    }

    /// Links to other logins in the details; never opened outside the app.
    private static let linkScheme = "keystead-login"

    private var title: String {
        if !facts.exposures.isEmpty {
            let names = ListFormatter.localizedString(byJoining: facts.exposures.map(\.userName))
            return "\(names) may still know this \(item.passwordWord)"
        }
        return "This \(item.passwordWord) is " + HealthWords.adjectives(facts.problems)
    }

    private var details: AttributedString {
        var sentences: [AttributedString] = []
        if let first = facts.exposures.first {
            let names = ListFormatter.localizedString(byJoining: facts.exposures.map(\.userName))
            sentences.append(AttributedString("\(names) could see it until losing access \(day(first.since))."))
        }
        if let health = facts.health {
            if !facts.exposures.isEmpty {
                sentences.append(AttributedString("It's also \(HealthWords.adjectives(facts.problems))."))
            }
            if facts.problems.contains(.reused) {
                var same = AttributedString("Same password as ")
                let links = zip(health.reusedWith, health.reusedIds).map { label, id in
                    var link = AttributedString(label)
                    link.link = URL(string: "\(Self.linkScheme)://\(id)")
                    return link
                }
                for (index, link) in links.enumerated() {
                    if index > 0 {
                        same += AttributedString(index == links.count - 1 ? " and " : ", ")
                    }
                    same += link
                }
                same += AttributedString(".")
                sentences.append(same)
            }
            if facts.problems.contains(.old), let since = health.oldSince {
                sentences.append(AttributedString("Set \(day(since))."))
            }
        }
        sentences.append(AttributedString("Change it at the website, then save it here."))
        var text = AttributedString()
        for (index, sentence) in sentences.enumerated() {
            if index > 0 { text += AttributedString(" ") }
            text += sentence
        }
        return text
    }
}

/// The grey note on a login's page while you ignore what Password Health found wrong with
/// its password, with Stop Ignoring to see it again.
private struct IgnoredHealthNote: View {
    let model: AppModel
    let item: ItemSummary
    let entry: HealthLogin
    @Binding var error: String?

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            Text(note)
                .font(.callout)
                .foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 8)
            Button("Stop Ignoring") {
                Task {
                    do {
                        try await model.stopIgnoringHealth(of: item)
                    } catch let failure {
                        error = describe(failure)
                    }
                }
            }
            .help("Warn about this password in Password Health again")
        }
    }

    private var note: String {
        "You\u{2019}re ignoring that this \(item.passwordWord) is \(HealthWords.adjectives(entry.ignored))."
            + (model.health?.ignoredOnlyHere == true
                ? " Only on this Mac until your server is on 0.24.0." : "")
    }
}

/// How Password Health's findings read: in a list row's few words, and in sentences.
enum HealthWords {
    /// "weak, reused and over a year old"
    static func adjectives(_ problems: [HealthProblem]) -> String {
        ListFormatter.localizedString(byJoining: problems.map {
            switch $0 {
            case .weak: "weak"
            case .reused: "reused"
            case .old: "over a year old"
            }
        })
    }

    /// "Weak, reused, old", beside a row's usual line.
    static func short(_ problems: [HealthProblem]) -> String {
        let words = problems.map {
            switch $0 {
            case .weak: "weak"
            case .reused: "reused"
            case .old: "old"
            }
        }.joined(separator: ", ")
        return words.prefix(1).uppercased() + words.dropFirst()
    }

    /// The row's tooltip, for some of what was found: "Easy to guess. Same as GitHub (Work)
    /// and Mail. Set on Mar 3, 2025."
    static func detail(_ entry: HealthLogin, _ problems: [HealthProblem]) -> String {
        var sentences: [String] = []
        if problems.contains(.weak) { sentences.append("Easy to guess.") }
        if problems.contains(.reused) {
            sentences.append("Same as \(ListFormatter.localizedString(byJoining: entry.reusedWith)).")
        }
        if problems.contains(.old), let since = entry.oldSince { sentences.append("Set \(day(since)).") }
        return sentences.joined(separator: " ")
    }
}

/// One field of a login: its label and value and a button that copies it, which turns into
/// a check mark for a moment. Clicking the value copies it too, unless it's a link.
/// `accessory` adds a button of its own (showing the field) between them, told when the
/// pointer is over the row so it can stand out with the copy button. Each row ends flush
/// right with whatever buttons it has.
private struct FieldRow<Value: View, Accessory: View>: View {
    let label: String
    let copyHelp: String
    let valueCopies: Bool
    let copy: (() -> Void)?
    let value: Value
    let accessory: (Bool) -> Accessory

    @State private var hovering = false
    @State private var copied = false

    init(
        _ label: String, copyHelp: String = "Copy", valueCopies: Bool = true,
        copy: (() -> Void)?, @ViewBuilder value: () -> Value,
        @ViewBuilder accessory: @escaping (Bool) -> Accessory
    ) {
        self.label = label
        self.copyHelp = copyHelp
        self.valueCopies = valueCopies
        self.copy = copy
        self.value = value()
        self.accessory = accessory
    }

    var body: some View {
        // Side by side always: a long label ends in … and gives way, as Finder's names do,
        // whole in its help tag, where a form's own labelled row would put the value under it.
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            Text(label)
                .lineLimit(1)
                .truncationMode(.tail)
                .frame(minWidth: 60, alignment: .leading)
                .help(label)
            Spacer(minLength: 4)
            HStack(spacing: 8) {
                if let copy, valueCopies {
                    Button {
                        copied(copy)
                    } label: {
                        shownValue
                    }
                    .buttonStyle(.plain)
                    .help(copyHelp)
                } else {
                    shownValue
                }
                accessory(hovering)
                if let copy {
                    Button {
                        copied(copy)
                    } label: {
                        FieldIcon(copied ? "checkmark" : "doc.on.doc", emphasized: hovering || copied)
                    }
                    .buttonStyle(.borderless)
                    .help(copyHelp)
                }
            }
            .layoutPriority(1)
        }
        .onHover { hovering = $0 }
        .animation(.easeOut(duration: 0.15), value: hovering)
    }

    /// The value as a form's labelled row shows it: in grey, lines read from the right.
    private var shownValue: some View {
        value
            .foregroundStyle(.secondary)
            .multilineTextAlignment(.trailing)
    }

    private func copied(_ copy: () -> Void) {
        copy()
        copied = true
        Task {
            try? await Task.sleep(for: .seconds(1.5))
            copied = false
        }
    }
}

extension FieldRow where Accessory == EmptyView {
    init(
        _ label: String, copyHelp: String = "Copy", valueCopies: Bool = true,
        copy: (() -> Void)?, @ViewBuilder value: () -> Value
    ) {
        self.init(
            label, copyHelp: copyHelp, valueCopies: valueCopies, copy: copy, value: value,
            accessory: { _ in EmptyView() })
    }
}

/// Shows or hides a field.
struct RevealButton: View {
    let what: String
    let shown: Bool
    /// Drawn in full, as while the pointer is over its row, rather than quietly.
    var emphasized = false
    let toggle: () async -> Void

    var body: some View {
        Button {
            Task { await toggle() }
        } label: {
            FieldIcon(shown ? "eye.slash" : "eye", emphasized: emphasized || shown)
        }
        .buttonStyle(.borderless)
        .help(shown ? "Hide \(what)" : "Show \(what)")
    }
}

/// A field button's symbol: always there so it's clear what can be copied or shown, quiet
/// until it matters, and as wide whichever symbol it shows so the value beside it stays put.
private struct FieldIcon: View {
    let name: String
    let emphasized: Bool

    init(_ name: String, emphasized: Bool) {
        self.name = name
        self.emphasized = emphasized
    }

    var body: some View {
        Image(systemName: name)
            .contentTransition(.symbolEffect(.replace))
            .foregroundStyle(emphasized ? AnyShapeStyle(.primary) : AnyShapeStyle(.secondary))
            .frame(width: 18)
    }
}

/// A login's current one-time code and the seconds it has left, fetched again as each one
/// runs out.
private struct OneTimeCodeRow: View {
    let model: AppModel
    let item: ItemSummary
    @State private var code: OneTimeCode?
    @State private var expires = Date.distantPast
    @State private var error: String?

    var body: some View {
        FieldRow(
            "One-time code", copyHelp: "Copy one-time code (cleared after 30 seconds)",
            copy: code == nil ? nil : { Task { await model.copyOneTimeCode(of: item) } }
        ) {
            HStack(spacing: 8) {
                if let code {
                    Text(grouped(code.code))
                        .monospacedDigit()
                    TimelineView(.periodic(from: .now, by: 1)) { context in
                        let left = max(0, Int(expires.timeIntervalSince(context.date).rounded(.up)))
                        Text("\(left)s")
                            .monospacedDigit()
                            .foregroundStyle(left <= 5 ? AnyShapeStyle(.orange) : AnyShapeStyle(.secondary))
                            .help("Seconds until the next code")
                    }
                } else if let error {
                    Text(error)
                        .foregroundStyle(.red)
                } else {
                    ProgressView()
                        .controlSize(.small)
                }
            }
        }
        .task(id: "\(item.id)-\(model.localRevision)") {
            while !Task.isCancelled {
                do {
                    guard let next = try await model.oneTimeCode(of: item) else { return }
                    code = next
                    error = nil
                    expires = Date().addingTimeInterval(TimeInterval(next.remaining))
                    try await Task.sleep(for: .seconds(Double(next.remaining)))
                } catch is CancellationError {
                    return
                } catch let failure {
                    error = describe(failure)
                    return
                }
            }
        }
    }

    /// "492 039", "4920 3912": easier to read and type.
    private func grouped(_ code: String) -> String {
        let middle = code.index(code.startIndex, offsetBy: code.count / 2)
        return "\(code[..<middle]) \(code[middle...])"
    }
}

// MARK: - Recently deleted

private struct DeletedList: View {
    let model: AppModel
    @Binding var search: String
    /// One, or several to recover or delete at once (⌘-click, ⇧-click or ⌘A).
    @Binding var selection: Set<DeletedLogin.ID>
    /// Takes what's typed to All Logins, as nothing here has it.
    let searchLogins: () -> Void

    private var shown: [DeletedLogin] {
        model.recentlyDeleted.filter {
            matches(search, $0.name, $0.username, $0.folder ?? "", $0.deletedBy)
        }
    }

    var body: some View {
        List(shown, selection: $selection) { login in
            HStack(spacing: 10) {
                LoginTile(name: login.name, url: "", size: 28, muted: true)
                VStack(alignment: .leading, spacing: 1) {
                    Text(login.name)
                        .lineLimit(1)
                    Text(["Deleted by \(login.deletedBy) \(day(login.deletedAt))", login.folder ?? ""]
                        .filter { !$0.isEmpty }
                        .joined(separator: " · "))
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                }
            }
            .padding(.vertical, 3)
        }
        .contextMenu(forSelectionType: DeletedLogin.ID.self) { ids in
            let chosen = model.recentlyDeleted.filter { ids.contains($0.id) }
            if chosen.isEmpty {
                // Below the last one: what the toolbar has for them all.
                Button("Delete All\u{2026}") { model.purgeAsked = model.recentlyDeleted }
                    .disabled(model.jobProgress != nil || model.recentlyDeleted.isEmpty)
            } else {
                Button(chosen.count == 1 ? "Recover" : "Recover \(chosen.count) Logins") {
                    Task { await model.recover(chosen) }
                }
                Button(chosen.count == 1 ? "Delete\u{2026}" : "Delete \(chosen.count) Logins\u{2026}") {
                    model.purgeAsked = chosen
                }
            }
        }
        .overlay {
            if !search.trimmed.isEmpty && shown.isEmpty {
                ContentUnavailableView {
                    Label("Not in Recently Deleted", systemImage: "magnifyingglass")
                } description: {
                    Text("Nothing deleted in the last 30 days matches \u{201C}\(search.trimmed)\u{201D}.")
                } actions: {
                    Button("Search All Logins", action: searchLogins)
                }
            } else if model.recentlyDeleted.isEmpty {
                if model.keepsDeleted == false {
                    ContentUnavailableView(
                        "Server too old", systemImage: "trash",
                        description: Text("Your server keeps no deleted logins. Once it's on "
                            + "0.9.0 or later, logins deleted from then on stay here for 30 "
                            + "days, ready to bring back."))
                } else {
                    ContentUnavailableView(
                        "Nothing deleted", systemImage: "trash",
                        description: Text("Logins deleted in the last 30 days show up here, "
                            + "ready to bring back."))
                }
            }
        }
        .navigationTitle("Recently Deleted")
        .navigationSubtitle(countText(
            shown.count, one: "deleted login", many: "deleted logins",
            searching: !search.trimmed.isEmpty))
        .toolbar {
            ToolbarItem {
                Button {
                    model.purgeAsked = model.recentlyDeleted
                } label: {
                    Label("Delete All\u{2026}", systemImage: "xmark.bin")
                }
                .help("Delete everything here for good now")
                .disabled(model.jobProgress != nil || model.recentlyDeleted.isEmpty)
            }
        }
        // One question for deleting any of them for good: all, those selected, or one.
        .confirmationDialog(
            purgeQuestion,
            isPresented: Binding(
                get: { model.purgeAsked != nil }, set: { if !$0 { model.purgeAsked = nil } })
        ) {
            let asked = model.purgeAsked ?? []
            Button(asked.count == 1 ? "Delete for Good" : "Delete \(asked.count) for Good",
                   role: .destructive) {
                Task { await model.purge(asked) }
            }
        } message: {
            Text((model.purgeAsked?.count ?? 0) == 1
                ? "It can't be recovered afterwards, by you or anyone it was shared with."
                : "They can't be recovered afterwards, by you or anyone they were shared with.")
        }
    }

    private var purgeQuestion: String {
        let asked = model.purgeAsked ?? []
        if asked.count == 1 { return "Delete \u{201C}\(asked[0].name)\u{201D} for good?" }
        return asked.count == model.recentlyDeleted.count
            ? "Delete all \(asked.count) logins for good?"
            : "Delete \(asked.count) logins for good?"
    }
}

/// The selected deleted logins' buttons in the toolbar: Recover, a counter-clockwise arrow
/// rather than an undo arrow, and Delete. With none selected they're there all the same,
/// greyed out, so the toolbar keeps one layout.
private struct DeletedActions: ToolbarContent {
    let model: AppModel
    let logins: [DeletedLogin]

    var body: some ToolbarContent {
        ToolbarItemGroup(placement: .primaryAction) {
            let one = logins.count == 1
            Button {
                Task { await model.recover(logins) }
            } label: {
                Label("Recover", systemImage: "arrow.counterclockwise")
            }
            .help(one ? "Recover it for everyone who had it" : "Recover them for everyone who had them")
            .disabled(logins.isEmpty || model.jobProgress != nil)
            Button {
                model.purgeAsked = logins
            } label: {
                Label("Delete\u{2026}", systemImage: "trash")
            }
            .help(one ? "Delete it for good now" : "Delete them for good now")
            .disabled(logins.isEmpty || model.jobProgress != nil)
        }
    }
}

/// A deleted login: what it was, who deleted it, and recovering it or deleting it for good.
private struct DeletedDetail: View {
    let model: AppModel
    let login: DeletedLogin

    var body: some View {
        Form {
            Section {
                if !login.username.isEmpty {
                    LabeledContent("Username", value: login.username)
                }
                LabeledContent("Folder", value: login.folder ?? "None")
                LabeledContent("Kept until", value: String(day(login.keptUntil).dropFirst(3)))
            } header: {
                PageHeader(
                    title: login.name,
                    subtitle: "Deleted by \(login.deletedBy) \(day(login.deletedAt))"
                ) {
                    LoginTile(name: login.name, url: "", size: 52, muted: true)
                }
            } footer: {
                Text("Recovering it gives it to everyone who had it before it was deleted, as it "
                    + "was then. After the date above it's gone for good.")
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .multilineTextAlignment(.leading)
            }
        }
        .formStyle(.grouped)
        .toolbar { DeletedActions(model: model, logins: [login]) }
    }
}

// MARK: - People

/// A row under People: someone on the team, or an invite nobody has used yet.
private enum PeopleSelection: Hashable {
    case user(User.ID)
    case invite(PendingInvitation.ID)
}

private struct PeopleList: View {
    let model: AppModel

    private var selection: Binding<PeopleSelection?> {
        Binding(
            get: {
                model.selectedUserID.map(PeopleSelection.user)
                    ?? model.selectedInviteID.map(PeopleSelection.invite)
            },
            set: { row in
                switch row {
                case .user(let id):
                    model.selectedUserID = id
                    model.selectedInviteID = nil
                case .invite(let id):
                    model.selectedUserID = nil
                    model.selectedInviteID = id
                case nil:
                    model.selectedUserID = nil
                    model.selectedInviteID = nil
                }
            })
    }

    var body: some View {
        ScrollViewReader { page in
            List(selection: selection) {
                ForEach(model.users) { user in
                    PersonRow(model: model, user: user)
                        .tag(PeopleSelection.user(user.id))
                }
                ForEach(model.invites) { invite in
                    InviteRow(invite: invite)
                        .tag(PeopleSelection.invite(invite.id))
                }
            }
            // Someone found by a search shows, however far down the list they are.
            .onAppear {
                DispatchQueue.main.async {
                    if let id = model.selectedUserID {
                        page.scrollTo(id)
                    } else if let id = model.selectedInviteID {
                        page.scrollTo(id)
                    }
                }
            }
        }
        // Over the list, like an empty login list's: a bottom inset with wrapping text
        // breaks the split view's layout, blanking the sidebar too.
        .overlay {
            if model.isOwner && model.users.count <= 1 && model.invites.isEmpty {
                ContentUnavailableView {
                    Label("Just you so far", systemImage: "person.circle")
                } description: {
                    Text("Invite your team; they'll show up here once they've joined.")
                } actions: {
                    Button("Invite Someone…") { model.sheet = .invite }
                }
            }
        }
        .navigationTitle("People")
        .toolbar {
            ToolbarItem {
                Button {
                    model.sheet = .invite
                } label: {
                    Label("Invite", systemImage: "person.badge.plus")
                }
                .help(model.isOwner ? "Invite someone to your team" : "Only the owner invites people")
                .disabled(!model.isOwner)
            }
        }
    }
}

/// Someone on the team in a list: People's, or a search's.
private struct PersonRow: View {
    let model: AppModel
    let user: User

    var body: some View {
        HStack(spacing: 10) {
            Avatar(user, size: 28)
                .opacity(user.removed ? 0.5 : 1)
            VStack(alignment: .leading, spacing: 1) {
                Text(user.userId == model.identity?.userId ? "\(user.name) (you)" : user.name)
                    .lineLimit(1)
                Text(status(of: user))
                    .font(.caption)
                    .foregroundStyle(user.approved ? AnyShapeStyle(.secondary) : AnyShapeStyle(.orange))
            }
        }
        .padding(.vertical, 3)
    }
}

/// An invite nobody has used yet, in the same lists.
private struct InviteRow: View {
    let invite: PendingInvitation

    var body: some View {
        HStack(spacing: 10) {
            Avatar(name: invite.name, size: 28)
                .opacity(0.5)
            VStack(alignment: .leading, spacing: 1) {
                Text(invite.name)
                    .lineLimit(1)
                Text("Invited · hasn't joined yet")
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }
        }
        .padding(.vertical, 3)
    }
}

/// A person, an invite or a group that a search started on their page found, above the logins.
private enum TeamMatch: Identifiable {
    case user(User)
    case invite(PendingInvitation)
    case group(GroupSummary)

    /// Never a login's, which it's selected beside.
    var id: String {
        switch self {
        case .user(let user): "person \(user.id)"
        case .invite(let invite): "invite \(invite.id)"
        case .group(let group): "group \(group.id)"
        }
    }
}

private struct TeamMatchRow: View {
    let model: AppModel
    let match: TeamMatch

    var body: some View {
        switch match {
        case .user(let user): PersonRow(model: model, user: user)
        case .invite(let invite): InviteRow(invite: invite)
        case .group(let group): GroupRow(group: group)
        }
    }
}

/// Who or which groups a search finds, if it started in People or Groups.
@MainActor
private func teamMatches(_ search: String, on page: AppModel.Section?, model: AppModel) -> [TeamMatch] {
    guard !search.trimmed.isEmpty else { return [] }
    switch page {
    case .people:
        return model.users.filter { finds(search, name: $0.name, status: status(of: $0)) }.map(TeamMatch.user)
            + model.invites.filter { finds(search, name: $0.name, status: "Invited") }.map(TeamMatch.invite)
    case .groups:
        return model.groups.filter { matches(search, $0.name) }.map(TeamMatch.group)
    default:
        return []
    }
}

/// Whether a search finds someone: each word in their name, or a whole word of their status.
/// Part of one won't do: "app", for a login, would find everyone who's approved.
private func finds(_ search: String, name: String, status: String) -> Bool {
    let said = status.split(separator: " ")
    return search.split(whereSeparator: \.isWhitespace).allSatisfy { word in
        name.localizedStandardContains(word)
            || said.contains { $0.compare(word, options: [.caseInsensitive, .diacriticInsensitive]) == .orderedSame }
    }
}

/// A person's buttons in the toolbar: Approve, Share a Folder and More. Always there,
/// greyed out where they don't apply or with nobody selected, like a login's and a group's.
private struct PersonActions: ToolbarContent {
    let model: AppModel
    let user: User?

    private var isMe: Bool { user != nil && user?.userId == model.identity?.userId }
    /// Approved and still on the team.
    private var active: Bool { user.map { $0.approved && !$0.removed } ?? false }
    /// Joined, and waiting for the owner to check their fingerprint.
    private var canApprove: Bool { model.isOwner && (user.map { !$0.approved && !$0.removed } ?? false) }
    private var canShare: Bool {
        active && !isMe && model.folders.contains { model.manages(folder: $0) }
    }
    /// Helping someone recover and removing them are the owner's to do, for anyone else.
    private var canManage: Bool { model.isOwner && active && !(user?.isOwner ?? true) }

    var body: some ToolbarContent {
        ToolbarItemGroup(placement: .primaryAction) {
            Button {
                if let user { model.sheet = .approve(user) }
            } label: {
                Label("Approve", systemImage: "checkmark.seal")
            }
            .help(canApprove
                ? "Approve \(user?.name ?? "them") once they've read out their fingerprint"
                : "Approve someone waiting to join; only the owner can")
            .disabled(!canApprove)
            Button {
                if let user { model.sheet = .share(folder: nil, user: user) }
            } label: {
                Label("Share a Folder", systemImage: "folder.badge.plus")
            }
            .help(user.map { "Share a folder with \($0.name)" } ?? "Share a folder with someone")
            .disabled(!canShare)
            Menu {
                if let user {
                    Button(user.kitChange ? "Approve New Kit…"
                        : user.recovering ? "Continue Recovery…" : "Help Recover…") {
                        model.sheet = .helpRecover(user)
                    }
                    Divider()
                    Button("Remove from Team…", role: .destructive) {
                        model.sheet = .removeUser(user)
                    }
                }
            } label: {
                Label("More", systemImage: "ellipsis.circle")
            }
            .help("Help Recover and Remove from Team")
            .disabled(!canManage)
        }
    }
}

/// An invite nobody has used yet: when it stops working, and the button to revoke it.
private struct InviteDetail: View {
    let model: AppModel
    let invite: PendingInvitation
    @State private var confirming = false
    @State private var problem: String?

    var body: some View {
        Form {
            Section {
                LabeledContent("Invited", value: date(invite.createdAt))
                LabeledContent("Works until", value: date(invite.expiresAt))
                ActionRow(title: "Stop this invite working", button: "Revoke Invite…", role: .destructive) {
                    confirming = true
                }
                if let problem {
                    Text(problem)
                        .foregroundStyle(.red)
                        .fixedSize(horizontal: false, vertical: true)
                }
            } header: {
                PageHeader(title: invite.name, subtitle: "Invited · hasn't joined yet") {
                    Avatar(name: invite.name, size: 52)
                        .opacity(0.5)
                }
            } footer: {
                Text("\(invite.name) joins by pasting the invite you sent into Keystead. Keystead "
                    + "doesn't keep the invite itself: if it's lost or went to the wrong person, "
                    + "revoke it and invite them again.")
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .multilineTextAlignment(.leading)
            }
        }
        .formStyle(.grouped)
        .toolbar { PersonActions(model: model, user: nil) }
        .confirmationDialog("Revoke the invite for \(invite.name)?", isPresented: $confirming) {
            Button("Revoke Invite", role: .destructive) {
                Task {
                    do {
                        try await model.revokeInvite(invite)
                    } catch {
                        problem = describe(error)
                    }
                }
            }
        } message: {
            Text("The invite you sent stops working at once. You can invite them again at any time.")
        }
    }
}

private struct PersonDetail: View {
    let model: AppModel
    let user: User
    @State private var problem: String?

    private var isMe: Bool { user.userId == model.identity?.userId }

    /// Turns escrow on or off from the toggle, saying why if it can't.
    private func escrow(_ identity: Identity) -> Binding<Bool> {
        Binding(
            get: { identity.escrow },
            set: { on in
                Task {
                    do {
                        try await model.setEscrow(on)
                        problem = nil
                    } catch {
                        problem = describe(error)
                    }
                }
            })
    }

    /// Whether the owner's team takes devices without a security chip, saying why if it can't
    /// be changed.
    private func takesSoftwareDevices(_ allowed: Bool) -> Binding<Bool> {
        Binding(
            get: { allowed },
            set: { on in
                Task {
                    do {
                        try await model.takeSoftwareDevices(on)
                        problem = nil
                    } catch {
                        problem = describe(error)
                    }
                }
            })
    }

    private var header: some View {
        PageHeader(title: user.name, subtitle: isMe ? "You · \(status(of: user))" : status(of: user)) {
            // Yours opens the picture popover, to change it.
            if isMe {
                MyPicture(model: model, size: 52)
            } else {
                Avatar(user, size: 52)
            }
        }
    }

    var body: some View {
        Form {
            if isMe, let identity = model.identity {
                Section {
                    LabeledContent("Fingerprint") {
                        Text(identity.fingerprint)
                            .font(.system(.body, design: .monospaced))
                            .textSelection(.enabled)
                    }
                    ActionRow(title: "Recovery Kit", button: "Show…") {
                        model.sheet = .recoveryKit(afterSetup: false)
                    }
                    if user.approved {
                        if let change = model.kitChange, change.here {
                            ActionRow(title: "New Recovery Kit", button: "Show…") {
                                model.sheet = .newRecoveryKit
                            }
                        } else if model.kitChange == nil {
                            ActionRow(title: "Change Recovery Kit", button: "Change…") {
                                model.sheet = .changeKit
                            }
                        }
                    }
                } header: {
                    header
                } footer: {
                    Text(user.approved
                        ? "If this Mac is lost, broken or wiped, your Recovery Kit brings your "
                            + "account back on a new one. If someone may have seen it, change it: "
                            + "the old one stops working."
                        : "The owner's Keystead approves you the next time it syncs, if you "
                            + "joined with an invite from Keystead 0.18.0 or later. If not, read "
                            + "them your fingerprint, in person or on a call.")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .multilineTextAlignment(.leading)
                }
                if identity.recovering {
                    Section {
                        Label("The owner has started a recovery for your account.",
                              systemImage: "exclamationmark.triangle.fill")
                            .foregroundStyle(.orange)
                        ActionRow(
                            title: "If you didn't ask for one, cancel it.",
                            button: "Cancel Recovery", role: .destructive
                        ) {
                            Task {
                                do {
                                    try await model.cancelRecovery(for: identity.userId)
                                } catch {
                                    problem = describe(error)
                                }
                            }
                        }
                    }
                }
                if !identity.isOwner {
                    Section {
                        Toggle("Let the owner recover my own logins and folders", isOn: escrow(identity))
                        if let problem {
                            Text(problem)
                                .foregroundStyle(.red)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                    } header: {
                        Text("If you lose everything")
                    } footer: {
                        Text("If you lose every device and your Recovery Kit, the owner can help "
                            + "you back in, and what's shared with you comes back. With this on, "
                            + "your own logins and the folders only you are in come back too, but "
                            + "the owner can open them at any time.")
                            .font(.caption)
                            .foregroundStyle(.secondary)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .multilineTextAlignment(.leading)
                    }
                }
                Section("Devices") {
                    if let problem = model.devicesProblem {
                        Text("Couldn't load your devices: \(problem).")
                            .foregroundStyle(.secondary)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    ForEach(model.devices, id: \.deviceId) { device in
                        DeviceRow(model: model, device: device)
                    }
                    Button("Add a Device…") { model.sheet = .addDevice }
                        .help("Use your account on another Mac or computer too")
                }
                // Fetched here, where they're shown, rather than on every sync; and again once a
                // change of the kit is done, which signs the other devices out, or ended, as the
                // one it was started on may be gone.
                .task(id: [model.kitChanged, model.kitChangeEnded != nil]) { await model.reloadDevices() }
                if let software = model.softwareDevices {
                    Section {
                        Toggle("Let your team use PCs without a security chip (TPM)",
                               isOn: takesSoftwareDevices(software.allowed))
                        if let problem {
                            Text(problem)
                                .foregroundStyle(.red)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                    } footer: {
                        Text("Only a long Keystead password protects the keys on such a PC, and "
                            + "someone with a copy of its disk could try passwords as long as they "
                            + "like. Turning it off keeps the PCs already added.")
                            .font(.caption)
                            .foregroundStyle(.secondary)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .multilineTextAlignment(.leading)
                    }
                }
            } else if !user.approved {
                Section {
                    if model.isOwner && user.inviteMismatch {
                        Label("The keys on the server for \(user.name) don't match the invite you "
                            + "sent them. The server may have swapped them.",
                              systemImage: "exclamationmark.triangle.fill")
                            .foregroundStyle(.orange)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    if model.isOwner {
                        ActionRow(title: "Their fingerprint", button: "Approve…") {
                            model.sheet = .approve(user)
                        }
                    } else {
                        Text("Waiting for the owner to approve them.")
                            .foregroundStyle(.secondary)
                    }
                } header: {
                    header
                } footer: {
                    if model.isOwner {
                        Text((user.inviteMismatch
                            ? "Approve \(user.name) only if the fingerprint they read out matches. "
                            : "\(user.name) has joined. ")
                            + "Ask them to read out the fingerprint their Keystead shows, in person "
                            + "or on a call, to prove the keys on the server are really theirs.")
                            .font(.caption)
                            .foregroundStyle(.secondary)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .multilineTextAlignment(.leading)
                    }
                }
            } else if user.removed {
                Section {
                    Text("Their devices no longer work, and nobody can share with them.")
                        .foregroundStyle(.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                } header: {
                    header
                }
                PasswordsToChange(model: model, user: user)
            } else {
                Section {
                } header: {
                    header
                }
                PasswordsToChange(model: model, user: user)
                if model.softwareDevices?.people.contains(user.userId) == true {
                    Section {
                        Label("Uses a PC without a security chip (TPM)", systemImage: "cpu")
                    } footer: {
                        Text("Only a Keystead password protects the keys on it. Your own page here "
                            + "says whether your team can add more.")
                            .font(.caption)
                            .foregroundStyle(.secondary)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .multilineTextAlignment(.leading)
                    }
                }
                if model.isOwner && !user.isOwner {
                    Section {
                        if user.recovering && user.kitChange {
                            ActionRow(title: "Their new Recovery Kit waits for you", button: "Approve…") {
                                model.sheet = .helpRecover(user)
                            }
                        } else if user.recovering {
                            ActionRow(title: "A recovery is waiting for you", button: "Continue…") {
                                model.sheet = .helpRecover(user)
                            }
                        } else {
                            LabeledContent("Escrow", value: user.escrow ? "On" : "Off")
                        }
                    } header: {
                        Text(user.kitChange
                            ? "\(user.name) is changing their Recovery Kit"
                            : "If \(user.name) loses everything")
                    } footer: {
                        Text(user.kitChange
                            ? "Approve it once they read you the fingerprint their device shows for "
                                + "it. Their other devices are signed out then."
                            : user.escrow
                            ? "With new keys, what's shared with them comes back, and their own "
                                + "logins and folders too: they keep them in escrow with you."
                            : "With new keys, what's shared with them comes back. Their own "
                                + "logins and the folders only they're in don't: escrow is off.")
                            .font(.caption)
                            .foregroundStyle(.secondary)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .multilineTextAlignment(.leading)
                    }
                }
            }
        }
        .formStyle(.grouped)
        .task(id: user.userId) { await model.reloadSoftwareDevices() }
        .toolbar { PersonActions(model: model, user: user) }
    }
}

/// The passwords someone could see before losing access that you can change, if any.
private struct PasswordsToChange: View {
    let model: AppModel
    let user: User
    @State private var confirming = false
    @State private var error: String?

    var body: some View {
        let entries = model.toChange.filter { $0.userId == user.userId }
        if !entries.isEmpty {
            Section {
                LabeledContent(entries.count == 1 ? "1 password to change" : "\(entries.count) passwords to change") {
                    HStack {
                        Button("Keep All…") { confirming = true }
                        Button("Show") { model.section = .toChange }
                    }
                }
                if let error {
                    Text(error)
                        .foregroundStyle(.red)
                }
            } footer: {
                Text("\(user.name) could see them until losing access \(day(entries[0].since)).")
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .multilineTextAlignment(.leading)
            }
            .confirmationDialog(
                "Keep every password \(user.name) could see?", isPresented: $confirming
            ) {
                Button("Keep All") {
                    Task {
                        do {
                            try await model.dismissAllToChange(for: user.userId)
                        } catch let failure {
                            error = describe(failure)
                        }
                    }
                }
            } message: {
                Text("They come off To Change without new passwords. Do this when \(user.name) "
                    + "only moved to another team; after someone leaves, change them instead.")
            }
        }
    }
}

// MARK: - Groups

private struct GroupList: View {
    let model: AppModel
    @Binding var selection: GroupSummary.ID?

    var body: some View {
        ScrollViewReader { page in
            List(selection: $selection) {
                ForEach(model.groups) { GroupRow(group: $0) }
            }
            // One found by a search shows, as in People.
            .onAppear {
                DispatchQueue.main.async {
                    if let selection { page.scrollTo(selection) }
                }
            }
        }
        // Over the list, as in People.
        .overlay {
            if model.groups.isEmpty {
                ContentUnavailableView {
                    Label("No groups yet", systemImage: "person.2.circle")
                } description: {
                    Text(model.isOwner
                        ? "Make a group for a team or a role, like Engineering or Support, then "
                            + "share folders and logins with everyone in it at once. People added "
                            + "to the group later get them too."
                        : "The owner makes them.")
                } actions: {
                    if model.isOwner {
                        Button("New Group…") { model.sheet = .newGroup }
                    }
                }
            }
        }
        .navigationTitle("Groups")
        .toolbar {
            ToolbarItem {
                Button {
                    model.sheet = .newGroup
                } label: {
                    Label("New Group", systemImage: "plus")
                }
                .help(model.isOwner ? "Make a group" : "Only the owner makes groups")
                .disabled(!model.isOwner)
            }
        }
    }
}

/// A group in a list: Groups', or a search's.
private struct GroupRow: View {
    let group: GroupSummary

    var body: some View {
        HStack(spacing: 10) {
            GroupTile(size: 28)
            VStack(alignment: .leading, spacing: 1) {
                Text(group.name)
                    .lineLimit(1)
                Text(summary)
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
            }
        }
        .padding(.vertical, 3)
    }

    private var summary: String {
        let count = group.members.count == 1 ? "1 person" : "\(group.members.count) people"
        if group.members.contains(where: { $0.isMe && $0.isManager }) {
            return "\(count) · you manage it"
        }
        return group.isMember ? "\(count) · you're in it" : count
    }
}

/// A group's buttons in the toolbar: Add Person, Share a Folder and More. They're always
/// there, greyed out where they don't apply or with no group selected, so the toolbar keeps
/// one layout and the list's New Group button stays put.
private struct GroupActions: ToolbarContent {
    let model: AppModel
    let group: GroupSummary?
    var busy = false
    var leave: () -> Void = {}
    var delete: () -> Void = {}

    var body: some ToolbarContent {
        ToolbarItemGroup(placement: .primaryAction) {
            if busy {
                ProgressView().controlSize(.small)
            }
            Button {
                if let group { model.sheet = .addToGroup(group) }
            } label: {
                Label("Add Person", systemImage: "person.badge.plus")
            }
            .help(addHelp)
            .disabled(!(group?.canAdd ?? false))
            Button {
                if let group { model.sheet = .shareWithGroup(group) }
            } label: {
                Label("Share a Folder", systemImage: "folder.badge.plus")
            }
            .help(group.map { "Share a folder with everyone in \($0.name)" } ?? "Share a folder with a group")
            .disabled(group == nil || !model.folders.contains { model.manages(folder: $0) })
            Menu {
                if let group {
                    if group.canManage {
                        Button("Rename…") { model.sheet = .renameGroup(group) }
                    }
                    if group.isMember {
                        Button("Leave…", action: leave)
                    }
                    if group.canManage {
                        Divider()
                        Button("Delete Group…", role: .destructive, action: delete)
                    }
                }
            } label: {
                Label("More", systemImage: "ellipsis.circle")
            }
            .help("Rename, Leave and Delete")
            .disabled(!(group.map { $0.canManage || $0.isMember } ?? false))
        }
    }

    /// Adding someone hands them the group's key, so only a manager in the group can.
    private var addHelp: String {
        guard let group else { return "Add someone to a group" }
        return group.canAdd
            ? "Add someone to \(group.name)"
            : "Only someone in \(group.name) who manages it can add people"
    }
}

private struct GroupDetail: View {
    let model: AppModel
    let group: GroupSummary
    @State private var leaving = false
    @State private var deleting = false
    @State private var busy = false
    @State private var error: String?

    private var memberCount: String {
        let count = group.members.count == 1 ? "1 person" : "\(group.members.count) people"
        if group.members.contains(where: { $0.isMe && $0.isManager }) { return "\(count) · you manage it" }
        return group.isMember ? "\(count) · you're in it" : count
    }

    var body: some View {
        Form {
            Section {
                ForEach(group.members) { member in
                    HStack(spacing: 10) {
                        Avatar(
                            name: member.name, size: 24, avatarID: model.avatarID(of: member.userId),
                            userID: member.userId)
                        Text(member.isMe ? "\(member.name) (you)" : member.name)
                        if member.isManager {
                            Text("Manager")
                                .font(.caption)
                                .foregroundStyle(.secondary)
                        }
                        Spacer()
                        if group.canManage {
                            Menu {
                                Button(member.isManager ? "Stop Managing the Group" : "Make Manager") {
                                    run { try await model.setManager(member, of: group, to: !member.isManager) }
                                }
                                if !member.isMe {
                                    Button("Remove from Group") {
                                        run { try await model.remove(member, from: group) }
                                    }
                                }
                            } label: {
                                Image(systemName: "ellipsis.circle")
                            }
                            .menuStyle(.borderlessButton)
                            .fixedSize()
                            .help("Manage \(member.name)")
                        }
                    }
                }
                if group.members.isEmpty {
                    Text("No one is in this group.")
                        .foregroundStyle(.secondary)
                }
            } header: {
                PageHeader(title: group.name, subtitle: memberCount) {
                    GroupTile(size: 52)
                }
            } footer: {
                Text("Folders and logins shared with \(group.name) reach everyone in it, including "
                    + "people added later. Taking someone out gives it new keys."
                    + (group.canManage && !group.canAdd
                        ? " Only managers who are in the group can add people, as that hands them its key."
                        : ""))
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .multilineTextAlignment(.leading)
            }
            if let error {
                Text(error)
                    .foregroundStyle(.red)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .formStyle(.grouped)
        .disabled(busy)
        .toolbar {
            GroupActions(
                model: model, group: group, busy: busy,
                leave: { leaving = true }, delete: { deleting = true })
        }
        .confirmationDialog("Leave \u{201C}\(group.name)\u{201D}?", isPresented: $leaving) {
            Button("Leave", role: .destructive) {
                if let me = group.members.first(where: \.isMe) {
                    run { try await model.remove(me, from: group) }
                }
            }
        } message: {
            Text("You'll lose the folders and logins shared with it, unless you have them "
                + "another way.")
        }
        .confirmationDialog("Delete \u{201C}\(group.name)\u{201D}?", isPresented: $deleting) {
            Button("Delete Group", role: .destructive) {
                run { try await model.delete(group) }
            }
        } message: {
            Text("Everyone in it loses the folders and logins shared with it, unless they have "
                + "them another way, and those folders get new keys. The passwords they could "
                + "see go on To Change.")
        }
    }

    private func run(_ action: @escaping () async throws -> Void) {
        busy = true
        Task {
            do {
                try await action()
                error = nil
            } catch let failure {
                error = describe(failure)
            }
            busy = false
        }
    }
}

/// One of the account's devices, with ways to rename it and to remove the others.
private struct DeviceRow: View {
    let model: AppModel
    let device: AccountDevice
    @State private var confirming = false
    @State private var error: String?

    private var title: String { device.name.isEmpty ? "Unnamed device" : device.name }

    /// "This Mac · Added 18 Nov 2026", "Added 9 Oct 2025 with the Recovery Kit".
    private var caption: String {
        let added = device.addedAt.map {
            "Added " + Date(timeIntervalSince1970: TimeInterval($0))
                .formatted(date: .abbreviated, time: .omitted)
                + (device.addedWith == "kit" ? " with the Recovery Kit" : "")
        }
        return [device.current ? "This Mac" : nil, added, device.passwordOnly ? "No security chip" : nil]
            .compactMap { $0 }
            .joined(separator: " · ")
    }

    var body: some View {
        HStack(spacing: 10) {
            Image(systemName: "laptopcomputer")
                .foregroundStyle(.secondary)
            VStack(alignment: .leading, spacing: 2) {
                Text(title)
                    .lineLimit(1)
                    .truncationMode(.tail)
                    .help(title)
                if !caption.isEmpty {
                    Text(caption)
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }
                if let error {
                    Text(error)
                        .font(.caption)
                        .foregroundStyle(.red)
                }
            }
            Spacer()
            Button("Rename…") { model.sheet = .renameDevice(device) }
            if device.current {
                Button("Sign Out…") { model.sheet = .signOut }
            } else {
                Button("Remove…") { confirming = true }
            }
        }
        .contextMenu {
            Button("Rename…") { model.sheet = .renameDevice(device) }
            if device.current {
                Button("Sign Out…") { model.sheet = .signOut }
            } else {
                Button("Remove…") { confirming = true }
            }
        }
        .confirmationDialog("Remove \u{201C}\(title)\u{201D}?", isPresented: $confirming) {
            Button("Remove", role: .destructive) {
                Task {
                    do {
                        try await model.removeDevice(device)
                    } catch let failure {
                        error = describe(failure)
                    }
                }
            }
        } message: {
            Text("It won't be able to sign in any more. Do this for a lost or retired device. "
                + "To use it again, recover your account on it with your Recovery Kit."
                + kitChangeEnds(with: device, model: model))
        }
    }
}

/// A device added to the account with its Recovery Kit: the kit's words alone add one, with
/// no other device asked, so whoever has them may have. Said on every page, as a recovery
/// started for the account is, until it's removed or the person says it was them.
private struct KitDeviceNotice: View {
    let model: AppModel
    let device: AccountDevice
    @State private var confirming = false

    private var title: String { device.name.isEmpty ? "An unnamed device" : "\u{201C}\(device.name)\u{201D}" }

    /// "today at 14:02", "yesterday at 9:15", "on 3 Dec at 18:40".
    private var when: String {
        guard let added = device.addedAt else { return "" }
        let date = Date(timeIntervalSince1970: TimeInterval(added))
        let time = date.formatted(date: .omitted, time: .shortened)
        if Calendar.current.isDateInToday(date) { return " today at \(time)" }
        if Calendar.current.isDateInYesterday(date) { return " yesterday at \(time)" }
        return " on \(date.formatted(.dateTime.day().month(.abbreviated))) at \(time)"
    }

    var body: some View {
        HStack(spacing: 8) {
            Image(systemName: "exclamationmark.triangle.fill")
                .foregroundStyle(.orange)
            Text("\(title) was added to your account with your Recovery Kit\(when). If it "
                + "wasn\u{2019}t you, remove it: whoever added it has your kit\u{2019}s words.")
                .fixedSize(horizontal: false, vertical: true)
            Button("Remove\u{2026}", role: .destructive) { confirming = true }
            Button("It Was Me") { Task { await model.dismissKitDevice(device) } }
                .help("You added it with your Recovery Kit yourself")
        }
        .confirmationDialog("Remove \(title)?", isPresented: $confirming) {
            Button("Remove", role: .destructive) {
                Task {
                    do {
                        try await model.removeDevice(device)
                    } catch {
                        model.say(describe(error))
                    }
                }
            }
        } message: {
            Text("It won\u{2019}t be able to sign in any more. Whoever added it has your Recovery "
                + "Kit\u{2019}s words and could add another device with them: change your kit in "
                + "Settings \u{203A} Account, and the old one stops working."
                + kitChangeEnds(with: device, model: model))
        }
    }
}

/// What else removing `device` does if the account's Recovery Kit is being changed from it:
/// only that device can finish the change. Empty otherwise.
@MainActor
private func kitChangeEnds(with device: AccountDevice, model: AppModel) -> String {
    guard let change = model.kitChange, change.deviceId == device.deviceId else { return "" }
    return "\n\nA change of your Recovery Kit was started on it and isn\u{2019}t done. Removing it "
        + "cancels the change: the new kit from it won\u{2019}t work, and your current one keeps "
        + "working. If it wasn\u{2019}t you who started it, remove the device, then change your kit "
        + "yourself."
}

/// A change of this account's Recovery Kit ended without being done, said on each of its
/// devices: whoever saved the new kit would otherwise find out only when they need it.
private struct KitChangeEndedNotice: View {
    let model: AppModel
    let ended: KitChangeEnded

    private var text: String {
        let device = ended.here ? "this Mac"
            : ended.deviceName.isEmpty ? "another device" : "\u{201C}\(ended.deviceName)\u{201D}"
        let owner = model.users.first(where: \.isOwner)?.name ?? "your team\u{2019}s owner"
        let how = switch ended.why {
        case .cancelled: "started on \(device) was cancelled"
        case .deviceGone:
            "ended without being done: \(device), where it was started, was signed out or removed"
        case .lapsed where ended.owner:
            "started on \(device) lapsed: it wasn\u{2019}t finished \(ended.here ? "here" : "there") "
                + "in the week after it was due"
        case .lapsed: "started on \(device) ended: \(owner) didn\u{2019}t approve it in time"
        case .notStarted: ""
        }
        if ended.why == .notStarted {
            return "The change of your Recovery Kit you asked for on this Mac didn\u{2019}t start: the "
                + "server didn\u{2019}t get it. Your kit works as it did."
        }
        return "The change of your Recovery Kit \(how). The new kit from it opens nothing; your kit "
            + "from before works as it did."
    }

    var body: some View {
        HStack(spacing: 8) {
            Image(systemName: "exclamationmark.triangle.fill")
                .foregroundStyle(.orange)
            Text(text)
                .fixedSize(horizontal: false, vertical: true)
            Button("Change Kit\u{2026}") { model.sheet = .changeKit }
            Button {
                Task { await model.dismissKitChangeEnded() }
            } label: {
                Image(systemName: "xmark")
            }
            .buttonStyle(.borderless)
        }
    }
}

/// A change of this account's Recovery Kit while it waits: what comes next on the Mac that
/// started it, and a way to stop it on the others, as whoever started it has the kit's words.
private struct KitChangeNotice: View {
    let model: AppModel
    let change: KitChange
    @State private var confirming = false

    private var ownerName: String { model.users.first(where: \.isOwner)?.name ?? "your team's owner" }

    private var text: String {
        if change.here {
            return change.owner
                ? "Your new Recovery Kit takes effect \(when(change.until)). Until then, only this "
                    + "Mac makes changes as the owner." + lapse
                : "Your new Recovery Kit waits for \(ownerName) to approve it. Read them its "
                    + "fingerprint: \(change.fingerprint)."
        }
        let device = change.deviceName.isEmpty ? "another device" : "\u{201C}\(change.deviceName)\u{201D}"
        return "A change of your Recovery Kit was started on \(device) \(when(change.startedAt)). If "
            + "it wasn\u{2019}t you, cancel it: whoever started it has your kit\u{2019}s words. Until "
            + "it\u{2019}s done, only that device makes changes for your account."
    }

    /// By when the owner's own is to be finished here (a server before 0.56.0 sets no end).
    private var lapse: String {
        guard let lapsesAt = change.lapsesAt else { return "" }
        let day = Date(timeIntervalSince1970: TimeInterval(lapsesAt))
            .formatted(.dateTime.day().month(.abbreviated))
        return " Unlock \(appName) here after that, before \(day), or it lapses."
    }

    var body: some View {
        HStack(spacing: 8) {
            Image(systemName: change.here ? "key.fill" : "exclamationmark.triangle.fill")
                .foregroundStyle(change.here ? Color.accentColor : .orange)
            Text(text)
                .fixedSize(horizontal: false, vertical: true)
                .textSelection(.enabled)
            if change.here {
                Button("Show New Kit\u{2026}") { model.sheet = .newRecoveryKit }
            }
            Button("Cancel Change\u{2026}", role: .destructive) { confirming = true }
        }
        .confirmationDialog("Cancel the change of your Recovery Kit?", isPresented: $confirming) {
            Button("Cancel Change", role: .destructive) {
                Task { await model.cancelKitChange() }
            }
            Button("Keep It", role: .cancel) {}
        } message: {
            Text(change.here
                ? "Your current kit works as before, and the new one won\u{2019}t."
                : "Your current kit works as before. If someone else started it, they have your "
                    + "kit\u{2019}s words: change it yourself afterwards.")
        }
    }
}

/// Copy confirmations and problems, floating at the bottom of the window.
private struct Notices: View {
    let model: AppModel

    var body: some View {
        VStack(spacing: 8) {
            // On every page, not just yours under People: the owner could approve within
            // minutes.
            if model.identity?.recovering == true {
                HStack(spacing: 8) {
                    Image(systemName: "exclamationmark.triangle.fill")
                        .foregroundStyle(.orange)
                    Text("The owner started a recovery of your account. If you didn't ask for "
                        + "one, cancel it: someone may be trying to get new keys for it.")
                        .fixedSize(horizontal: false, vertical: true)
                    Button("Cancel Recovery", role: .destructive) {
                        Task { await model.cancelOwnRecovery() }
                    }
                }
                .notice()
            }
            if let identity = model.identity, !identity.privateConnection, !model.hidesPlainHTTPNotice {
                HStack(spacing: 8) {
                    Image(systemName: "lock.open.fill")
                        .foregroundStyle(.orange)
                    Text("\(host(identity.server)) is an http:// address: anyone on your network "
                        + "can read and change what \(appName) sends to it. "
                        + (identity.isOwner
                            ? "Give your server an https:// address."
                            : "Ask your team's owner to give the server an https:// address."))
                        .fixedSize(horizontal: false, vertical: true)
                    Button {
                        model.dismissPlainHTTPNotice()
                    } label: {
                        Image(systemName: "xmark")
                    }
                    .buttonStyle(.borderless)
                    .help("Hide until you next unlock")
                }
                .notice()
            }
            ForEach(model.kitDevices, id: \.deviceId) { device in
                KitDeviceNotice(model: model, device: device)
                    .notice()
            }
            if let change = model.kitChange {
                KitChangeNotice(model: model, change: change)
                    .notice()
            }
            if let ended = model.kitChangeEnded {
                KitChangeEndedNotice(model: model, ended: ended)
                    .notice()
            }
            if model.kitChanged {
                HStack(spacing: 8) {
                    Image(systemName: "checkmark.seal.fill")
                        .foregroundStyle(.green)
                    Text("Your Recovery Kit changed. The old one opens nothing now, and your other "
                        + "devices were signed out: add them again from this Mac.")
                        .fixedSize(horizontal: false, vertical: true)
                    Button("Show New Kit\u{2026}") { model.sheet = .recoveryKit(afterSetup: false) }
                    Button {
                        model.dismissKitChanged()
                    } label: {
                        Image(systemName: "xmark")
                    }
                    .buttonStyle(.borderless)
                }
                .notice()
            }
            if !model.revokedInvites.isEmpty {
                HStack(spacing: 8) {
                    Image(systemName: "envelope.badge")
                        .foregroundStyle(.orange)
                    Text("These invites stopped working with your old kit: "
                        + "\(ListFormatter.localizedString(byJoining: model.revokedInvites)). Invite "
                        + (model.revokedInvites.count == 1 ? "them" : "each of them") + " again.")
                        .fixedSize(horizontal: false, vertical: true)
                    Button {
                        model.dismissRevokedInvites()
                    } label: {
                        Image(systemName: "xmark")
                    }
                    .buttonStyle(.borderless)
                }
                .notice()
            }
            if let notice = model.ownerChangeNotice {
                HStack(spacing: 8) {
                    Image(systemName: "key.fill")
                        .foregroundStyle(.tint)
                    Text("\(model.users.first(where: \.isOwner)?.name ?? "Your team's owner") changed "
                        + "their Recovery Kit. Their fingerprint is now \(notice.fingerprint). Your "
                        + "Recovery Kit still works; print it again to have the new fingerprint on it.")
                        .fixedSize(horizontal: false, vertical: true)
                    Button("Print Kit\u{2026}") { model.sheet = .recoveryKit(afterSetup: false) }
                    Button {
                        Task { await model.dismissOwnerChangeNotice() }
                    } label: {
                        Image(systemName: "xmark")
                    }
                    .buttonStyle(.borderless)
                }
                .notice()
            }
            if let message = model.message {
                HStack(spacing: 8) {
                    Image(systemName: "exclamationmark.triangle.fill")
                        .foregroundStyle(.orange)
                    Text(message)
                        .fixedSize(horizontal: false, vertical: true)
                    Button {
                        model.dismissMessage()
                    } label: {
                        Image(systemName: "xmark")
                    }
                    .buttonStyle(.borderless)
                }
                .notice()
            }
            if let copied = model.copiedNotice {
                Label(copied, systemImage: "checkmark.circle.fill")
                    .notice()
            }
            if !model.approvedNames.isEmpty {
                HStack(spacing: 8) {
                    Image(systemName: "checkmark.seal.fill")
                        .foregroundStyle(.green)
                    Text("Approved \(ListFormatter.localizedString(byJoining: model.approvedNames)), "
                        + "who joined with your " + (model.approvedNames.count == 1 ? "invite." : "invites."))
                        .fixedSize(horizontal: false, vertical: true)
                    Button {
                        model.dismissApproved()
                    } label: {
                        Image(systemName: "xmark")
                    }
                    .buttonStyle(.borderless)
                }
                .notice()
            }
            if model.updates.showsNotice, let update = model.updates.available {
                HStack(spacing: 8) {
                    Image(systemName: "arrow.down.circle.fill")
                        .foregroundStyle(.tint)
                    Text("\(appName) \(update) is available.")
                    Button("Install\u{2026}") { model.updates.checkForUpdates() }
                        .help("See what changed, then download and install it; \(appName) relaunches")
                    Button {
                        model.updates.dismiss()
                    } label: {
                        Image(systemName: "xmark")
                    }
                    .buttonStyle(.borderless)
                    .help("Hide until a newer version is out")
                }
                .notice()
            }
        }
        .frame(maxWidth: 520)
        .padding(.bottom, 16)
        .animation(.default, value: model.copiedName)
        .animation(.default, value: model.message)
        .animation(.default, value: model.approvedNames)
        .animation(.default, value: model.kitDevices.map(\.deviceId))
        .animation(.default, value: model.hidesPlainHTTPNotice)
        .animation(.default, value: model.updates.showsNotice)
    }
}

private extension View {
    func notice() -> some View {
        padding(.horizontal, 14)
            .padding(.vertical, 8)
            .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 10))
            .shadow(radius: 4, y: 1)
            .transition(.move(edge: .bottom).combined(with: .opacity))
    }
}

/// Whether any of `fields` contains every word of a search, ignoring case and accents; an
/// empty search matches everything. For the short lists (people, groups, deleted logins);
/// logins have their own faster search in `AppModel`.
func matches(_ search: String, _ fields: String...) -> Bool {
    search.split(whereSeparator: \.isWhitespace).allSatisfy { word in
        fields.contains { $0.localizedStandardContains(word) }
    }
}

func status(of user: User) -> String {
    if user.isOwner { return "Owner" }
    if user.removed { return "Removed" }
    if user.recovering && user.kitChange { return "Changing Recovery Kit" }
    if user.recovering { return "Recovering" }
    return user.approved ? "Approved" : "Waiting for approval"
}

/// "on Nov 24, 2026" from seconds since 1970.
func day(_ seconds: Int64) -> String {
    "on " + date(seconds)
}

/// "Nov 24, 2026" from seconds since 1970.
func date(_ seconds: Int64) -> String {
    Date(timeIntervalSince1970: TimeInterval(seconds)).formatted(date: .abbreviated, time: .omitted)
}

/// A login's website as a link to open, if it's a web address. Anyone who can edit a shared
/// login sets this text, so nothing else becomes a link: other schemes (smb, ssh,
/// shortcuts, an app's own) would open whatever handles them on this Mac.
func webURL(_ text: String) -> URL? {
    guard let url = URL(string: text.trimmed), let scheme = url.scheme?.lowercased(),
        scheme == "https" || scheme == "http", url.host() != nil
    else { return nil }
    return url
}

/// "keys.example.com" from "https://keys.example.com".
func host(_ server: String) -> String {
    guard let url = URL(string: server), let host = url.host() else { return server }
    if let port = url.port { return "\(host):\(port)" }
    return host
}
