import AppKit
import Carbon.HIToolbox
import SwiftUI

/// The shortcut that opens quick search from any app.
enum QuickSearchShortcut: String, CaseIterable, Identifiable {
    case shiftCommandSpace, optionCommandK, controlOptionCommandK, off

    static let preferenceKey = "quickSearchShortcut"
    /// 1Password's choice for the same thing, and free in macOS by default.
    static let standard = QuickSearchShortcut.shiftCommandSpace

    static var current: QuickSearchShortcut {
        UserDefaults.standard.string(forKey: preferenceKey).flatMap(Self.init(rawValue:)) ?? .standard
    }

    var id: String { rawValue }

    var label: String {
        switch self {
        case .shiftCommandSpace: "⇧⌘Space"
        case .optionCommandK: "⌥⌘K"
        case .controlOptionCommandK: "⌃⌥⌘K"
        case .off: "Off"
        }
    }

    /// The Carbon key code and modifiers, or nil when off.
    fileprivate var hotKey: (keyCode: UInt32, modifiers: UInt32)? {
        switch self {
        case .shiftCommandSpace: (UInt32(kVK_Space), UInt32(shiftKey | cmdKey))
        case .optionCommandK: (UInt32(kVK_ANSI_K), UInt32(optionKey | cmdKey))
        case .controlOptionCommandK: (UInt32(kVK_ANSI_K), UInt32(controlKey | optionKey | cmdKey))
        case .off: nil
        }
    }
}

/// Quick search: a Spotlight-style box that the shortcut opens over any app. Type to find a
/// login, Return copies its password and closes the box, so the app you were in is still
/// in front, ready to paste.
@MainActor
final class QuickSearch: NSObject, NSWindowDelegate {
    /// The one quick search, so Settings can change its shortcut.
    private(set) static weak var shared: QuickSearch?

    private let model: AppModel
    private var hotKey: HotKey?
    private var panel: QuickSearchPanel?
    private var state: QuickSearchState?
    private var keyMonitor: Any?

    init(model: AppModel) {
        self.model = model
        super.init()
        Self.shared = self
        applyShortcut()
    }

    /// Registers the shortcut chosen in Settings. Returns false if macOS refused it, for
    /// example because another app already has it.
    @discardableResult
    func applyShortcut() -> Bool {
        hotKey = nil
        guard let (keyCode, modifiers) = QuickSearchShortcut.current.hotKey else { return true }
        hotKey = HotKey(keyCode: keyCode, modifiers: modifiers) { [weak self] in self?.toggle() }
        return hotKey != nil
    }

    /// Whether macOS accepted the shortcut.
    var isShortcutRegistered: Bool { hotKey != nil }

    func toggle() {
        if panel?.isVisible == true {
            close()
        } else {
            show()
        }
    }

    /// Opens the box on the screen with the pointer, a third of the way down, like Spotlight.
    func show(query: String = "") {
        let state = QuickSearchState(model: model)
        state.query = query
        self.state = state
        let panel = self.panel ?? makePanel()
        self.panel = panel
        panel.contentView = NSHostingView(rootView: QuickSearchView(
            state: state,
            copy: { [weak self] item, username in
                self?.copy(username ? .username : .password, of: item, query: state.query)
            },
            takeKeyboard: { [weak self] in self?.takeKeyboard() }))
        let size = panel.contentView?.fittingSize ?? NSSize(width: 640, height: 400)
        let screen = NSScreen.screens.first { NSMouseInRect(NSEvent.mouseLocation, $0.frame, false) }
            ?? NSScreen.main
        if let area = screen?.visibleFrame {
            panel.setFrame(
                NSRect(
                    x: area.midX - size.width / 2, y: area.maxY - area.height / 3 - size.height / 2,
                    width: size.width, height: size.height),
                display: false)
        }
        panel.makeKeyAndOrderFront(nil)
        watchKeys()
    }

    func close() {
        panel?.orderOut(nil)
        if let keyMonitor {
            NSEvent.removeMonitor(keyMonitor)
            self.keyMonitor = nil
        }
        state = nil
    }

    func windowDidResignKey(_ notification: Notification) {
        // Not while macOS asks for Touch ID or the Mac's password over it, to unlock from here.
        if model.isUnlocking { return }
        // Clicking anywhere else closes it, like Spotlight.
        close()
    }

    /// After macOS asked for Touch ID or the Mac's password over it: the keyboard back here,
    /// still without bringing Keystead to the front.
    private func takeKeyboard() {
        guard let panel, panel.isVisible, !panel.isKeyWindow else { return }
        panel.makeKey()
    }

    #if DEBUG
    /// Types into quick search's password field, for snapshots.
    func typeDemoPassword(_ password: String) {
        state?.password = password
    }
    #endif

