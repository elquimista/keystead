import AppKit
import Carbon.HIToolbox
import SwiftUI

/// Move To, as MailMate files a message: a panel over the window where a few letters of a
/// folder's name pick it, and Return moves the logins there. "pd" finds "Production /
/// Databases" by its words' first letters, and "data" finds it too. Moving asks first only
/// when it changes who has the logins besides you, as dragging them onto a folder does.
@MainActor
final class MovePanel: NSObject, NSWindowDelegate {
    /// The one showing, if any, for snapshots to type into.
    private(set) static weak var current: MovePanel?

    private let model: AppModel
    let state: MovePanelState
    private let panel: MovePanelWindow
    private weak var parent: NSWindow?
    private var keyMonitor: Any?
    private var closed = false

    /// Opens it over `window`, near its top as a sheet would be, for these logins.
    init(model: AppModel, logins: [ItemSummary], over window: NSWindow) {
        self.model = model
        state = MovePanelState(model: model, logins: logins)
        panel = MovePanelWindow(
            contentRect: NSRect(x: 0, y: 0, width: 480, height: 340),
            styleMask: [.borderless], backing: .buffered, defer: true)
        parent = window
        super.init()
        panel.isOpaque = false
        panel.backgroundColor = .clear
        panel.hasShadow = true
        panel.isReleasedWhenClosed = false
        panel.delegate = self
        panel.contentView = NSHostingView(rootView: MovePanelView(
            state: state, move: { [weak self] destination in self?.move(to: destination) }))
        let size = panel.contentView?.fittingSize ?? NSSize(width: 480, height: 340)
        let frame = window.frame
        panel.setFrame(
            NSRect(
                x: frame.midX - size.width / 2, y: frame.maxY - 90 - size.height,
                width: size.width, height: size.height),
            display: false)
        window.addChildWindow(panel, ordered: .above)
        panel.makeKeyAndOrderFront(nil)
        watchKeys()
        Self.current = self
    }

    func close() {
        guard !closed else { return }
        closed = true
        if let keyMonitor {
            NSEvent.removeMonitor(keyMonitor)
            self.keyMonitor = nil
        }
        parent?.removeChildWindow(panel)
        panel.orderOut(nil)
        if model.moveAsked != nil { model.moveAsked = nil }
    }

    func windowDidResignKey(_ notification: Notification) {
        // Clicking anywhere else closes it, as quick search closes.
        close()
    }

    /// Moves the logins to the destination picked, or asks first (see `AppModel.askToMove`).
    func activate() {
        let matches = state.matches
        guard matches.indices.contains(state.selection) else { return }
        move(to: matches[state.selection].destination)
    }

    private func move(to destination: MoveDestination) {
        let ids = state.logins.map(\.id)
        close()
        _ = model.askToMove(ids, to: destination.folder)
    }

    /// Arrows, Return and Escape steer the list while the field keeps the typing.
    private func watchKeys() {
        keyMonitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [weak self] event in
            // Only plain values cross into the main actor; the event itself isn't Sendable.
            let keyCode = Int(event.keyCode)
            let windowNumber = event.windowNumber
            let handled = MainActor.assumeIsolated { () -> Bool in
                guard let self, windowNumber == self.panel.windowNumber else { return false }
                switch keyCode {
                case kVK_DownArrow: self.state.move(by: 1)
                case kVK_UpArrow: self.state.move(by: -1)
                case kVK_Return, kVK_ANSI_KeypadEnter: self.activate()
                case kVK_Escape: self.close()
                default: return false
                }
                return true
            }
            return handled ? nil : event
        }
    }
}

/// A borderless panel that takes the keyboard.
final class MovePanelWindow: NSPanel {
    override var canBecomeKey: Bool { true }
    override var canBecomeMain: Bool { false }
}

/// Where logins can go: a folder, or none (yours alone).
struct MoveDestination: Hashable {
    let folder: String?

    var name: String { folder ?? "No Folder" }
}

