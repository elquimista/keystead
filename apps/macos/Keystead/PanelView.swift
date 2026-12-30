import SwiftUI

/// The panel that opens from the menu bar icon: search and copy, without opening the
/// main window. Setting up and everything else happens in the main window.
struct PanelView: View {
    @Bindable var model: AppModel
    @Environment(\.openWindow) private var openWindow
    /// Closes the panel, as a copy does.
    @Environment(\.dismiss) private var dismiss
    /// The login the arrows, Return and the pointer last picked, which shows its buttons.
    @State private var pickedID: ItemSummary.ID?
    /// The login shown picked, which each row watches itself (see `PanelPick`).
    @State private var shownPick = PanelPick()
    /// Goes up each time the panel opens, for the list to scroll back to its top.
    @State private var openings = 0
    /// Where the pointer was when the arrows last picked, or the panel opened: a row only
    /// takes the pick once the pointer has moved since, as in a menu, not when the arrows
    /// scroll it under a pointer at rest.
    @State private var pointerAtRest: CGPoint?
    /// Goes up each time the search field should take the focus.
    @State private var focusRequests = 0
    /// The Keystead password, when this Mac unlocks with one; it empties on each try.
    @State private var password = ""
    @State private var passwordFocus = 0
    /// Whose account this Mac keeps, shown before unlocking.
    @State private var account: LockedAccount?

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            if !isLocked {
                header
                    .padding(.horizontal, 14)
                    .padding(.top, 12)
                    .padding(.bottom, 10)
            }
            Group {
                switch model.phase {
                case .locked, .working(AppModel.unlockingStatus):
                    locked
                case .welcome:
                    welcome
                case .working(let what):
                    HStack(spacing: 8) {
                        ProgressView().controlSize(.small)
                        Text(what)
                            .foregroundStyle(.secondary)
                    }
                    .frame(maxWidth: .infinity, minHeight: 80)
                case .unlocked:
                    unlocked
                }
            }
            .padding(.horizontal, 10)
            if model.updates.showsNotice, let update = model.updates.available {
                HStack(spacing: 8) {
                    Image(systemName: "arrow.down.circle.fill")
                        .foregroundStyle(.tint)
                    Text("\(appName) \(update) is available")
                        .font(.callout)
                    Spacer()
                    Button("Install\u{2026}") { model.updates.checkForUpdates() }
                        .controlSize(.small)
                        .help("See what changed, then download and install it; \(appName) relaunches")
                }
                .padding(.horizontal, 14)
                .padding(.top, 10)
            }
            if !isLocked, let message = model.message {
                Label(message, systemImage: "exclamationmark.triangle.fill")
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(.horizontal, 14)
                    .padding(.top, 8)
            }
            Divider()
                .padding(.top, 10)
            footer
                .padding(.horizontal, 10)
                .padding(.vertical, 6)
        }
        .frame(width: 360)
        // Within the third of the screen's height that SwiftUI keeps a menu bar panel to: the
        // list gives way, and scrolls, so the footer stays in view.
        .keepsToWindowHeight()
        // The panel glides to its new height as a search narrows the list.
        .windowFollowsHeight(screenShare: 1 / 3)
        .task(id: model.phase == .unlocked) { account = await model.lockedAccount() }
        // Each opening starts afresh, as Spotlight does: nothing typed, the first login picked.
        // Cleared as it closes, so the list is back to its full length before it opens again,
        // and on opening in case it closed some other way.
        .onDisappear { startAfresh() }
        .onAppear {
            startAfresh()
            openings += 1
        }
    }

    // MARK: Header

    /// You, as the Mac's login window shows you: your picture, name and server. The menu
    /// bar icon already says which app this is.
    private var header: some View {
        HStack(spacing: 8) {
            if let me {
                Avatar(me, size: 26)
            } else if let name = model.identity?.name ?? account?.name {
                Avatar(name: name, size: 26, image: account?.avatar.flatMap(NSImage.init(data:)))
            } else {
                Image(nsImage: NSApp.applicationIconImage)
                    .resizable()
                    .frame(width: 26, height: 26)
                    .accessibilityHidden(true)
            }
            VStack(alignment: .leading, spacing: 0) {
                Text(model.identity?.name ?? account?.name ?? appName)
                    .font(.headline)
                    .lineLimit(1)
                if let server = model.identity?.server ?? account?.server {
                    Text(URL(string: server)?.host() ?? server)
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                }
            }
            Spacer()
            if model.isSyncing {
                ProgressView()
                    .controlSize(.mini)
                    .help("Syncing\u{2026}")
            }
        }
    }

    private var me: User? {
        model.identity.flatMap { model.user(id: $0.userId) }
    }

    // MARK: Phases

    private var welcome: some View {
        VStack(spacing: 12) {
            Text("Set up \(appName) on this Mac to get started: join your team with an invite, "
                + "or set up a new team.")
                .font(.callout)
                .foregroundStyle(.secondary)
                .multilineTextAlignment(.center)
                .fixedSize(horizontal: false, vertical: true)
            Button("Open \(appName)") { openMainWindow() }
                .buttonStyle(.borderedProminent)
                .keyboardShortcut(.defaultAction)
        }
        .frame(maxWidth: .infinity)
        .padding(.vertical, 8)
    }

    /// While unlocking too, so the panel keeps its size and layout until the logins show.
    private var isLocked: Bool { model.phase == .locked || isUnlocking }

    private var isUnlocking: Bool { model.phase == .working(AppModel.unlockingStatus) }

    /// Locked, or unlocking: laid out as the lock screen, your picture, name and server over
    /// the way in, then why it locked itself, or what went wrong.
    private var locked: some View {
        VStack(spacing: 0) {
            // With too little room for all of it, on a small screen, the picture goes.
            ViewThatFits(in: .vertical) {
                Group {
                    if let account {
                        Avatar(name: account.name, size: 52, image: account.avatar.flatMap(NSImage.init(data:)))
                    } else {
                        Image(nsImage: NSApp.applicationIconImage)
                            .resizable()
                            .frame(width: 52, height: 52)
                            .accessibilityHidden(true)
                    }
                }
                .padding(.bottom, 8)
                Color.clear
                    .frame(height: 0)
            }
            Text(account?.name ?? "\(appName) Is Locked")
                .font(.title3.weight(.semibold))
                .lineLimit(1)
            if let server = account?.server {
                Text(URL(string: server)?.host() ?? server)
                    .font(.callout)
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
            }
            wayIn
                .padding(.top, 12)
                .disabled(isUnlocking)
                .opacity(isUnlocking ? 0 : 1)
                .accessibilityHidden(isUnlocking)
                .overlay {
                    if isUnlocking {
                        HStack(spacing: 8) {
                            ProgressView().controlSize(.small)
                            Text(AppModel.unlockingStatus)
                                .foregroundStyle(.secondary)
                        }
                        .padding(.top, 12)
                    }
                }
            // As on the lock screen: when it locked itself, the message is what that stopped.
            if let note = model.lockNote ?? model.message {
                Text(note)
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .multilineTextAlignment(.center)
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(.top, 8)
            }
        }
        .frame(maxWidth: .infinity)
        .padding(.top, 16)
        .padding(.bottom, 6)
        // Back from Touch ID without unlocking: the field takes the typing again.
        .onChange(of: isUnlocking) { if !isUnlocking { passwordFocus += 1 } }
    }

    /// The way in this Mac has, as the lock screen offers it. With a Keystead password, its
    /// field (Touch ID under it if it's set up); otherwise Touch ID or the Mac's password,
    /// which macOS asks for.
    private var wayIn: some View {
        VStack(spacing: 8) {
            if case .keysteadPassword(let touchID) = model.unlockSetting {
                PasswordField(
                    password: $password, checking: model.checkingPassword,
                    focusRequests: passwordFocus, submit: unlockWithPassword
                )
                .modifier(Shake(times: CGFloat(model.wrongPasswords)))
                .animation(.linear(duration: 0.4), value: model.wrongPasswords)
                .onAppear { passwordFocus += 1 }
                if touchID {
                    Button {
                        Task { await model.unlock(askForPassword: false) }
                    } label: {
                        Label("Use Touch ID", systemImage: "touchid")
                    }
                    .buttonStyle(.link)
                }
            } else {
                Button {
                    Task { await model.unlock() }
                } label: {
                    Label("Unlock with Touch ID", systemImage: "touchid")
                }
                .buttonStyle(.borderedProminent)
                .controlSize(.large)
                .keyboardShortcut(.defaultAction)
            }
        }
    }

    private func unlockWithPassword() {
        guard !password.isEmpty, !model.checkingPassword else { return }
        let typed = password
        password = ""
        Task {
            await model.unlock(password: typed)
            passwordFocus += 1
        }
    }

    // MARK: Unlocked

    /// Whether the list shows Recent above the rest: before anything is typed, once
    /// something has been copied.
    private var showsRecent: Bool {
        model.search.trimmed.isEmpty && !recent.isEmpty
    }

    /// The logins copied from lately that are still here and in use, newest first.
    private var recent: [ItemSummary] { model.recentItems }

    /// The logins for what's typed, found as quick search finds them, closest first, letters
    /// spread out too; up to 200 logins before anything is typed.
    private var matches: [ItemSummary] {
        model.search.trimmed.isEmpty ? model.pickerInitialItems : model.pickerResults(model.search)
    }

    /// The rows, in the order the arrows go through them.
    private var rows: [ItemSummary] {
        guard showsRecent else { return matches }
        let recentIDs = Set(recent.map(\.id))
        return recent + matches.filter { !recentIDs.contains($0.id) }
    }

    private var picked: ItemSummary? {
        rows.first { $0.id == pickedID } ?? rows.first
    }

    private var unlocked: some View {
        VStack(alignment: .leading, spacing: 4) {
            PanelSearchField(
                text: $model.search, focusRequests: focusRequests, move: move(by:), submit: copyPicked
            )
            .frame(height: 28)
            if rows.isEmpty {
                Text(model.items.isEmpty
                    ? model.hasSynced ? "Nothing has been shared with you yet." : "Getting your logins\u{2026}"
                    : "No matches.")
                    .font(.callout)
                    .foregroundStyle(.secondary)
                    .frame(maxWidth: .infinity, minHeight: 60)
            } else {
                ScrollViewReader { proxy in
                    ScrollView {
                        RowStack(lazy: rows.count > 20) {
                            if showsRecent {
                                section("Recent")
                                    .id(SectionTitle.recent)
                                ForEach(recent, id: \.id) { row($0) }
                                section("All Logins")
                                    .id(SectionTitle.all)
                                let recentIDs = Set(recent.map(\.id))
                                ForEach(matches.filter { !recentIDs.contains($0.id) }, id: \.id) { row($0) }
                            } else {
                                ForEach(matches, id: \.id) { row($0) }
                            }
                        }
                    }
                    // Exactly as tall as its rows and titles where there's room: a scroll view
                    // otherwise reports less as they change, and the panel cuts off its footer.
                    .frame(minHeight: 0, idealHeight: listHeight, maxHeight: listHeight)
                    .onChange(of: pickedID) { before, now in scroll(proxy, from: before, to: now) }
                    // Each opening starts at the top, with the first login picked in view,
                    // however far down the list was when the panel closed.
                    .onChange(of: openings) { scrollToTop(proxy) }
                    .onAppear { scrollToTop(proxy) }
                }
                // Set off from the list, as in quick search, across the panel as the footer's line.
                Divider()
                    .padding(.horizontal, -10)
                    .padding(.top, 2)
                hint
                    .padding(.top, 2)
                    // As far from the footer's line as from this one.
                    .padding(.bottom, -4)
            }
        }
        .onAppear { focusRequests += 1 }
        // A new search starts at its first match.
        .onChange(of: model.search) { pickedID = rows.first?.id }
        // The rows show the pick from here, each watching it itself.
        .onChange(of: picked?.id, initial: true) { _, id in
            shownPick.id = id
            #if DEBUG
            model.demoPanelPicked = picked?.name
            #endif
        }
        #if DEBUG
        .onChange(of: model.demoPanelMoves) { move(by: 1) }
        .onChange(of: model.demoPanelOpens) { openMainWindow() }
        #endif
    }

    private static let rowHeight: CGFloat = 40
    private static let sectionHeight: CGFloat = 24

    /// How tall the list's rows and section titles are; with less room than that, it scrolls.
    private var listHeight: CGFloat {
        let titles: CGFloat = showsRecent ? 2 : 0
        return CGFloat(rows.count) * Self.rowHeight + titles * Self.sectionHeight
    }

    private func section(_ title: String) -> some View {
        Text(title)
            .font(.caption.weight(.semibold))
            .foregroundStyle(.secondary)
            .padding(.horizontal, 6)
            .frame(height: Self.sectionHeight, alignment: .bottomLeading)
            .padding(.bottom, 0)
    }

    private func row(_ item: ItemSummary) -> some View {
        PanelRow(
            model: model, item: item, pick: shownPick,
            hover: { pointerPicks(item) },
            copy: { copy($0, of: item) },
            open: { open(item) }
        )
        .frame(height: Self.rowHeight)
        .id(item.id)
    }

    /// The keys, as quick search has them.
    private var hint: some View {
        let enter = Image(systemName: "return")
        let shift = Image(systemName: "shift")
        let option = Image(systemName: "option")
        let command = Image(systemName: "command")
        let up = Image(systemName: "arrow.up")
        let down = Image(systemName: "arrow.down")
        // ⌘Return, when the login picked came up by a field's name: "field", for room (its
        // button names it), in place of the arrows, which the line has no room left for.
        let field = picked.flatMap { SearchHighlight($0, query: model.search).field } != nil
            ? Text("    \(command)\(enter) field") : Text("    \(up)\(down) choose")
        // One literal: joining two would turn the symbols into text. A login that signs in
        // another way copies its username with Return alone.
        let text = picked?.signsIn == true
            ? Text("\(enter) username    \(option)\(enter) code\(field)")
            : Text("\(enter) \(picked?.passwordWord ?? "password")    \(shift)\(enter) username    \(option)\(enter) code\(field)")
        return text
            .font(.caption)
            .foregroundStyle(.secondary)
            .padding(.horizontal, 4)
            .lineLimit(1)
    }

    private func move(by step: Int) {
        guard !rows.isEmpty else { return }
        pointerAtRest = NSEvent.mouseLocation
        let index = rows.firstIndex { $0.id == picked?.id } ?? 0
        pickedID = rows[min(max(index + step, 0), rows.count - 1)].id
    }

    /// The pointer picks the row it's over, once it has moved since the arrows last picked.
    private func pointerPicks(_ item: ItemSummary) {
        guard NSEvent.mouseLocation != pointerAtRest else { return }
        pointerAtRest = nil
        pickedID = item.id
    }

    /// Scrolls the list to its top: Recent's title, or the first login. Once laid out, as the
    /// panel opens.
    private func scrollToTop(_ proxy: ScrollViewProxy) {
        DispatchQueue.main.async {
            if showsRecent {
                proxy.scrollTo(SectionTitle.recent, anchor: .top)
            } else if let first = rows.first {
                proxy.scrollTo(first.id, anchor: .top)
            }
        }
    }

    /// The titles over Recent and the rest, to scroll to.
    private enum SectionTitle: Hashable { case recent, all }

    /// Keeps the login picked in view. Going up onto the first of Recent or of the rest
    /// brings its title into view too, as a list scrolled back to the top shows its first
    /// heading.
    private func scroll(_ proxy: ScrollViewProxy, from before: ItemSummary.ID?, to now: ItemSummary.ID?) {
        guard let now, let index = rows.firstIndex(where: { $0.id == now }) else { return }
        let from = before.flatMap { id in rows.firstIndex { $0.id == id } } ?? 0
        if showsRecent && index < from {
            if index == 0 {
                proxy.scrollTo(SectionTitle.recent, anchor: .top)
                return
            }
            if index == recent.count {
                proxy.scrollTo(SectionTitle.all)
                return
            }
        }
        proxy.scrollTo(now)
    }

    /// Return copies the picked login's password, or the username of one that signs in
    /// another way; with ⇧ its username, with ⌥ its one-time code, with ⌘ the field it came
    /// up by (or nothing, with the alert sound, when it came up some other way), with ⇧⌘
    /// its URL (the alert sound for one without), as quick search does.
    private func copyPicked(_ modifiers: NSEvent.ModifierFlags) {
        guard let item = picked else { return }
        if modifiers.contains(.command) && modifiers.contains(.shift) {
            copy(.url, of: item)
            return
        }
        if modifiers.contains(.command) {
            guard let field = SearchHighlight(item, query: model.search).field else {
                NSSound.beep()
                return
            }
            copy(.field(field), of: item)
            return
        }
        copy(modifiers.contains(.option) ? .oneTimeCode : modifiers.contains(.shift) ? .username : .password, of: item)
    }

    private func startAfresh() {
        if !model.search.isEmpty { model.search = "" }
        pickedID = nil
        pointerAtRest = NSEvent.mouseLocation
    }

    /// Copies, then closes the panel, as quick search does: the app you were in is in front
    /// again, ready to paste, as after choosing from a menu. When the login has nothing of the
    /// kind, it stays open with the alert sound, and says so.
    private func copy(_ what: PanelCopy, of item: ItemSummary) {
        Task {
            let copied = switch what {
            case .password: await model.copyPassword(of: item)
            case .username: model.copyUsername(of: item)
            case .oneTimeCode: await model.copyOneTimeCode(of: item)
            case .field(let name): await model.copyField(name, of: item)
            case .url: model.copyURL(of: item)
            }
            if copied { dismiss() } else { NSSound.beep() }
        }
    }

    /// Opens the main window on the login.
    private func open(_ item: ItemSummary) {
        model.selectInSidebar([.allLogins])
        model.selectedItemID = item.id
        openMainWindow()
    }

    // MARK: Footer

    private var footer: some View {
        HStack(spacing: 2) {
            Button("Open \(appName)") { openMainWindow() }
                .controlSize(.small)
            Spacer()
            if model.phase == .unlocked {
                FooterIcon(symbol: "arrow.clockwise", help: "Sync now") {
                    Task { await model.refresh() }
                }
                .disabled(model.isSyncing)
                FooterIcon(symbol: "lock", help: "Lock") { model.lock() }
            }
            SettingsLink {
                Image(systemName: "gearshape")
                    .frame(width: 26, height: 22)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.borderless)
            .help("Settings")
            FooterIcon(symbol: "power", help: "Quit \(appName)") { NSApplication.shared.terminate(nil) }
        }
    }

    /// Opens the main window and closes the panel, as choosing a menu item that opens a
    /// window closes the menu.
    private func openMainWindow() {
        openWindow(id: MainWindow.id)
        NSApp.activate()
        dismiss()
    }
}