    private func makePanel() -> QuickSearchPanel {
        let panel = QuickSearchPanel(
            contentRect: NSRect(x: 0, y: 0, width: 640, height: 400),
            styleMask: [.borderless, .nonactivatingPanel], backing: .buffered, defer: true)
        panel.isFloatingPanel = true
        panel.level = .floating
        panel.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .transient]
        panel.hidesOnDeactivate = false
        panel.isOpaque = false
        panel.backgroundColor = .clear
        panel.hasShadow = true
        panel.isReleasedWhenClosed = false
        panel.delegate = self
        return panel
    }

    /// Arrows, Return and Escape steer the list while the search field keeps the typing.
    private func watchKeys() {
        if keyMonitor != nil { return }
        keyMonitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [weak self] event in
            // Only plain values cross into the main actor; the event itself isn't Sendable.
            let keyCode = Int(event.keyCode)
            let flags = event.modifierFlags
            let windowNumber = event.windowNumber
            let handled = MainActor.assumeIsolated { () -> Bool in
                guard let self, let state = self.state, let panel = self.panel,
                    windowNumber == panel.windowNumber
                else { return false }
                switch keyCode {
                case kVK_DownArrow:
                    state.move(by: 1)
                case kVK_UpArrow:
                    state.move(by: -1)
                case kVK_Return, kVK_ANSI_KeypadEnter:
                    let what: Copy = flags.contains(.command) ? flags.contains(.shift) ? .url : .field
                        : flags.contains(.shift) ? .username
                        : flags.contains(.option) ? .oneTimeCode : .password
                    let query = state.query
                    Task { await state.activate { item in self.copy(what, of: item, query: query) } }
                case kVK_Escape:
                    self.close()
                default:
                    return false
                }
                return true
            }
            return handled ? nil : event
        }
    }

    private enum Copy { case password, username, oneTimeCode, field, url }

    /// Copies, then closes; or, when the login has nothing of the kind, stays open with the
    /// alert sound, as the clipboard still holds what it did. `.field` is ⌘Return: the field
    /// the login came up by for `query`, or nothing when it came up some other way. `.url` is
    /// ⇧⌘Return.
    private func copy(_ what: Copy, of item: ItemSummary, query: String) {
        let asked = state
        Task {
            let copied = switch what {
            case .password: await model.copyPassword(of: item)
            case .username: model.copyUsername(of: item)
            case .oneTimeCode: await model.copyOneTimeCode(of: item)
            case .field:
                if let field = SearchHighlight(item, query: query).field {
                    await model.copyField(field, of: item)
                } else {
                    false
                }
            case .url: model.copyURL(of: item)
            }
            if !copied {
                NSSound.beep()
            } else if state === asked {
                // Not one opened again while this was being copied.
                close()
            }
        }
    }
}

/// A borderless panel that can still take the keyboard, without bringing Keystead to the
/// front: the app you were in stays active.
final class QuickSearchPanel: NSPanel {
    override var canBecomeKey: Bool { true }
    override var canBecomeMain: Bool { false }
}

/// What quick search shows: the query, the matching logins and which one is picked.
@MainActor
@Observable
final class QuickSearchState {
    let model: AppModel
    var query = "" {
        didSet {
            selection = 0
            refresh()
        }
    }
    var selection = 0
    /// Matching logins, those whose name starts with the first word first: worked out once
    /// per keystroke, however often they're shown. Before anything is typed, `recent` first.
    private(set) var results: [ItemSummary] = []
    /// Before anything is typed, the logins copied lately, as the menu bar panel's Recent:
    /// the first of `results`, so Return copies the newest again.
    private(set) var recent: [ItemSummary] = []

    init(model: AppModel) {
        self.model = model
    }

    /// Works out `results` again: as the query changes, and when the logins load, such as
    /// after unlocking from here.
    func refresh() {
        let matches = model.quickSearch(query)
        if query.trimmed.isEmpty {
            recent = model.recentItems
            let recentIDs = Set(recent.map(\.id))
            results = recent + matches.filter { !recentIDs.contains($0.id) }
        } else {
            recent = []
            results = matches
        }
        selection = min(selection, max(results.count - 1, 0))
    }

    func move(by step: Int) {
        let count = results.count
        guard count > 0 else { return }
        selection = min(max(selection + step, 0), count - 1)
    }

    /// The Keystead password being typed, when this Mac unlocks with one; it empties on each
    /// try.
    var password = ""
    /// The password field takes the focus each time this goes up.
    var passwordFocus = 0

    /// Unlocks here, as the menu bar panel does, so Keystead stays behind the app you're in:
    /// with the Keystead password typed in quick search, or with Touch ID or the Mac's
    /// password, which macOS asks for over it. Never the password dialog, which brings
    /// Keystead and its window to the front.
    func unlock() async {
        if case .keysteadPassword = model.unlockSetting {
            guard !password.isEmpty, !model.checkingPassword else { return }
            let typed = password
            password = ""
            await model.unlock(password: typed)
            passwordFocus += 1
        } else {
            await model.unlock()
        }
    }

