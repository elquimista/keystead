import SwiftUI
import UniformTypeIdentifiers

// Logins dragged from the list onto a folder in the sidebar, as messages onto a mailbox in
// Mail, and folders dragged onto another to go inside it, or onto the Folders heading to go
// out to the top, as mailboxes are. When that changes who has the logins besides you, a drop
// asks first, saying who gains and loses them as Move To… does, as Finder asks for a shared
// folder; a folder's drop asks first when anyone else can open it, as they see it move.
// Otherwise they just move. The list stays where it was. A closed folder opens after a
// moment under a drag, as Finder's spring-loaded folders do.

extension UTType {
    /// Logins being dragged within Keystead: their ids, never their names or passwords.
    /// Declared in Config/Info.plist.
    static let keysteadLogins = UTType(exportedAs: "io.github.elquimista.keystead.logins")
    /// A folder being dragged within Keystead: a token for it, never its name.
    static let keysteadFolder = UTType(exportedAs: "io.github.elquimista.keystead.folder")
}

/// The logins a drag carries, by id, with the drag's token (`AppModel.SidebarDrag`).
struct DraggedLogins: Codable, Transferable {
    let ids: [ItemSummary.ID]
    let token: UUID

    static var transferRepresentation: some TransferRepresentation {
        CodableRepresentation(contentType: .keysteadLogins)
    }
}

/// A folder's drag: only its token, which the app knows the folder by.
struct DraggedFolder: Codable, Transferable {
    let token: UUID

    static var transferRepresentation: some TransferRepresentation {
        CodableRepresentation(contentType: .keysteadFolder)
    }
}

/// What a drop is checked by: either drag's token.
struct DropToken: Decodable {
    let token: UUID
}

/// Lets a login's row be dragged onto a folder: with the rest of the selection when it's
/// selected, those that can be moved. One that can't be moved doesn't drag. The selection is
/// read as the drag starts, not as the row is drawn: a row that took it, or read it, would
/// change with every click in the list, and SwiftUI would go through every row of a long
/// list again each time.
struct DragsToFolders: ViewModifier {
    let model: AppModel
    let item: ItemSummary
    var enabled = true

    func body(content: Content) -> some View {
        if enabled && model.canMove(item) {
            // The logins are worked out as the drag starts; the preview's view is made now
            // but works them out in its own body, drawn only for a drag.
            content.draggable(model.startDragging(logins: Self.dragged(item, in: model).map(\.id))) {
                DragPreview(model: model, item: item)
            }
        } else {
            content
        }
    }

    /// What a drag from `item`'s row carries: the movable logins selected with it, or it.
    @MainActor
    static func dragged(_ item: ItemSummary, in model: AppModel) -> [ItemSummary] {
        let selection = model.selectedItemIDs
        return selection.contains(item.id)
            ? model.items(withIDs: selection).filter(model.canMove)
            : [item]
    }
}

/// What's dragged: the login, as its row shows it, or how many.
private struct DragPreview: View {
    let model: AppModel
    let item: ItemSummary

    var body: some View {
        let logins = DragsToFolders.dragged(item, in: model)
        HStack(spacing: 8) {
            if logins.count == 1, let login = logins.first {
                LoginTile(login, size: 24)
                Text(login.name)
            } else {
                Image(systemName: "key.horizontal")
                    .frame(width: 24, height: 24)
                Text("\(logins.count) Logins")
            }
        }
        .modifier(OnDragCard())
    }
}

/// What's dragged, on the card a lifted custom field has, so its name reads over the rows
/// it passes.
private struct OnDragCard: ViewModifier {
    func body(content: Content) -> some View {
        content
            .lineLimit(1)
            .padding(.horizontal, 8)
            .padding(.vertical, 5)
            .background(LiftedCard(corner: 6, shadow: false))
    }
}

/// Lets a folder's row in the sidebar be dragged onto another, or onto the Folders heading:
/// one you can rename, not archived. It goes alone, as a mailbox does in Mail.
private struct DragsFolder: ViewModifier {
    let model: AppModel
    /// Nil for a row that's no folder, which doesn't drag.
    let folder: String?
    /// How far in the row's icon is.
    let indent: CGFloat
    @State private var width: CGFloat = 0

    func body(content: Content) -> some View {
        if let folder, model.canDrag(folder: folder) {
            content
                // Measured behind the row: measuring the row itself hid its tag from the list,
                // and clicking the folder no longer selected it.
                .background {
                    Color.clear.onGeometryChange(for: CGFloat.self, of: \.size.width) { width = $0 }
                }
                .draggable(model.startDragging(folder: folder)) {
                    // Over its own icon and name at first: a drag's picture starts centred on
                    // what's dragged, which is the whole row.
                    Label {
                        Text(FolderNode.lastPart(of: folder))
                    } icon: {
                        Image(systemName: "folder").foregroundStyle(Color.accentColor)
                    }
                    .modifier(OnDragCard())
                    .padding(.leading, max(indent - 8, 0))
                    .frame(width: max(width, 60), alignment: .leading)
                }
        } else {
            content
        }
    }
}