/// The rows, drawn all at once for a short list, so the panel measures their height
/// exactly (a lazy stack only estimates the rows it hasn't drawn, and its section titles
/// throw that off); lazily for a long one, which fills the panel's height either way.
private struct RowStack<Content: View>: View {
    let lazy: Bool
    @ViewBuilder let content: Content

    var body: some View {
        if lazy {
            LazyVStack(alignment: .leading, spacing: 0) { content }
        } else {
            VStack(alignment: .leading, spacing: 0) { content }
        }
    }
}

/// A small symbol button in the panel's footer.
private struct FooterIcon: View {
    let symbol: String
    let help: String
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            Image(systemName: symbol)
                .frame(width: 26, height: 22)
                .contentShape(Rectangle())
        }
        .buttonStyle(.borderless)
        .help(help)
        .accessibilityLabel(help)
    }
}

/// The panel's search field: it takes the typing each time the panel becomes the key
/// window, as it opens, not only when it first shows, when the panel may not be key yet.
private final class PanelSearchNSField: NSSearchField {
    private var keyObserver: NSObjectProtocol?

    deinit {
        if let keyObserver { NotificationCenter.default.removeObserver(keyObserver) }
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if let keyObserver { NotificationCenter.default.removeObserver(keyObserver) }
        keyObserver = nil
        guard let window else { return }
        keyObserver = NotificationCenter.default.addObserver(
            forName: NSWindow.didBecomeKeyNotification, object: window, queue: .main
        ) { [weak self] _ in
            MainActor.assumeIsolated { self?.takeTyping() }
        }
    }