    /// Touch ID instead of the Keystead password; cancelled, the password field is back.
    func unlockWithTouchID() async {
        await model.unlock(askForPassword: false)
        passwordFocus += 1
    }

    /// Return: unlock first if locked, otherwise hand the picked login to `copy`.
    func activate(copy: (ItemSummary) -> Void) async {
        switch model.phase {
        case .locked:
            await unlock()
        case .unlocked:
            let results = results
            if results.indices.contains(selection) {
                copy(results[selection])
            }
        case .welcome, .working:
            break
        }
    }
}

struct QuickSearchView: View {
    @Bindable var state: QuickSearchState
    let copy: (ItemSummary, _ username: Bool) -> Void
    /// Gives quick search the keyboard back after macOS asked for Touch ID over it.
    var takeKeyboard: () -> Void = {}
    @FocusState private var searchFocused: Bool

    var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: 12) {
                Image(systemName: "magnifyingglass")
                    .font(.title2)
                    .foregroundStyle(.secondary)
                TextField("Search logins", text: $state.query)
                    .textFieldStyle(.plain)
                    .font(.system(size: 22))
                    .focused($searchFocused)
                    .disabled(state.model.phase != .unlocked)
            }
            .padding(16)
            Divider()
            content
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            Divider()
            hint
                .font(.caption)
                .foregroundStyle(.secondary)
                .lineLimit(1)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.horizontal, 16)
                .padding(.vertical, 8)
        }
        .frame(width: 640, height: 400)
        .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 14))
        .overlay(RoundedRectangle(cornerRadius: 14).strokeBorder(.quaternary))
        .onAppear { searchFocused = true }
        .onChange(of: state.model.phase) {
            takeKeyboard()
            searchFocused = true
        }
        // Unlocked from here, the logins load after it opened.
        .onChange(of: state.model.localRevision) { state.refresh() }
    }

    /// What the keys do. The keys are SF Symbols, made to sit on the text's baseline; the
    /// font's own ↩ sits higher than its ⇧ and ⌥. Escape is ⎋, as in menus.
    private var hint: Text {
        let enter = Image(systemName: "return")
        let escape = Image(systemName: "escape")
        switch state.model.phase {
        case .unlocked:
            let shift = Image(systemName: "shift")
            let option = Image(systemName: "option")
            let up = Image(systemName: "arrow.up")
            let down = Image(systemName: "arrow.down")
            // As the login picked names its password: "passcode", "PIN". One that signs in
            // another way copies its username with Return alone.
            let results = state.results
            let picked = results.indices.contains(state.selection) ? results[state.selection] : nil
            // ⌘Return, when the login picked came up by a field's name: that field.
            let command = Image(systemName: "command")
            let foundBy = picked.flatMap { SearchHighlight($0, query: state.query).field }
            let field = foundBy.map { Text("    \(command)\(enter) \($0)") } ?? Text(verbatim: "")
            // ⇧⌘Return, for a login with a URL; the arrows' reminder makes room for both.
            let url = picked?.url.isEmpty == false ? Text("    \(shift)\(command)\(enter) URL") : Text(verbatim: "")
            let choose = foundBy != nil && picked?.url.isEmpty == false
                ? Text(verbatim: "") : Text("    \(up)\(down) choose")
            if picked?.signsIn == true {
                return Text("\(enter) username    \(option)\(enter) one-time code\(field)\(url)\(choose)    \(escape) close")
            }
            let password = picked?.passwordWord ?? "password"
            return Text("\(enter) \(password)    \(shift)\(enter) username    \(option)\(enter) one-time code\(field)\(url)\(choose)    \(escape) close")
        case .locked:
            return Text("\(enter) unlock    \(escape) close")
        default:
            return Text("\(escape) close")
        }
    }

    @ViewBuilder
    private var content: some View {
        switch state.model.phase {
        case .unlocked:
            let results = state.results
            if results.isEmpty {
                Text(state.query.trimmed.isEmpty
                    ? state.model.hasSynced ? "No logins yet." : "Getting your logins\u{2026}"
                    : "No logins match.")
                    .foregroundStyle(.secondary)
            } else {
                ScrollViewReader { proxy in
                    ScrollView {
                        LazyVStack(spacing: 2) {
                            let recentCount = state.recent.count
                            ForEach(Array(results.enumerated()), id: \.element.id) { index, item in
                                // Recent, then the rest, as in the menu bar panel.
                                if recentCount > 0, index == 0 { section("Recent") }
                                if recentCount > 0, index == recentCount { section("All Logins") }
                                row(item, selected: index == state.selection)
                                    .id(item.id)
                                    .onTapGesture { copy(item, false) }
                            }
                        }
                        .padding(8)
                    }
                    .onChange(of: state.selection) {
                        if results.indices.contains(state.selection) {
                            proxy.scrollTo(results[state.selection].id)
                        }
                    }
                }
            }
        case .locked:
            // The way in this Mac has, as the menu bar panel offers it: with a Keystead
            // password, its field (Touch ID beside it if it's set up); otherwise Touch ID or
            // the Mac's password, which macOS asks for.
            VStack(spacing: 10) {
                Image(systemName: "lock.fill")
                    .font(.largeTitle)
                    .foregroundStyle(.secondary)
                Text("\(appName) is locked")
                    .font(.headline)
                if case .keysteadPassword(let touchID) = state.model.unlockSetting {
                    PasswordField(
                        password: $state.password, checking: state.model.checkingPassword,
                        focusRequests: state.passwordFocus, submit: { Task { await state.unlock() } }
                    )
                    .modifier(Shake(times: CGFloat(state.model.wrongPasswords)))
                    .animation(.linear(duration: 0.4), value: state.model.wrongPasswords)
                    .onAppear { state.passwordFocus += 1 }
                    if touchID {
                        Button {
                            Task { await state.unlockWithTouchID() }
                        } label: {
                            Label("Use Touch ID", systemImage: "touchid")
                        }
                        .buttonStyle(.link)
                    }
                } else {
                    Button {
                        Task { await state.unlock() }
                    } label: {
                        Label("Unlock with Touch ID", systemImage: "touchid")
                    }
                    .buttonStyle(.borderedProminent)
                    .controlSize(.large)
                }
            }
        case .welcome:
            Text("Set up \(appName) in its window first.")
                .foregroundStyle(.secondary)
        case .working(let note):
            ProgressView(note)
        }
    }

    /// A section's title, as the menu bar panel's, over the tiles' left edge.
    private func section(_ title: String) -> some View {
        Text(title)
            .font(.caption.weight(.semibold))
            .foregroundStyle(.secondary)
            .padding(.horizontal, 10)
            .frame(maxWidth: .infinity, minHeight: 24, alignment: .bottomLeading)
    }

    private func row(_ item: ItemSummary, selected: Bool) -> some View {
        // The letters typed in bold, so it's clear why it came up; found in its website or a
        // field's name, that comes first under its name.
        let found = SearchHighlight(item, query: state.query)
        return HStack(spacing: 10) {
            LoginTile(item, size: 30)
            VStack(alignment: .leading, spacing: 2) {
                Text(found.name)
                    .foregroundStyle(selected ? .white : .primary)
                Text(found.detail)
                    .font(.caption)
                    .lineLimit(1)
                    .foregroundStyle(selected ? .white.opacity(0.85) : .secondary)
            }
            Spacer()
        }
        .padding(.horizontal, 10)
        .padding(.vertical, 6)
        .background(
            selected ? AnyShapeStyle(Color.accentColor) : AnyShapeStyle(.clear),
            in: RoundedRectangle(cornerRadius: 8))
        .contentShape(Rectangle())
    }
}

