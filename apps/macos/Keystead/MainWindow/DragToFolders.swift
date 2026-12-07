import SwiftUI
import UniformTypeIdentifiers

// Logins dragged from the list onto a folder in the sidebar, as messages onto a mailbox in
// Mail. When that changes who has them besides you, a drop asks first, saying who gains and
// loses them as Move To… does, as Finder asks for a shared folder; otherwise they just
// move. The list stays where it was.

extension UTType {
    /// Logins being dragged within Keystead: their ids, never their names or passwords.
    /// Declared in Config/Info.plist.
    static let keysteadLogins = UTType(exportedAs: "io.github.elquimista.keystead.logins")
}

/// The logins a drag carries, by id.
struct DraggedLogins: Codable, Transferable {
    let ids: [ItemSummary.ID]

    static var transferRepresentation: some TransferRepresentation {
        CodableRepresentation(contentType: .keysteadLogins)
    }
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
            content.draggable(DraggedLogins(ids: Self.dragged(item, in: model).map(\.id))) {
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
            ? model.items.filter { selection.contains($0.id) && model.canMove($0) }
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
        .lineLimit(1)
        .padding(.horizontal, 8)
        .padding(.vertical, 4)
    }
}

/// Lets a sidebar row take logins dropped on it, to move to `folder` (nil: no folder) once
/// asked. Not a folder you can only view.
struct TakesDroppedLogins: ViewModifier {
    let model: AppModel
    let folder: String?
    /// A drag is over the row.
    @State private var targeted = false

    func body(content: Content) -> some View {
        if folder.map({ model.folderRoles[$0] != .view }) ?? true {
            // The whole row, as a sidebar row takes a drop in Finder and Mail, not only its
            // name and icon; highlighted while a drag is over it, as AppKit's sidebars are.
            content
                .frame(maxWidth: .infinity, alignment: .leading)
                .contentShape(Rectangle())
                .modifier(WhiteWhen(on: targeted))
                .dropDestination(for: DraggedLogins.self) { dropped, _ in
                    model.askToMove(dropped.flatMap(\.ids), to: folder)
                } isTargeted: { targeted = $0 }
                .listRowBackground(targeted ? DropHighlight() : nil)
        } else {
            content
        }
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