    /// Takes the keyboard, while the panel is the key window: asking a window that isn't to
    /// change its first responder makes the menu bar's panel close.
    func takeTyping() {
        guard let window, window.isKeyWindow, window.firstResponder !== currentEditor() else { return }
        window.makeFirstResponder(self)
    }
}

/// The login the menu bar panel shows picked. Each row reads it as it draws, so a row the
/// lazy list built earlier redraws the moment the pick moves to it or away: passed down as
/// a flag, it waited for the list to rebuild its rows, which on one Mac with a long list
/// and Recent it didn't, leaving the highlight behind while the list scrolled on.
@Observable @MainActor
private final class PanelPick {
    var id: ItemSummary.ID?
}

/// What the panel copies of a login: a field by its name.
private enum PanelCopy { case password, username, oneTimeCode, field(String), url }

/// One login. A click copies its password; picked (by the arrows or the pointer) it shows
/// buttons to copy its username, password or one-time code, and the field it came up by,
/// and a right-click has them, every field and Open in Keystead. Each copy closes the panel. Just after something of it was copied,
/// it says so in place of its username, with the seconds until the clipboard clears.
private struct PanelRow: View {
    let model: AppModel
    let item: ItemSummary
    let pick: PanelPick
    let hover: () -> Void
    /// Copies and closes the panel.
    let copy: (PanelCopy) -> Void
    let open: () -> Void