/// A destination matching what's typed, and where in its name the letters typed fall.
struct MoveMatch: Identifiable {
    let destination: MoveDestination
    let letters: Set<Int>
    let rank: Int

    var id: String { destination.folder ?? "" }
}

/// What the Move panel shows: what's typed, the matching destinations and which is picked.
@MainActor
@Observable
final class MovePanelState {
    let logins: [ItemSummary]
    /// No Folder first, if any of them is in one; then the folders they can go to.
    let destinations: [MoveDestination]
    var query = "" {
        didSet {
            selection = 0
            matches = Self.matches(of: query, in: destinations)
        }
    }
    var selection = 0
    private(set) var matches: [MoveMatch]

    init(model: AppModel, logins: [ItemSummary]) {
        self.logins = logins
        let movable = logins.filter(model.canMove)
        let currentFolders = Set(movable.map(\.folder))
        let places: [String?] = [nil] + model.folderChoices.map { Optional($0) }
        destinations = movable.isEmpty ? [] : places
            .filter { place in
                (place.map { model.folderRoles[$0] != .view } ?? true)
                    && (currentFolders.count > 1 || !currentFolders.contains(place))
            }
            .map(MoveDestination.init)
        matches = Self.matches(of: "", in: destinations)
    }

    var title: String {
        logins.count == 1
            ? "Move \u{201C}\(logins[0].name)\u{201D} to"
            : "Move \(logins.count) Logins to"
    }

    func move(by step: Int) {
        guard !matches.isEmpty else { return }
        selection = min(max(selection + step, 0), matches.count - 1)
    }

    /// The destinations whose name holds the letters typed, in order: those where more of
    /// them start a word first, then the shorter, then by name. With nothing typed, all of
    /// them as they're listed.
    static func matches(of query: String, in destinations: [MoveDestination]) -> [MoveMatch] {
        let typed = Array(query.lowercased().filter { !$0.isWhitespace })
        let found = destinations.enumerated().compactMap { index, destination -> MoveMatch? in
            if typed.isEmpty { return MoveMatch(destination: destination, letters: [], rank: index) }
            guard let letters = letters(typed, in: destination.name) else { return nil }
            return MoveMatch(destination: destination, letters: letters, rank: index)
        }
        guard !typed.isEmpty else { return found }
        return found.sorted { a, b in
            let (startsA, startsB) = (wordStarts(a), wordStarts(b))
            if startsA != startsB { return startsA > startsB }
            if a.destination.name.count != b.destination.name.count {
                return a.destination.name.count < b.destination.name.count
            }
            return a.rank < b.rank
        }
    }

    /// Where each of `typed`'s letters falls in `name`, in order: at the next word's first
    /// letter where there's one, otherwise the next such letter anywhere. Nil if they don't
    /// all.
    static func letters(_ typed: [Character], in name: String) -> Set<Int>? {
        let characters = Array(name.lowercased())
        var found = Set<Int>()
        var from = 0
        for letter in typed {
            let rest = from..<characters.count
            guard let at = rest.first(where: { characters[$0] == letter && startsWord($0, characters) })
                ?? rest.first(where: { characters[$0] == letter })
            else { return nil }
            found.insert(at)
            from = at + 1
        }
        return found
    }

    private static func startsWord(_ index: Int, _ characters: [Character]) -> Bool {
        index == 0 || " /-_.".contains(characters[index - 1])
    }

    private static func wordStarts(_ match: MoveMatch) -> Int {
        let characters = Array(match.destination.name.lowercased())
        return match.letters.filter { startsWord($0, characters) }.count
    }
}

struct MovePanelView: View {
    @Bindable var state: MovePanelState
    let move: (MoveDestination) -> Void
    @FocusState private var focused: Bool