/// A system-wide keyboard shortcut, through Carbon's hot key API. It needs no Accessibility
/// permission and works inside the App Sandbox; macOS only ever tells the app that its own
/// shortcut was pressed.
@MainActor
private final class HotKey {
    private var reference: EventHotKeyRef?
    private var handler: EventHandlerRef?
    private let action: () -> Void

    /// Nil if macOS refused, for example because another app already registered it.
    init?(keyCode: UInt32, modifiers: UInt32, action: @escaping () -> Void) {
        self.action = action
        var pressed = EventTypeSpec(
            eventClass: OSType(kEventClassKeyboard), eventKind: UInt32(kEventHotKeyPressed))
        let installed = InstallEventHandler(
            GetApplicationEventTarget(),
            { _, _, context in
                guard let context else { return OSStatus(eventNotHandledErr) }
                let hotKey = Unmanaged<HotKey>.fromOpaque(context).takeUnretainedValue()
                MainActor.assumeIsolated { hotKey.action() }
                return noErr
            },
            1, &pressed, Unmanaged.passUnretained(self).toOpaque(), &handler)
        guard installed == noErr else { return nil }
        // "KSTD": Keystead's hot key signature.
        let id = EventHotKeyID(signature: 0x4B53_5444, id: 1)
        let registered = RegisterEventHotKey(
            keyCode, modifiers, id, GetApplicationEventTarget(), 0, &reference)
        guard registered == noErr else {
            if let handler { RemoveEventHandler(handler) }
            return nil
        }
    }

    deinit {
        if let reference { UnregisterEventHotKey(reference) }
        if let handler { RemoveEventHandler(handler) }
    }
}