    /// Whether it's the login picked: read from `pick` as it draws, so it redraws when that
    /// changes.
    private var picked: Bool { pick.id == item.id }

    var body: some View {
        // The letters typed in bold, so it's clear why it came up; found in its website or a
        // field's name, that comes first under its name.
        let found = SearchHighlight(item, query: model.search)
        return HStack(spacing: 10) {
            LoginTile(item, size: 26)
                .overlay(alignment: .bottomTrailing) { SignInBadge(item: item, tileSize: 26) }
            VStack(alignment: .leading, spacing: 1) {
                Text(found.name)
                    .lineLimit(1)
                subtitle(found.detail)
            }
            Spacer(minLength: 0)
            if picked {
                HStack(spacing: 2) {
                    action("person", "Copy Username") { copy(.username) }
                        .disabled(item.username.isEmpty)
                    // One that signs in another way has no password.
                    if !item.signsIn {
                        action("key", "Copy \(item.passwordName)") { copy(.password) }
                    }
                    if item.hasOneTimeCode {
                        action("123.rectangle", "Copy One-Time Code") { copy(.oneTimeCode) }
                    }
                    if let field = found.field {
                        action("list.bullet.rectangle", "Copy \(field)") { copy(.field(field)) }
                    }
                }
            }
        }
        .padding(.vertical, 5)
        .padding(.horizontal, 6)
        .foregroundStyle(picked ? Color.white : Color.primary)
        .background(
            picked ? AnyShapeStyle(Color.accentColor) : AnyShapeStyle(.clear),
            in: RoundedRectangle(cornerRadius: 6, style: .continuous))
        .contentShape(Rectangle())
        .onHover { if $0 { hover() } }
        .onTapGesture { copy(.password) }
        .help("Copy \(item.copyWord)")
        .contextMenu {
            Button("Copy Username") { copy(.username) }
                .disabled(item.username.isEmpty)
            if !item.signsIn {
                Button("Copy \(item.passwordName)") { copy(.password) }
            }
            Button("Copy One-Time Code") { copy(.oneTimeCode) }
                .disabled(!item.hasOneTimeCode)
            Button("Copy URL") { copy(.url) }
                .disabled(item.url.isEmpty)
            // Every field, in the login's order, however it was found.
            if !item.fields.isEmpty {
                Divider()
                ForEach(Array(item.fields.enumerated()), id: \.offset) { _, field in
                    Button("Copy \(field)") { copy(.field(field)) }
                }
            }
            Divider()
            Button("Open in \(appName)", action: open)
        }
        .accessibilityElement(children: .combine)
        .accessibilityAction(named: "Copy \(item.copyWord)") { copy(.password) }
    }