    var body: some View {
        VStack(spacing: 0) {
            VStack(alignment: .leading, spacing: 4) {
                Text(state.title)
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
                HStack(spacing: 10) {
                    Image(systemName: "folder")
                        .font(.title3)
                        .foregroundStyle(.secondary)
                    TextField("Folder", text: $state.query, prompt: Text("Folder"))
                        .textFieldStyle(.plain)
                        .font(.system(size: 20))
                        .focused($focused)
                }
            }
            .padding(14)
            Divider()
            list
                .frame(height: 220)
            Divider()
            hint
                .font(.caption)
                .foregroundStyle(.secondary)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.horizontal, 14)
                .padding(.vertical, 8)
        }
        .frame(width: 480)
        .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 14))
        .overlay(RoundedRectangle(cornerRadius: 14).strokeBorder(.quaternary))
        .onAppear { focused = true }
    }

    @ViewBuilder
    private var list: some View {
        let matches = state.matches
        if matches.isEmpty {
            Text(state.destinations.isEmpty
                ? "There's no other folder to move to."
                : "No folder matches \u{201C}\(state.query)\u{201D}.")
                .foregroundStyle(.secondary)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
        } else {
            ScrollViewReader { proxy in
                ScrollView {
                    LazyVStack(spacing: 2) {
                        ForEach(Array(matches.enumerated()), id: \.element.id) { index, match in
                            row(match, selected: index == state.selection)
                                .id(match.id)
                                // A click picks it, a double-click moves there.
                                .onTapGesture(count: 2) { move(match.destination) }
                                .onTapGesture { state.selection = index }
                        }
                    }
                    .padding(8)
                }
                .onChange(of: state.selection) {
                    if matches.indices.contains(state.selection) {
                        proxy.scrollTo(matches[state.selection].id)
                    }
                }
            }
        }
    }

    private func row(_ match: MoveMatch, selected: Bool) -> some View {
        HStack(spacing: 8) {
            Image(systemName: match.destination.folder == nil ? "tray" : "folder")
                .foregroundStyle(selected ? Color.white : Color.accentColor)
                .frame(width: 20)
            name(match)
                .foregroundStyle(selected ? Color.white : Color.primary)
                .lineLimit(1)
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 8)
        .padding(.vertical, 6)
        .background(
            selected ? AnyShapeStyle(Color.accentColor) : AnyShapeStyle(.clear),
            in: RoundedRectangle(cornerRadius: 8))
        .contentShape(Rectangle())
    }

    /// The name, with the letters typed in bold and underlined, so it's clear why it matched.
    private func name(_ match: MoveMatch) -> Text {
        var text = AttributedString()
        for (index, character) in match.destination.name.enumerated() {
            var piece = AttributedString(String(character))
            if match.letters.contains(index) {
                piece.inlinePresentationIntent = .stronglyEmphasized
                piece.underlineStyle = .single
            }
            text += piece
        }
        return Text(text)
    }

    /// What the keys do, as quick search shows them.
    private var hint: Text {
        let enter = Image(systemName: "return")
        let up = Image(systemName: "arrow.up")
        let down = Image(systemName: "arrow.down")
        let escape = Image(systemName: "escape")
        return Text("\(enter) move    \(up)\(down) choose    \(escape) cancel")
    }
}

/// Opens the Move panel over the window this sits in while `logins` is set, and closes it
/// when it's cleared or the window goes.
struct MovePanelPresenter: NSViewRepresentable {
    let model: AppModel
    let logins: [ItemSummary]?

    final class Coordinator {
        var panel: MovePanel?
    }

    func makeCoordinator() -> Coordinator { Coordinator() }

    func makeNSView(context: Context) -> NSView { NSView() }

    func updateNSView(_ view: NSView, context: Context) {
        let coordinator = context.coordinator
        guard let logins, !logins.isEmpty else {
            coordinator.panel?.close()
            coordinator.panel = nil
            return
        }
        guard coordinator.panel == nil else { return }
        // Once the view is in its window.
        DispatchQueue.main.async {
            guard coordinator.panel == nil, model.moveAsked != nil, let window = view.window else { return }
            coordinator.panel = MovePanel(model: model, logins: logins, over: window)
        }
    }

    static func dismantleNSView(_ view: NSView, coordinator: Coordinator) {
        coordinator.panel?.close()
        coordinator.panel = nil
    }
}