/// Lets a sidebar row take what's dropped on it: logins onto a folder or No Folder, a folder
/// into a folder or onto the Folders heading, as `AppModel.takes` says. Highlighted while a
/// drag it takes is over it, and until a folder dropped on it is there. A closed folder with
/// folders inside (`opens`) opens after a moment under one. A folder's row drags as well.
struct TakesDrops: ViewModifier {
    let model: AppModel
    let place: AppModel.DropPlace
    /// The folder that dragging the row moves, and how far in its icon is.
    var drags: (folder: String, indent: CGFloat)?
    var opens = false
    /// Opens or closes the row's folder, for a click on a top row's triangle, which is on its
    /// background (see `FolderTriangle`).
    var triangle: ((_ all: Bool) -> Void)?
    /// A drag this row takes is over it.
    @State private var targeted = false
    @State private var opening: Task<Void, Never>?

    /// How far a row goes above and below its content, so that where one stops taking a drop
    /// the next starts: without it, the highlight went out between any two, for half the way.
    private static let reach: CGFloat = 6

    private var lit: Bool { targeted || model.folderGoingTo == place }

    func body(content: Content) -> some View {
        // The whole row, as a sidebar row takes a drop in Finder and Mail, not only its name
        // and icon; highlighted while a drag is over it, as AppKit's sidebars are.
        content
            .frame(maxWidth: .infinity, alignment: .leading)
            .modifier(WhiteWhen(on: lit))
            .padding(.vertical, Self.reach)
            .contentShape(Rectangle())
            .modifier(DragsFolder(model: model, folder: drags?.folder, indent: drags?.indent ?? 0))
            .onDrop(
                of: [.keysteadLogins, .keysteadFolder],
                delegate: SidebarDrop(
                    model: model, place: place, opens: opens, targeted: $targeted, opening: $opening))
            .padding(.vertical, -Self.reach)
            .listRowBackground(background)
    }
}

extension TakesDrops {
    /// Nil leaves the row its own.
    private var background: AnyView? {
        guard lit || triangle != nil else { return nil }
        return AnyView(ZStack {
            if lit { DropHighlight() }
            if let triangle { FolderTriangle.Catcher(toggle: triangle) }
        })
    }
}

/// The Folders heading: drawn as the sidebar draws a section's heading, as Team's is, but a
/// row of its own, which takes a folder dropped on it to go out to the top, as a mailbox
/// dropped on its account's heading does in Mail; highlighted while one it takes is over it.
/// Not a section's heading: once a drag had been over a drop target in one, AppKit's outline
/// view held on to that heading's row, which SwiftUI then freed, and the next change to the
/// folders crashed the app. Reproduced in the Mac VM with real drags, with an AppKit drop
/// target too; drags over the folders' rows, or over a heading that takes nothing, were fine.
struct FoldersHeading: View {
    let model: AppModel
    @State private var targeted = false
    @State private var opening: Task<Void, Never>?

    private var lit: Bool { targeted || model.folderGoingTo == .folders }

    var body: some View {
        Text("Folders")
            .font(.system(size: 11, weight: .semibold))
            .foregroundStyle(lit ? AnyShapeStyle(.white) : AnyShapeStyle(.tertiary))
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.leading, -2)
            // As wide as a row's highlight, 6 points beyond the row's content at each end, and
            // centred on the words, as measured in the Mac VM.
            .background {
                if lit {
                    RoundedRectangle(cornerRadius: 5, style: .continuous)
                        .fill(Color.accentColor)
                        .padding(.leading, -6)
                        .padding(.trailing, -6)
                        .padding(.top, -3)
                        .padding(.bottom, -3.5)
                }
            }
            // The words where a section's heading has them, as measured: 2 points further out
            // than a row's content, and as low in the row.
            .padding(.bottom, -1.25)
            .frame(height: 24, alignment: .bottom)
            .contentShape(Rectangle())
            .onDrop(
                of: [.keysteadFolder],
                delegate: SidebarDrop(
                    model: model, place: .folders, opens: false, targeted: $targeted, opening: $opening))
            .accessibilityAddTraits(.isHeader)
    }
}

private struct SidebarDrop: DropDelegate {
    let model: AppModel
    let place: AppModel.DropPlace
    let opens: Bool
    @Binding var targeted: Bool
    @Binding var opening: Task<Void, Never>?

    /// What's dragged, if this row takes it.
    private var taken: AppModel.SidebarDrag? {
        model.sidebarDrag.flatMap { model.takes($0, on: place) ? $0 : nil }
    }