    @ViewBuilder
    private func subtitle(_ detail: AttributedString) -> some View {
        if model.copiedItemID == item.id, model.copiedName != nil {
            TimelineView(.periodic(from: .now, by: 1)) { context in
                Label(copiedText(at: context.date), systemImage: "checkmark.circle.fill")
                    .font(.caption)
                    .foregroundStyle(picked ? AnyShapeStyle(.white.opacity(0.85)) : AnyShapeStyle(.green))
                    .lineLimit(1)
            }
        } else {
            Text(detail)
                .font(.caption)
                .foregroundStyle(picked ? AnyShapeStyle(.white.opacity(0.8)) : AnyShapeStyle(.secondary))
                .lineLimit(1)
        }
    }

    /// "Password copied · clears in 24 s", or "Username copied" for what doesn't clear.
    private func copiedText(at now: Date) -> String {
        let what = model.copiedWhat.prefix(1).uppercased() + model.copiedWhat.dropFirst()
        guard let until = model.copiedUntil else { return "\(what) copied" }
        let seconds = max(0, Int(until.timeIntervalSince(now).rounded(.up)))
        return "\(what) copied \u{00B7} clears in \(seconds) s"
    }

    private func action(_ symbol: String, _ label: String, perform: @escaping () -> Void) -> some View {
        Button(action: perform) {
            Image(systemName: symbol)
                .frame(width: 26, height: 22)
                .background(.white.opacity(0.16), in: RoundedRectangle(cornerRadius: 5))
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .help(label)
        .accessibilityLabel(label)
    }
}

/// The standard search field, for the panel: what's typed searches; the arrows pick a login
/// and Return copies, while the field keeps the typing. Escape clears it, as search fields
/// do.
private struct PanelSearchField: NSViewRepresentable {
    @Binding var text: String
    let focusRequests: Int
    let move: (Int) -> Void
    let submit: (NSEvent.ModifierFlags) -> Void