    /// The closed folder here that opens under what's dragged, also one that doesn't take it
    /// itself, as a folder inside may; not the folder dragged.
    private var closed: String? {
        guard opens, case .folder(let folder) = place, let drag = model.sidebarDrag, drag.folder != folder,
            !model.expandedFolders.contains(folder)
        else { return nil }
        return folder
    }

    func validateDrop(info: DropInfo) -> Bool {
        taken != nil || closed != nil
    }

    func dropEntered(info: DropInfo) {
        targeted = taken != nil
        // A closed folder opens after a moment, as Finder's spring-loaded folders do.
        guard let folder = closed else { return }
        opening?.cancel()
        opening = Task {
            try? await Task.sleep(for: .milliseconds(800))
            guard !Task.isCancelled else { return }
            withAnimation(.folders) { model.setFolder(folder, expanded: true) }
        }
    }

    func dropUpdated(info: DropInfo) -> DropProposal? {
        DropProposal(operation: taken != nil ? .move : .forbidden)
    }

    func dropExited(info: DropInfo) {
        targeted = false
        opening?.cancel()
        opening = nil
    }

    func performDrop(info: DropInfo) -> Bool {
        dropExited(info: info)
        guard let drag = taken else { return false }
        let type: UTType = drag.folder == nil ? .keysteadLogins : .keysteadFolder
        // Read from the drag's own pasteboard: SwiftUI's item providers tell the same only a
        // third of a second later, as measured, with nothing to see in between.
        guard let data = NSPasteboard(name: .drag).data(forType: .init(type.identifier)),
            let token = try? JSONDecoder().decode(DropToken.self, from: data).token
        else { return false }
        return model.drop(token: token, on: place)
    }
}

/// A sidebar row under a drag: filled with the accent colour, in a selection's shape.
private struct DropHighlight: View {
    var body: some View {
        RoundedRectangle(cornerRadius: 5, style: .continuous)
            .fill(Color.accentColor)
            .padding(.horizontal, 10)
    }
}

/// The row's icon and name in white on the highlight.
private struct WhiteWhen: ViewModifier {
    let on: Bool

    func body(content: Content) -> some View {
        if on {
            content.foregroundStyle(.white)
        } else {
            content
        }
    }
}

extension AppModel.LoginMove {
    var title: String {
        let to = folder.map { "\u{201C}\($0)\u{201D}" } ?? "No Folder"
        if logins.count == 1, let login = logins.first {
            return "Move \u{201C}\(login.name)\u{201D} to \(to)?"
        }
        return "Move \(logins.count) Logins to \(to)?"
    }

    /// Who gains and who loses them, as Move To… says.
    var consequence: String {
        let one = logins.count == 1
        let it = one ? "it" : "them"
        var lines: [String] = []
        let from = Set(logins.compactMap(\.folder)).sorted()
        if !from.isEmpty {
            let names = ListFormatter.localizedString(byJoining: from.map { "\u{201C}\($0)\u{201D}" })
            lines.append("Whoever has \(it) only through \(names) loses \(it), and "
                + (one ? "its password goes" : "their passwords go") + " on their To Change list.")
        }
        if let folder {
            lines.append("Everyone in \u{201C}\(folder)\u{201D} gets \(it). People and groups "
                + (one ? "it's" : "they're") + " shared with directly keep \(it).")
        } else {
            lines.append("Then only you have \(it), and the people and groups "
                + (one ? "it's" : "they're") + " shared with directly.")
        }
        return lines.joined(separator: " ")
    }
}

extension AppModel.FolderMoveAsked {
    var title: String {
        let name = "\u{201C}\(FolderNode.lastPart(of: folder))\u{201D}"
        if let parent {
            return "Move \(name) into \u{201C}\(parent)\u{201D}?"
        }
        return "Move \(name) out of \u{201C}\(FolderNode.parent(of: folder) ?? "")\u{201D}?"
    }

    /// That everyone who can open it sees it move, and who that is stays the same.
    var consequence: String {
        var lines = ["Everyone who can open it will see it there."]
        if let parent {
            lines.append("Who can open it stays the same: moving it doesn't share it with the people "
                + "in \u{201C}\(parent)\u{201D}.")
        } else {
            lines.append("Who can open it stays the same.")
        }
        switch plan.inside {
        case 0: break
        case 1: lines.append("The folder inside it goes with it.")
        default: lines.append("The \(plan.inside) folders inside it go with it.")
        }
        switch plan.kept {
        case 0: break
        case 1: lines.append("One folder inside it stays where it is, as you don't manage it.")
        default: lines.append("\(plan.kept) folders inside it stay where they are, as you don't manage them.")
        }
        return lines.joined(separator: " ")
    }
}