    final class Coordinator: NSObject, NSSearchFieldDelegate {
        var parent: PanelSearchField
        var focused = 0
        weak var field: PanelSearchNSField?
        private var keyMonitor: Any?

        init(_ parent: PanelSearchField) { self.parent = parent }

        /// The arrows and Return, in the panel whatever has the keyboard, as quick search
        /// takes them: going through the field, they were lost whenever it didn't have the
        /// typing, as just after the panel opened, and ⌘Return never reached it. Typing while
        /// the field doesn't have the keyboard goes there.
        func watchKeys() {
            keyMonitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [weak self] event in
                // Only plain values cross into the main actor; the event itself isn't Sendable.
                let keyCode = event.keyCode
                let flags = event.modifierFlags
                let windowNumber = event.windowNumber
                let handled = MainActor.assumeIsolated { () -> Bool in
                    guard let self, let field = self.field, let window = field.window,
                          windowNumber == window.windowNumber
                    else { return false }
                    // A character put together from several keys takes its own arrows and Return.
                    if let editor = field.currentEditor() as? NSTextView, editor.hasMarkedText() { return false }
                    let modified = !flags.intersection([.command, .option, .control]).isEmpty
                    switch keyCode {
                    case 125 where !modified: self.parent.move(1)
                    case 126 where !modified: self.parent.move(-1)
                    case 36, 76: self.parent.submit(flags)
                    default:
                        if field.currentEditor() == nil && !modified { field.takeTyping() }
                        return false
                    }
                    return true
                }
                return handled ? nil : event
            }
        }

        func stopWatching() {
            if let keyMonitor { NSEvent.removeMonitor(keyMonitor) }
            keyMonitor = nil
        }

        func controlTextDidChange(_ notification: Notification) {
            guard let field = notification.object as? NSSearchField else { return }
            parent.text = field.stringValue
        }

    }

    func makeCoordinator() -> Coordinator { Coordinator(self) }

    func makeNSView(context: Context) -> NSSearchField {
        let field = PanelSearchNSField()
        field.placeholderString = "Search logins"
        field.controlSize = .large
        field.font = .systemFont(ofSize: NSFont.systemFontSize(for: .large))
        field.sendsSearchStringImmediately = true
        field.delegate = context.coordinator
        field.stringValue = text
        context.coordinator.field = field
        context.coordinator.watchKeys()
        return field
    }

    static func dismantleNSView(_ field: NSSearchField, coordinator: Coordinator) {
        coordinator.stopWatching()
    }

    /// Its height, the large search field's, as SwiftUI should count it whatever AppKit's
    /// own sizing says: the menu bar's window sizes itself from it.
    func sizeThatFits(_ proposal: ProposedViewSize, nsView field: NSSearchField, context: Context) -> CGSize? {
        CGSize(width: proposal.width ?? field.intrinsicContentSize.width, height: 28)
    }

    func updateNSView(_ field: NSSearchField, context: Context) {
        context.coordinator.parent = self
        if field.stringValue != text { field.stringValue = text }
        if context.coordinator.focused != focusRequests {
            context.coordinator.focused = focusRequests
            // Only while the panel is the active window: asking a window that isn't to
            // change its first responder makes the menu bar's panel close.
            DispatchQueue.main.async {
                if let window = field.window, window.isKeyWindow, window.firstResponder !== field.currentEditor() {
                    window.makeFirstResponder(field)
                }
            }
        }
    }
}
