import AppKit
import CryptoKit
import Foundation
import LocalAuthentication
import Observation
import OSLog
import SwiftUI
import SystemConfiguration

/// Immutable precomputed indexes and packed UTF-8 search buffers for a vault's logins,
/// built off the main thread on unlock and after syncs so `@MainActor` stays responsive.
struct VaultSnapshot: Sendable {
    let items: [ItemSummary]
    let itemIndexByID: [ItemSummary.ID: Int]
    let signingInByID: [ItemSummary.ID: [ItemSummary]]
    let linkingByID: [ItemSummary.ID: [ItemSummary]]
    let archivedFolders: Set<String>
    let nonEmptyFolders: Set<String>
    let hasSharedWithMe: Bool
    let hasStandaloneArchived: Bool
    let initialPickerItems: [ItemSummary]
    let searchBytes: [UInt8]
    let searchRanges: [(offset: Int, length: Int)]
    let searchMasks: [UInt64]
    let fuzzyBytes: [UInt8]
    let placeRanges: [(offset: Int, length: Int)]
    let itemPlaces: [(start: Int, count: Int)]
    let nameRanks: [Int]
    let indicesByNameRank: [Int]

    static let empty = VaultSnapshot(
        items: [], itemIndexByID: [:], signingInByID: [:], linkingByID: [:],
        archivedFolders: [], nonEmptyFolders: [], hasSharedWithMe: false,
        hasStandaloneArchived: false, initialPickerItems: [], searchBytes: [],
        searchRanges: [], searchMasks: [], fuzzyBytes: [], placeRanges: [],
        itemPlaces: [], nameRanks: [], indicesByNameRank: [])

    static func byteMask<S: Sequence>(_ bytes: S) -> UInt64 where S.Element == UInt8 {
        var mask: UInt64 = 0
        for byte in bytes where byte > 0x20 {
            mask |= (1 &<< UInt64(byte & 63))
        }
        return mask
    }

    static func build(
        items: [ItemSummary], archivedFolders knownArchived: Set<String>? = nil
    ) -> VaultSnapshot {
        guard !items.isEmpty else {
            return VaultSnapshot(
                items: [], itemIndexByID: [:], signingInByID: [:], linkingByID: [:],
                archivedFolders: knownArchived ?? [], nonEmptyFolders: [],
                hasSharedWithMe: false, hasStandaloneArchived: false, initialPickerItems: [],
                searchBytes: [], searchRanges: [], searchMasks: [], fuzzyBytes: [],
                placeRanges: [], itemPlaces: [], nameRanks: [], indicesByNameRank: [])
        }
        let archivedFolders = knownArchived ?? AppModel.workOutArchivedFolders(items)
        var itemIndexByID: [ItemSummary.ID: Int] = [:]
        itemIndexByID.reserveCapacity(items.count)
        var signingInGroups: [ItemSummary.ID: [ItemSummary]] = [:]
        var linkingGroups: [ItemSummary.ID: [ItemSummary]] = [:]
        var nonEmptyFolders: Set<String> = []
        var seenFolders: Set<String> = []
        var hasSharedWithMe = false
        var hasStandaloneArchived = false
        var initialPickerItems: [ItemSummary] = []
        initialPickerItems.reserveCapacity(min(items.count, 200))

        var searchBytes: [UInt8] = []
        searchBytes.reserveCapacity(items.count * 96)
        var searchRanges: [(offset: Int, length: Int)] = []
        searchRanges.reserveCapacity(items.count)
        var searchMasks: [UInt64] = []
        searchMasks.reserveCapacity(items.count)

        var fuzzyBytes: [UInt8] = []
        fuzzyBytes.reserveCapacity(items.count * 64)
        var placeRanges: [(offset: Int, length: Int)] = []
        placeRanges.reserveCapacity(items.count * 4)
        var itemPlaces: [(start: Int, count: Int)] = []
        itemPlaces.reserveCapacity(items.count)

        for (index, item) in items.enumerated() {
            itemIndexByID[item.id] = index
            if item.sharedWithMe { hasSharedWithMe = true }
            if !item.isArchived {
                if initialPickerItems.count < 200 {
                    initialPickerItems.append(item)
                }
                if !item.signInLogin.isEmpty {
                    signingInGroups[item.signInLogin, default: []].append(item)
                }
            } else if !hasStandaloneArchived {
                let inArchived = item.folder.map { folder in
                    archivedFolders.contains { folder == $0 || folder.hasPrefix($0 + FolderNode.separator) }
                } ?? false
                if !inArchived { hasStandaloneArchived = true }
            }
            if !item.related.isEmpty {
                var seenTargets: Set<String> = []
                for rel in item.related where rel.login != item.id && seenTargets.insert(rel.login).inserted {
                    linkingGroups[rel.login, default: []].append(item)
                }
            }
            if let folder = item.folder, seenFolders.insert(folder).inserted {
                nonEmptyFolders.insert(folder)
                let parts = folder.components(separatedBy: FolderNode.separator)
                if parts.count > 1 {
                    for depth in 1..<parts.count {
                        nonEmptyFolders.insert(parts.prefix(depth).joined(separator: FolderNode.separator))
                    }
                }
            }

            let text = AppModel.searchText(item)
            let searchStart = searchBytes.count
            var mask: UInt64 = 0
            for byte in text.utf8 {
                let clean = byte == 0 ? UInt8(0x20) : byte
                searchBytes.append(clean)
                if clean > 0x20 { mask |= (1 &<< UInt64(clean & 63)) }
            }
            let searchLength = searchBytes.count - searchStart
            searchBytes.append(0)
            searchRanges.append((searchStart, searchLength))

            let placesStart = placeRanges.count
            for place in item.searchPlaces {
                let normalizedPlace = AppModel.normalized(place)
                let pStart = fuzzyBytes.count
                for byte in normalizedPlace.utf8 {
                    fuzzyBytes.append(byte)
                    if byte > 0x20 { mask |= (1 &<< UInt64(byte & 63)) }
                }
                placeRanges.append((pStart, fuzzyBytes.count - pStart))
            }
            itemPlaces.append((placesStart, placeRanges.count - placesStart))
            searchMasks.append(mask)
        }

        for key in signingInGroups.keys {
            signingInGroups[key]?.sort {
                $0.name.localizedStandardCompare($1.name) == .orderedAscending
            }
        }
        for key in linkingGroups.keys {
            linkingGroups[key]?.sort {
                ($0.isArchived ? 1 : 0, $0.name.localizedLowercase)
                    < ($1.isArchived ? 1 : 0, $1.name.localizedLowercase)
            }
        }

        let order = items.indices.sorted {
            items[$0].name.localizedStandardCompare(items[$1].name) == .orderedAscending
        }
        var ranks = [Int](repeating: 0, count: items.count)
        for (rank, idx) in order.enumerated() {
            ranks[idx] = rank
        }

        return VaultSnapshot(
            items: items, itemIndexByID: itemIndexByID, signingInByID: signingInGroups,
            linkingByID: linkingGroups, archivedFolders: archivedFolders,
            nonEmptyFolders: nonEmptyFolders, hasSharedWithMe: hasSharedWithMe,
            hasStandaloneArchived: hasStandaloneArchived, initialPickerItems: initialPickerItems,
            searchBytes: searchBytes, searchRanges: searchRanges, searchMasks: searchMasks,
            fuzzyBytes: fuzzyBytes, placeRanges: placeRanges, itemPlaces: itemPlaces,
            nameRanks: ranks, indicesByNameRank: order)
    }

    /// Updates only tile appearance fields on `updated` (same count, order and searchable text),
    /// reusing every precomputed search buffer and name rank.
    func replacingItemsPreservingSearch(_ updated: [ItemSummary]) -> VaultSnapshot {
        var signingInGroups: [ItemSummary.ID: [ItemSummary]] = [:]
        var linkingGroups: [ItemSummary.ID: [ItemSummary]] = [:]
        var initialPicker: [ItemSummary] = []
        initialPicker.reserveCapacity(min(updated.count, 200))
        for item in updated {
            if !item.isArchived {
                if initialPicker.count < 200 { initialPicker.append(item) }
                if !item.signInLogin.isEmpty {
                    signingInGroups[item.signInLogin, default: []].append(item)
                }
            }
            if !item.related.isEmpty {
                var seenTargets: Set<String> = []
                for rel in item.related where rel.login != item.id && seenTargets.insert(rel.login).inserted {
                    linkingGroups[rel.login, default: []].append(item)
                }
            }
        }
        for key in signingInGroups.keys {
            signingInGroups[key]?.sort {
                $0.name.localizedStandardCompare($1.name) == .orderedAscending
            }
        }
        for key in linkingGroups.keys {
            linkingGroups[key]?.sort {
                ($0.isArchived ? 1 : 0, $0.name.localizedLowercase)
                    < ($1.isArchived ? 1 : 0, $1.name.localizedLowercase)
            }
        }
        return VaultSnapshot(
            items: updated, itemIndexByID: itemIndexByID, signingInByID: signingInGroups,
            linkingByID: linkingGroups, archivedFolders: archivedFolders,
            nonEmptyFolders: nonEmptyFolders, hasSharedWithMe: hasSharedWithMe,
            hasStandaloneArchived: hasStandaloneArchived, initialPickerItems: initialPicker,
            searchBytes: searchBytes, searchRanges: searchRanges, searchMasks: searchMasks,
            fuzzyBytes: fuzzyBytes, placeRanges: placeRanges, itemPlaces: itemPlaces,
            nameRanks: nameRanks, indicesByNameRank: indicesByNameRank)
    }
}

/// The app's state and actions, shared by the main window and the menu bar panel. The Rust
/// `Vault` does the real work; every call into it runs off the main thread because it may
/// wait on the network or disk.
@MainActor
@Observable
final class AppModel {
    enum Phase: Equatable {
        /// This Mac isn't set up yet.
        case welcome
        case working(String)
        case locked
        case unlocked
    }

    /// The welcome screen's page: the choices, or the form for one.
    enum WelcomePage: Hashable {
        case start, join, setUp, addThisMac, recover, recoverWithHelp
        /// After a form: how this Mac will unlock, then setting it up as the form says.
        indirect case unlock(WelcomePage)

        /// Where the page's Back button goes; the choices have none.
        var back: WelcomePage? {
            switch self {
            case .start: nil
            case .join, .setUp, .addThisMac, .recover: .start
            case .recoverWithHelp: .recover
            case .unlock(let form): form
            }
        }
    }

    /// The choices, unless a Debug build was launched with `-welcome` and a page: `join`,
    /// `setup`, `add`, `recover` or `recover-help`.
    private static var initialWelcomePage: WelcomePage {
        #if DEBUG
        let arguments = CommandLine.arguments
        if let index = arguments.firstIndex(of: "-welcome"), index + 1 < arguments.count {
            switch arguments[index + 1] {
            case "join": return .join
            case "setup": return .setUp
            case "add": return .addThisMac
            case "recover": return .recover
            case "recover-help": return .recoverWithHelp
            default: break
            }
        }
        #endif
        return .start
    }

    /// What the main window shows, chosen in its sidebar or the View menu.
    enum Section: Hashable {
        case allLogins
        /// Logins shared with you one by one, outside your folders.
        case sharedWithMe
        case folder(String)
        /// Several folders selected together in the sidebar (⌘- or ⇧-click), as Mail's
        /// mailboxes can be: their logins, together.
        case folders(Set<String>)
        /// Your logins in no folder; ones shared with you one by one are in Shared with Me.
        case noFolder
        /// Logins whose passwords someone who lost access may still know.
        case toChange
        /// Logins you can change whose password is weak, reused or over a year old.
        case health
        /// Logins deleted in the last 30 days, which can still be brought back.
        case recentlyDeleted
        /// Logins whose accounts are no longer in use, closed or blocked, kept as they were.
        /// They show here only.
        case archive
        case people
        case groups

        /// The folder, if this is one.
        var folderName: String? {
            if case .folder(let name) = self { return name }
            return nil
        }

        /// The folders shown: one, several or none.
        var folderNames: Set<String> {
            switch self {
            case .folder(let name): [name]
            case .folders(let names): names
            default: []
            }
        }
    }

    /// The sheet the main window shows, if any.
    enum Sheet: Identifiable {
        case history(ItemSummary)
        case deleteLogin(ItemSummary)
        /// Several selected logins, deleted at once.
        case deleteLogins([ItemSummary])
        /// One login or several, archived once asked why.
        case archiveLogins([ItemSummary])
        /// A folder archived as a whole, with its logins and the folders inside it.
        case archiveFolder(String)
        case shareLogin(ItemSummary)
        /// Several selected logins, shared at once with a person or a group.
        case shareLogins([ItemSummary])
        /// A new folder, or one inside another.
        case newFolder(inside: String?)
        case renameFolder(String)
        /// Asks before deleting folders, one or several, saying what goes with them.
        case deleteFolders([String])
        case share(folder: String?, user: User?)
        /// Shares one of your folders with a group, from the group's page.
        case shareWithGroup(GroupSummary)
        /// Who is in a folder, with their roles; managers change them here.
        case manageFolder(String)
        /// The owner removes someone from the team.
        case removeUser(User)
        /// Adding another device to this account from this Mac.
        case addDevice
        /// A new name for one of this account's devices, this Mac or another.
        case renameDevice(AccountDevice)
        case invite
        case approve(User)
        /// After joining: the fingerprint to read to the owner.
        case fingerprint
        /// After joining with an invite's key: the owner's Keystead approves this account.
        case joined
        /// The recovery kit; right after setup it first explains why it matters.
        case recoveryKit(afterSetup: Bool)
        /// Changing the Recovery Kit, then the new kit.
        case changeKit
        /// The new kit of a change of the kit started on this Mac, while it waits.
        case newRecoveryKit
        case signOut
        case newGroup
        /// Importing logins from a Passbolt export, or a KeePass or KeePassXC file, already
        /// chosen in the Open panel (`chooseFileToImport`).
        case importLogins(URL)
        /// Exporting every login you can open to an encrypted KeePass file.
        case exportLogins
        case addToGroup(GroupSummary)
        case renameGroup(GroupSummary)
        /// The owner helps someone who lost every device and their Recovery Kit.
        case helpRecover(User)
        /// Logins in Recently Deleted being deleted for good: how far, and Stop.
        case purgingDeleted
        /// Several logins in Recently Deleted being recovered: how far, and Stop.
        case recoveringDeleted

        var id: String {
            switch self {
            case .history(let item): "history-\(item.id)"
            case .deleteLogin(let item): "delete-\(item.id)"
            case .deleteLogins(let items): "delete-\(items.map(\.id).joined(separator: ","))"
            case .archiveLogins(let items): "archive-\(items.map(\.id).joined(separator: ","))"
            case .archiveFolder(let folder): "archive-folder-\(folder)"
            case .shareLogin(let item): "share-login-\(item.id)"
            case .shareLogins(let items): "share-logins-\(items.map(\.id).joined(separator: ","))"
            case .newFolder(let parent): "new-folder-\(parent ?? "")"
            case .renameFolder(let folder): "rename-folder-\(folder)"
            case .deleteFolders(let folders): "delete-folders-\(folders.joined(separator: "\n"))"
            case .share(let folder, let user): "share-\(folder ?? "")-\(user?.userId ?? 0)"
            case .shareWithGroup(let group): "share-with-group-\(group.id)"
            case .manageFolder(let folder): "manage-\(folder)"
            case .removeUser(let user): "remove-user-\(user.userId)"
            case .addDevice: "add-device"
            case .renameDevice(let device): "rename-device-\(device.deviceId)"
            case .invite: "invite"
            case .approve(let user): "approve-\(user.userId)"
            case .fingerprint: "fingerprint"
            case .joined: "joined"
            case .recoveryKit: "recovery-kit"
            case .changeKit: "change-kit"
            case .newRecoveryKit: "new-recovery-kit"
            case .signOut: "sign-out"
            case .newGroup: "new-group"
            case .importLogins: "import-logins"
            case .exportLogins: "export-logins"
            case .addToGroup(let group): "add-to-group-\(group.id)"
            case .renameGroup(let group): "rename-group-\(group.id)"
            case .helpRecover(let user): "help-recover-\(user.userId)"
            case .purgingDeleted: "purging-deleted"
            case .recoveringDeleted: "recovering-deleted"
            }
        }
    }

    private(set) var phase: Phase
    var welcomePage = AppModel.initialWelcomePage {
        didSet {
            if welcomePage != oldValue { noteWelcomePage(after: oldValue) }
        }
    }
    /// The welcome pages gone back from, the next one forward last.
    private var pagesAhead: [WelcomePage] = []
    /// Counts the welcome pages shown, so what waited on something can tell if its page was
    /// left.
    @ObservationIgnored private(set) var welcomePagesShown = 0
    /// Goes up when Forward goes on from a form, whose fields only the window has.
    private(set) var goesOnFromForm = 0
    private(set) var identity: Identity?
    /// A sync is under way.
    private(set) var isSyncing = false
    /// A sync has finished since unlocking, so an empty list really is empty rather than
    /// not fetched yet (on a new Mac, before the first sync).
    private(set) var hasSynced = false
    /// Another sync was asked for during this one; it runs right after.
    @ObservationIgnored private var syncAgain = false
    @ObservationIgnored private var lastSync: ContinuousClock.Instant?
    /// The last sync couldn't reach the server, or the server refused it.
    @ObservationIgnored private var lastSyncFailed = false
    @ObservationIgnored private var autoSyncTask: Task<Void, Never>?
    @ObservationIgnored private var activationObserver: NSObjectProtocol?
    @ObservationIgnored private var snapshot = VaultSnapshot.empty
    @ObservationIgnored private var applyingSnapshot = false
    @ObservationIgnored private var fuzzyScratch = FuzzyMatch.Scratch()
    @ObservationIgnored private var cachedAbilities: LocalAbilities?
    private(set) var items: [ItemSummary] = [] {
        didSet {
            if !applyingSnapshot {
                snapshot = VaultSnapshot.build(items: items)
                archivedFolders = snapshot.archivedFolders
            }
            itemsRevision += 1
            checkEditingItemStillPresent()
        }
    }
    /// Goes up each time `items` changes, for what's worked out from it to know it's stale.
    private(set) var itemsRevision = 0
    /// The folders archived as a whole, by name, as the core works them out from `items`:
    /// shown in Archive in the sidebar, with the folders inside them, not under Folders.
    private(set) var archivedFolders: Set<String> = []
    /// The menu bar panel's last results, worked out once per search as it's drawn.
    @ObservationIgnored private var pickerMemo: (query: String, revision: Int, results: [ItemSummary])?
    @ObservationIgnored private var listMemo: (
        query: String, section: Section, itemsRev: Int, toChangeRev: Int, healthRev: Int,
        results: [ItemSummary]
    )?
    @ObservationIgnored private var archivedListMemo: (
        section: Section, itemsRev: Int, results: [ItemSummary]
    )?
    private(set) var folders: [String] = []
    /// Your role in each folder, by name.
    private(set) var folderRoles: [String: Role] = [:]
    /// Each folder's ID, by name: what's kept on disk about a folder, since names are
    /// encrypted.
    private(set) var folderIDs: [String: String] = [:]
    private(set) var users: [User] = [] {
        didSet {
            userByID = Dictionary(users.map { ($0.userId, $0) }, uniquingKeysWith: { a, _ in a })
        }
    }
    @ObservationIgnored private var userByID: [Int64: User] = [:]
    /// The team's groups, by name.
    private(set) var groups: [GroupSummary] = []
    /// Passwords to change: who lost access to which logins you can change, most recent
    /// first.
    private(set) var toChange: [ToChange] = [] {
        didSet {
            toChangeByItem = Dictionary(grouping: toChange, by: \.itemId)
            toChangeRevision += 1
        }
    }
    private(set) var toChangeRevision = 0
    /// `toChange` by login, for the list and each login's page.
    private(set) var toChangeByItem: [String: [ToChange]] = [:]

    private func checkEditingItemStillPresent() {
        // The login being edited is gone (deleted, or access removed, by someone else):
        // there's nothing left to save, or to ask about. A new one isn't there yet.
        if let editing = editingItemID, editing != Self.newLoginID,
           snapshot.itemIndexByID[editing] == nil
        {
            stopEditing()
        }
    }

    private func applyBuiltSnapshot(_ built: VaultSnapshot) {
        let itemsChanged = items != built.items
        let archivedChanged = archivedFolders != built.archivedFolders
        snapshot = built
        if archivedChanged { archivedFolders = built.archivedFolders }
        if itemsChanged {
            applyingSnapshot = true
            items = built.items
            applyingSnapshot = false
        } else if archivedChanged {
            itemsRevision += 1
        }
    }

    private func applyTileUpdates(_ updated: [ItemSummary]) {
        snapshot = snapshot.replacingItemsPreservingSearch(updated)
        applyingSnapshot = true
        items = updated
        applyingSnapshot = false
    }

    /// O(1) lookup of a saved login by ID.
    func item(id: ItemSummary.ID) -> ItemSummary? {
        snapshot.itemIndexByID[id].map { snapshot.items[$0] }
    }

    /// O(1) lookup of a known user by ID.
    func user(id: Int64) -> User? {
        userByID[id]
    }

    /// Saved logins matching `ids`, preserving `items` order, in O(K log K) for small selections.
    func items(withIDs ids: Set<ItemSummary.ID>) -> [ItemSummary] {
        guard !ids.isEmpty else { return [] }
        if ids.count * 8 < snapshot.items.count {
            return ids.compactMap { snapshot.itemIndexByID[$0] }.sorted().map { snapshot.items[$0] }
        }
        return snapshot.items.filter { ids.contains($0.id) }
    }

    /// Logins in use that sign in through `itemID`, sorted by name.
    func signingInLogins(for itemID: ItemSummary.ID) -> [ItemSummary] {
        snapshot.signingInByID[itemID] ?? []
    }

    /// Logins that link to `item` (excluding ones `item` already links to), active first.
    func linkingLogins(for item: ItemSummary) -> [ItemSummary] {
        guard let candidates = snapshot.linkingByID[item.id], !candidates.isEmpty else { return [] }
        if item.related.isEmpty { return candidates }
        let outgoing = Set(item.related.map(\.login))
        return candidates.filter { !outgoing.contains($0.id) }
    }

    /// Whether `folder` or any folder inside it holds at least one login, in O(1).
    func hasLogins(inside folder: String) -> Bool {
        snapshot.nonEmptyFolders.contains(folder)
    }

    /// Whether Archive has any standalone archived logins outside archived folders, in O(1).
    var hasStandaloneArchivedLogins: Bool {
        snapshot.hasStandaloneArchived
    }

    /// Bounded initial rows for the menu bar panel before anything is typed.
    var pickerInitialItems: [ItemSummary] {
        snapshot.initialPickerItems
    }
    /// Reads an export file (.kdbx) with its passphrase, off the main thread.
    func readExport(_ file: Data, passphrase: String) async throws -> LoginExport {
        try await Task.detached { try LoginExport.read(file: file, passphrase: passphrase) }.value
    }

    /// Writes every login you can open to `url`, as a KeePass file encrypted with
    /// `passphrase` that only you can read, after Touch ID and a sync. Returns how many
    /// logins went in, and how many were left out.
    func exportLogins(to url: URL, passphrase: String) async throws -> (logins: UInt32, leftOut: UInt32) {
        _ = try await approve(reason: "export your logins")
        await refresh()
        let exported = try await perform { try $0.exportLogins(passphrase: passphrase) }
        // Only you can read it from the start. The Save panel already asked to replace a file
        // with that name.
        try? FileManager.default.removeItem(at: url)
        guard FileManager.default.createFile(
            atPath: url.path, contents: exported.data, attributes: [.posixPermissions: 0o600])
        else {
            throw CocoaError(.fileWriteUnknown, userInfo: [NSFilePathErrorKey: url.path])
        }
        return (exported.logins, exported.leftOut)
    }

    /// What importing would do; logins in no folder go into `unfiled`, or stay yours.
    func planImport(_ export: LoginExport, unfiled: String?) async throws -> ImportPreview {
        try await perform { try $0.planImport(export: export, unfiledFolder: unfiled) }
    }

    /// Imports what `planImport` showed, a batch at a time: the sheet shows how many have
    /// been, and Stop stops it after the batch under way.
    func runImport(_ export: LoginExport, unfiled: String?) async throws -> ImportResult {
        let relay = ProgressRelay { [weak self] done, total in
            // Not after it's over: the last report can arrive late.
            guard let self, self.jobProgress != nil else { return }
            self.jobProgress = ProgressCount(done: done, total: total)
        }
        jobProgress = ProgressCount(done: 0, total: 0)
        running = relay
        defer {
            running = nil
            jobProgress = nil
        }
        let result = try await perform {
            try $0.import(export: export, unfiledFolder: unfiled, progress: relay)
        }
        await refresh()
        return result
    }

    /// Logins deleted in the last 30 days that you can bring back, newest first.
    private(set) var recentlyDeleted: [DeletedLogin] = []
    /// The server keeps deleted logins for 30 days (0.9.0 and later); nil until it's asked.
    private(set) var keepsDeleted: Bool?
    /// The logins selected in Recently Deleted: one, or several to recover or delete at once
    /// (⌘-click, ⇧-click or ⌘A).
    var selectedDeletedIDs: Set<DeletedLogin.ID> = []
    /// The login selected in Recently Deleted, when it's just one.
    var selectedDeletedID: DeletedLogin.ID? {
        get { selectedDeletedIDs.count == 1 ? selectedDeletedIDs.first : nil }
        set { selectedDeletedIDs = newValue.map { [$0] } ?? [] }
    }
    /// The logins selected in Recently Deleted, in its order.
    var selectedDeleted: [DeletedLogin] {
        recentlyDeleted.filter { selectedDeletedIDs.contains($0.id) }
    }
    /// Logins to ask about deleting for good, from Delete All… or Delete…; Recently
    /// Deleted's list asks.
    var purgeAsked: [DeletedLogin]?
    /// The invites nobody has used yet, oldest first. Only the owner has any, and only
    /// from a server on 0.16.0 or later.
    private(set) var invites: [PendingInvitation] = []
    /// This account's devices, this Mac included.
    private(set) var devices: [AccountDevice] = []
    /// Whether the team takes devices without a security chip (0.55.0 and later), and who
    /// has one, for the owner; nil for anyone else and with an older server.
    private(set) var softwareDevices: SoftwareDevices?
    /// Why the device list couldn't be loaded, such as a server older than 0.2.0.
    private(set) var devicesProblem: String?
    /// A short note: why the last action failed, or what sync skipped.
    private(set) var message: String? {
        didSet {
            // Setting up that stops goes back to its form, whose fields the message is about.
            if message != nil, phase == .welcome, case .unlock(let form) = welcomePage {
                welcomePage = form
                pagesAhead = []
            }
        }
    }
    /// Who this Mac approved, as the owner, because they joined with an invite's key; shown
    /// until dismissed.
    private(set) var approvedNames: [String] = []
    /// The account's other devices added with its Recovery Kit since this Mac was added,
    /// that the person hasn't said were theirs, from the last sync: the kit's words alone
    /// add a device, so whoever has them may have.
    private(set) var kitDevices: [AccountDevice] = [] {
        didSet { onKitDevices?(kitDevices) }
    }
    /// Hears each new list of them, for a notification while the window isn't in front
    /// (see `KitAlerts`).
    @ObservationIgnored var onKitDevices: (([AccountDevice]) -> Void)?
    /// A change of this account's Recovery Kit while it waits, from the last sync.
    private(set) var kitChange: KitChange?
    /// The change of the kit started on this Mac is done, until dismissed: the old kit
    /// opens nothing now, and the account's other devices were signed out.
    private(set) var kitChanged = false
    /// A change of this account's kit, started on this Mac or another device, ended without
    /// being done, until dismissed: the new kit from it opens nothing.
    private(set) var kitChangeEnded: KitChangeEnded?
    /// The Recovery Kit typed is being checked with its server.
    private(set) var checkingKit = false
    /// The team's owner changed their Recovery Kit, until dismissed.
    private(set) var ownerChangeNotice: OwnerChangeNotice?
    /// After the owner's change of their kit: invites nobody had used, which stopped
    /// working, until dismissed.
    private(set) var revokedInvites: [String] = []

    /// This Mac's profile, for asking while locked which devices the kit added; nil before
    /// it's set up.
    var profilePath: String? {
        #if DEBUG
        if isDemo { return nil }
        #endif
        return store.isEnrolled ? store.profileURL.path : nil
    }
    /// The warning about a server at an http:// address was dismissed, until the next unlock.
    private(set) var hidesPlainHTTPNotice = false
    /// The login something was last copied from, while the notice about it shows.
    private(set) var copiedName: String?
    /// What was copied for `copiedName`: "password", "username", "one-time code"...
    private(set) var copiedWhat = "password"
    /// Whether `copiedWhat` is a secret, cleared from the clipboard after 30 seconds.
    private(set) var copiedClears = true
    /// The login `copiedName` is, for showing it copied on its row.
    private(set) var copiedItemID: ItemSummary.ID?
    /// When the clipboard clears what was copied, if it's a secret.
    private(set) var copiedUntil: Date?
    /// The logins copied from lately, newest first, for the menu bar panel's Recent. Only
    /// in memory: kept while Keystead locks, gone when it quits.
    private(set) var recentItemIDs: [ItemSummary.ID] = []
    /// How many logins Recent keeps.
    static let recentCount = 5
    /// The logins copied from lately that are still here and in use, newest first: Recent, in
    /// the menu bar panel and in quick search before anything is typed.
    var recentItems: [ItemSummary] {
        recentItemIDs.compactMap { id in
            guard let login = item(id: id), !login.isArchived else { return nil }
            return login
        }
    }
    /// Goes up each time the logins are reloaded from this Mac's copy, so views that show
    /// something decrypted (like a one-time code) know to fetch it again.
    private(set) var localRevision = 0
    /// The sheet over the main window. One asked for while a login is edited in place ends
    /// the editing first, asking whether to save any changes (see `leaving`).
    var sheet: Sheet? {
        get { shownSheet }
        set {
            guard let newValue, editingItemID != nil else {
                shownSheet = newValue
                return
            }
            afterEditing { self.shownSheet = newValue }
        }
    }
    private var shownSheet: Sheet?
    /// The login being edited in place in the detail pane, as Passwords and Contacts edit:
    /// its rows become fields until Cancel or Save. Nil while none is.
    private(set) var editingItemID: ItemSummary.ID?
    /// Editing started from Change Password…: the password field takes the focus.
    private(set) var editingPassword = false
    /// The login being edited differs from how it was saved, as its editor says.
    var editingChanged = false
    /// Clicking away from a login edited with changes, or asking for something else, such
    /// as a sheet: its editor asks whether to save them, as a document's window does when
    /// it closes. Save or Don't Save ends the editing and goes on with `then`; Cancel calls
    /// `back`, which puts back a selection the click changed, and editing goes on.
    var leaving: Leaving? {
        // Answered: what's shown now is a step (see `noteVisit`).
        didSet { if leaving == nil { noteVisitSoon() } }
    }

    struct Leaving {
        var then: () -> Void = {}
        var back: () -> Void = {}
    }

    /// Edits a login in place, selecting it; with `password`, ready to change its password.
    /// One edited already, with changes, is asked about first.
    func startEditing(_ item: ItemSummary, password: Bool = false) {
        guard item.role != .view, item.id != editingItemID else { return }
        afterEditing { [self] in
            selectedItemID = item.id
            editingPassword = password
            editingItemID = item.id
        }
    }

    /// A login being added, before it's saved: at the top of the list, selected, its page
    /// edited in place as any other's, as Contacts adds a card. Gone on Cancel, on leaving it
    /// unchanged or with Don't Save, and once saved.
    private(set) var newLogin: ItemSummary?
    /// The new login's id: not one a saved login can have.
    static let newLoginID = "new-login"
    /// What was selected before a new login was started, put back if it's dropped.
    @ObservationIgnored private var selectedBeforeNewLogin: Set<ItemSummary.ID> = []
    /// The name and URL typed into the new login so far, for its row in the list, which
    /// follows them as Contacts' new card does.
    var newLoginName = ""
    var newLoginURL = ""
    /// The login the new one is a copy of, after Duplicate: what its page starts with.
    private(set) var newLoginCopying: ItemSummary?
    /// New with each new login started, so its page starts afresh even straight after
    /// another's, which has the same id.
    private(set) var newLoginStart = UUID()

    /// The login the detail pane edits: a saved one, or the new one.
    var editedItem: ItemSummary? {
        guard let id = editingItemID else { return nil }
        if let newLogin, newLogin.id == id { return newLogin }
        return item(id: id)
    }

    /// Where a login added from the list shown goes: the folder it shows (`.some(nil)` for
    /// none, as yours alone), or nil where a new one wouldn't show up: To Change, Password
    /// Health, Shared with Me, several folders, a folder you can only view.
    var newLoginPlace: String?? {
        switch section ?? .allLogins {
        case .allLogins, .noFolder: .some(nil)
        case .folder(let folder):
            folderRoles[folder] == .view || archivedFolder(containing: folder) != nil ? nil : .some(folder)
        default: nil
        }
    }

    /// Starts a new login in `folder`, or with none as yours alone, in the list that shows
    /// it: this one if it can, or that folder's, or All Logins. With `copying`, it starts
    /// as a copy of that login (see `duplicate`).
    func startNewLogin(in folder: String?, copying source: ItemSummary? = nil) {
        afterEditing { [self] in
            // Empty: what its page counts as changed against, so a copy can be saved as it is.
            let new = ItemSummary(
                id: Self.newLoginID, folder: folder, name: "", username: "", url: "", owner: nil,
                sharedWith: [], sharedWithGroups: [], sharedWithMe: false, role: .manage,
                hasOneTimeCode: false, fields: [], description: "", passwordLabel: "",
                tileColor: "", tileIcon: "", tileImageId: "", signIn: "", signInName: "",
                signInLogin: "", archivedAt: nil, archiveReason: "", related: [])
            // A copy stays in the list it was made in where that list has it, as All Logins
            // and its folder's do.
            let stays = newLoginPlace == .some(folder)
                || (source != nil && shows(new, in: section ?? .allLogins))
            if !stays {
                // Started from elsewhere: in the folder's own list, which gets back what was
                // selected there if it's dropped.
                selectedBySection[section ?? .allLogins] = selectedItemIDs
                let place: Section = folder.map { .folder($0) } ?? .allLogins
                section = place
                let listed = Set(items(matching: "", in: place).map(\.id))
                selectedItemIDs = (selectedBySection[place] ?? []).intersection(listed)
            }
            selectedBeforeNewLogin = selectedItemIDs
            newLoginCopying = source
            newLoginStart = UUID()
            newLoginName = source.map { copyName(of: $0, in: folder) } ?? ""
            newLoginURL = source?.url ?? ""
            newLogin = new
            selectedItemIDs = [Self.newLoginID]
            editingPassword = false
            editingItemID = Self.newLoginID
        }
    }

    /// Duplicate (⌘D), as Finder's: a new login with everything `item` has, from its
    /// password to its icon, named "… copy", in its folder, or yours alone where you can't
    /// add to that folder. Nothing is saved until Save, as for New Login, and it's shared
    /// only as its folder is: not with whoever `item` was shared with directly.
    func duplicate(_ item: ItemSummary) {
        guard item.id != Self.newLoginID else { return }
        let folder = item.folder.flatMap { folder in
            folderRoles[folder] == .view || archivedFolder(containing: folder) != nil ? nil : folder
        }
        startNewLogin(in: folder, copying: item)
    }

    /// A copy's name, as Finder's: "Name copy", or "Name copy 2" and on where a login in
    /// the same place has that one.
    func copyName(of item: ItemSummary, in folder: String?) -> String {
        let taken = Set(items.filter { $0.folder == folder }.map(\.name))
        let first = "\(item.name) copy"
        guard taken.contains(first) else { return first }
        var number = 2
        while taken.contains("\(first) \(number)") { number += 1 }
        return "\(first) \(number)"
    }

    /// New Login (⌘N): in the list shown, or in All Logins where one can't go there.
    func startNewLoginHere() {
        startNewLogin(in: newLoginPlace ?? nil)
    }

    /// Does `next` once no login is edited: at once if none is, or the one that is has no
    /// changes (editing just ends); otherwise after its editor asks whether to save them.
    func afterEditing(_ next: @escaping () -> Void) {
        guard editingItemID != nil else { return next() }
        if editingChanged {
            leaving = Leaving(then: next)
        } else {
            stopEditing()
            next()
        }
    }

    /// After a click selected something else while a login is edited: editing ends, or with
    /// changes, the editor stays up and asks first, and `back` undoes the click on Cancel.
    private func clickedAway(back: @escaping () -> Void) {
        guard editingItemID != nil else { return }
        if editingChanged {
            leaving = Leaving(back: back)
        } else {
            stopEditing()
        }
    }

    /// Selects logins in the list as a click there does, leaving one being edited (see
    /// `clickedAway`) unless it's still the one selected.
    func selectInList(_ ids: Set<ItemSummary.ID>) {
        let before = selectedItemIDs
        selectedItemIDs = ids
        // None, after a click below the last login: none comes back either, as Password
        // Health's does once its check is done.
        if ids.isEmpty { selectedBySection[section ?? .allLogins] = [] }
        guard ids != before, let editing = editingItemID, ids != [editing] else { return }
        clickedAway { [self] in selectedItemIDs = before }
    }

    /// Shows a note at the bottom of the window, as for a sync's outcome.
    func say(_ note: String) {
        message = note
    }

    /// Ends editing in place: after Save, or to put things back as they were.
    func stopEditing() {
        editingItemID = nil
        editingPassword = false
        editingChanged = false
        leaving = nil
        // A new login not saved goes, and what was selected comes back, unless a click
        // selected something else.
        if newLogin != nil {
            newLogin = nil
            newLoginCopying = nil
            if selectedItemIDs == [Self.newLoginID] {
                selectedItemIDs = selectedBeforeNewLogin
            }
        }
    }

    /// The sidebar's selected rows: one, or several folders.
    private(set) var sidebarSelection: Set<Section> = [.allLogins] {
        willSet { selectionLeft = (section ?? .allLogins, selectedItemIDs) }
        didSet { noteVisitSoon() }
    }

    /// The list left when the sidebar's selection last changed, with the logins it had
    /// selected just then: what it gets back on returning (see `VaultView`), even when a
    /// login elsewhere is selected in the same go, as following a link to one does.
    @ObservationIgnored private(set) var selectionLeft: (section: Section, logins: Set<ItemSummary.ID>)?

    /// What the main window shows: the row selected in the sidebar, or with several folders
    /// selected, `.folders` of them all.
    var section: Section? {
        get {
            if sidebarSelection.count > 1 {
                return .folders(Set(sidebarSelection.compactMap(\.folderName)))
            }
            return sidebarSelection.first
        }
        set {
            switch newValue {
            case .folders(let names)?: sidebarSelection = Set(names.map { .folder($0) })
            case let one?: sidebarSelection = [one]
            case nil: sidebarSelection = []
            }
            // A folder shown, such as one just made inside another, shows in the sidebar.
            for name in newValue?.folderNames ?? [] { reveal(folder: name) }
        }
    }

    /// Selects rows in the sidebar as a click there does. Folders can be selected together;
    /// any other row goes alone, so ⌘-clicking People with folders selected shows People.
    /// A login being edited is left (see `clickedAway`); Cancel brings back the rows and the
    /// logins selected before.
    func selectInSidebar(_ rows: Set<Section>) {
        var rows = rows
        if rows.count > 1 && rows.contains(where: { $0.folderName == nil }) {
            let added = rows.subtracting(sidebarSelection)
            if let other = added.first(where: { $0.folderName == nil }) {
                rows = [other]
            } else {
                rows = rows.filter { $0.folderName != nil }
            }
        }
        let before = (rows: sidebarSelection, logins: selectedItemIDs)
        sidebarSelection = rows
        guard rows != before.rows else { return }
        clickedAway { [self] in
            sidebarSelection = before.rows
            selectedItemIDs = before.logins
        }
    }

    /// Unselects folders that are gone (deleted, renamed, or access removed), showing All
    /// Logins if none is left.
    private func unselect(folders gone: (String) -> Bool) {
        let kept = sidebarSelection.filter { $0.folderName.map { !gone($0) } ?? true }
        if kept != sidebarSelection {
            sidebarSelection = kept.isEmpty ? [.allLogins] : kept
        }
    }

    /// The folders selected in the sidebar, sorted: one, several or none.
    var selectedFolders: [String] {
        sidebarSelection.compactMap(\.folderName)
            .sorted { $0.localizedStandardCompare($1) == .orderedAscending }
    }

    /// Unselects folders this Mac no longer has.
    func unselectGoneFolders() {
        let known = Set(folders).union(folderLevels)
        unselect { !known.contains($0) }
    }

    /// Levels the sidebar shows that aren't folders: "Clients" when only "Clients / Acme"
    /// is one, as imports before 0.23.0 left. They show and open as folders; a login or
    /// folder put in one makes it a folder, yours.
    var folderLevels: Set<String> {
        let known = Set(folders)
        var levels = Set<String>()
        for name in folders {
            let parts = name.components(separatedBy: FolderNode.separator)
            for depth in 1..<max(parts.count, 1) {
                let above = parts.prefix(depth).joined(separator: FolderNode.separator)
                if !known.contains(above) { levels.insert(above) }
            }
        }
        return levels
    }

    /// Where a login or folder can go: the folders and levels, sorted.
    var folderChoices: [String] {
        (folders + folderLevels).sorted()
    }
    /// The logins selected in the main window's list: usually one, or several to delete
    /// at once (⌘-click, ⇧-click or ⌘A).
    var selectedItemIDs: Set<ItemSummary.ID> = [] {
        // A login shown is a step of Back and Forward's history.
        didSet { noteVisitSoon() }
    }
    /// The logins last selected in each sidebar row that lists logins, brought back on
    /// returning to it (see `VaultView`).
    @ObservationIgnored var selectedBySection: [Section: Set<ItemSummary.ID>] = [:]
    /// Where each sidebar row's list was last scrolled to, for returning to it: the row at
    /// its top, and how far down that row.
    @ObservationIgnored var scrolledBySection: [Section: (row: Int, down: CGFloat)] = [:]
    /// The login selected in the main window's list, when it's just one.
    var selectedItemID: ItemSummary.ID? {
        get { selectedItemIDs.count == 1 ? selectedItemIDs.first : nil }
        set { selectedItemIDs = newValue.map { [$0] } ?? [] }
    }
    var selectedUserID: User.ID?
    /// An invite selected under People instead of a person.
    var selectedInviteID: PendingInvitation.ID?
    var selectedGroupID: GroupSummary.ID?
    /// The menu bar panel's search.
    var search = ""

    private var vault: Vault?
    /// The unlocked vault's device key; see `lockToSignInAgain`.
    private var signer: SecureEnclaveSigner?
    /// Why Keystead locked itself, shown on the lock screen until the next unlock.
    private(set) var lockNote: String?
    private let store = DeviceStore()
    /// Where copies go: the clipboard, or with `-snapshot` one of the app's own, so testing
    /// never touches what the user has copied.
    static let pasteboard: NSPasteboard = {
        #if DEBUG
        if CommandLine.arguments.contains("-snapshot") {
            return NSPasteboard(name: NSPasteboard.Name("io.github.elquimista.Keystead.snapshots"))
        }
        #endif
        return .general
    }()
    private let clipboard = SecureClipboard(pasteboard: AppModel.pasteboard)
    private var copiedNoticeTask: Task<Void, Never>?
    /// What `message` says about a login that had nothing to copy, gone once something is.
    @ObservationIgnored private var nothingCopied: String?
    /// Whether a newer Keystead is out.
    let updates = Updates()
    #if DEBUG
    /// Demo mode: made-up data, no vault and no Touch ID.
    private(set) var isDemo = false
    /// The demo's Delete Folder sheet starts with the folders inside ticked, for snapshots.
    @ObservationIgnored var demoDeletesInside = false
    /// Puts back the demo's data that `showDemoLocked` locked away.
    @ObservationIgnored private var demoUnlock: (() -> Void)?
    /// A sheet for the demo's Settings window to open, for snapshots.
    var demoSettingsSheet: SettingsView.AccountSheet?
    /// A welcome choice shown as if the pointer were over it, for snapshots.
    var demoHoveredChoice: String?
    /// The setup pages' unlock choice, set for snapshots: a Keystead password or not.
    var demoUnlocksWithPassword: Bool?
    /// Notes shown, in the login pane and its editor, for snapshots.
    var demoShowsNotes = false
    /// How many sidebar rows take dropped logins, and whether the last drop was taken, for
    /// snapshots.
    /// The demo with these folders, all yours, and open.
    func showDemoFolders(_ names: [String]) {
        folders = names.sorted()
        folderIDs = Dictionary(uniqueKeysWithValues: folders.enumerated().map { ($1, "demo-tree-\($0)") })
        folderRoles = Dictionary(uniqueKeysWithValues: folders.map { ($0, .manage) })
        items = items.map { var item = $0; if item.folder != nil { item.folder = folders.first }; return item }
        expandedFolders = Set(folders)
    }
    /// Between a demo folder moving and what's open following it.
    @ObservationIgnored var demoMoveGap: Duration = .zero
    @ObservationIgnored var demoDropTargets = 0
    @ObservationIgnored var demoDropTaken = false
    /// How long the demo's server takes over each login moved, for snapshots of one moving.
    @ObservationIgnored var demoMoveDelay: Duration = .zero
    /// How long the demo's password health check takes, for snapshots of opening Password
    /// Health while one runs.
    @ObservationIgnored var demoHealthDelay: Duration = .zero
    /// Whether the demo's server is older than 0.24.0, keeping ignored findings on this Mac
    /// only, for snapshots.
    @ObservationIgnored var demoSettingsOnlyHere = false
    /// The editor opens with its tile's colour and icon picker showing, for snapshots.
    @ObservationIgnored var demoShowsTilePicker = false
    /// The tile picker fetches the website's icon, as Use Website Icon would, for snapshots.
    var demoUsesWebsiteIcon = false
    /// The demo's website icon: a made-up mark, drawn here as a site's icon would be.
    nonisolated static let demoWebsiteIcon: Data = {
        let size = 64
        let image = NSImage(size: NSSize(width: size, height: size), flipped: false) { rect in
            NSColor(srgbRed: 0.15, green: 0.45, blue: 0.95, alpha: 1).setFill()
            NSBezierPath(ovalIn: rect.insetBy(dx: 6, dy: 6)).fill()
            let text = NSAttributedString(string: "b", attributes: [
                .font: NSFont.systemFont(ofSize: 34, weight: .heavy), .foregroundColor: NSColor.white,
            ])
            let textSize = text.size()
            text.draw(at: NSPoint(x: rect.midX - textSize.width / 2, y: rect.midY - textSize.height / 2))
            return true
        }
        guard let tiff = image.tiffRepresentation, let bitmap = NSBitmapImageRep(data: tiff),
              let png = bitmap.representation(using: .png, properties: [:]) else { return Data() }
        return png
    }()
    /// How long the demo's server takes to restore a version, for snapshots of one under way.
    @ObservationIgnored var demoRestoreDelay: Duration = .zero
    /// The tile picker takes a pasted picture, as the square would, for snapshots.
    var demoPastesPicture = false
    /// The pane shown with several selected looks as it does while a picture is dragged
    /// over it, for snapshots.
    var demoShowsDropTarget = false
    /// A made-up picture of the user's own, as one pasted for a site that won't give its icon.
    nonisolated static let demoPicture: Data = {
        let size = 64
        let image = NSImage(size: NSSize(width: size, height: size), flipped: false) { rect in
            NSColor(srgbRed: 0.1, green: 0.38, blue: 0.95, alpha: 1).setFill()
            rect.fill()
            let config = NSImage.SymbolConfiguration(pointSize: 34, weight: .semibold)
                .applying(.init(paletteColors: [.white]))
            if let symbol = NSImage(systemSymbolName: "shippingbox.fill", accessibilityDescription: nil)?
                .withSymbolConfiguration(config)
            {
                let box = symbol.size
                symbol.draw(in: NSRect(
                    x: rect.midX - box.width / 2, y: rect.midY - box.height / 2,
                    width: box.width, height: box.height))
            }
            return true
        }
        guard let tiff = image.tiffRepresentation, let bitmap = NSBitmapImageRep(data: tiff),
              let png = bitmap.representation(using: .png, properties: [:]) else { return Data() }
        return png
    }()
    /// How long the demo takes to fetch a site's icon or reset a tile, for snapshots of
    /// several changing.
    @ObservationIgnored var demoIconDelay: Duration = .milliseconds(300)
    /// Restores the version History has picked, as its question's Restore would, for
    /// snapshots: SwiftUI's buttons aren't AppKit ones a snapshot can press.
    var demoRestoresPicked = false

    /// Shows the demo as if this Mac unlocked as `setting` says.
    func showDemoUnlockSetting(_ setting: UnlockSetting) {
        unlockSetting = setting
    }

    /// The demo's pictures, by person: Mo has one.
    @ObservationIgnored var demoAvatars: [Int64: Data] = [2: AppModel.demoMoPicture]
    /// The picture popover takes the demo picture, as Use My Mac's Picture would, for
    /// snapshots.
    var demoSetsPicture = false
    /// Your picture in the sidebar opens its popover, for snapshots.
    var demoShowsPicturePopover = false
    /// Opens Choose Another Login… from the editor's mailbox or account pop-up.
    var demoShowsLoginChooser = false
    /// Opens the list of logins from the editor's Add Related Login….
    var demoShowsRelatedChooser = false
    /// What Choose Another Login…'s list shows and has picked, by name, for snapshots.
    @ObservationIgnored var demoChooser = ""
    /// Goes up for each ↓ the menu bar panel should take, for snapshots.
    var demoPanelMoves = 0
    /// Goes up each time the menu bar panel's Open Keystead should be clicked, for snapshots.
    var demoPanelOpens = 0
    /// The login the menu bar panel has picked, by name, for snapshots to check its keys.
    var demoPanelPicked: String?

    /// Gives the demo's owner a picture, or takes it away.
    func showDemoAvatar(_ png: Data?) {
        let me: Int64 = 1
        demoAvatars[me] = png
        if let png { Pictures.shared.keep(png, as: tileImageId(png: png)) }
        users = users.map { user in
            var user = user
            if user.userId == me { user.avatarId = png.map { tileImageId(png: $0) } ?? "" }
            return user
        }
    }

    /// Mo's made-up picture in the demo.
    nonisolated static let demoMoPicture: Data = {
        let size = 128
        let image = NSImage(size: NSSize(width: size, height: size), flipped: false) { rect in
            NSGradient(colors: [
                NSColor(srgbRed: 0.3, green: 0.75, blue: 0.55, alpha: 1),
                NSColor(srgbRed: 0.1, green: 0.45, blue: 0.6, alpha: 1),
            ])?.draw(in: rect, angle: -70)
            let config = NSImage.SymbolConfiguration(pointSize: 80, weight: .regular)
                .applying(.init(paletteColors: [.white.withAlphaComponent(0.9)]))
            if let symbol = NSImage(systemSymbolName: "person.fill", accessibilityDescription: nil)?
                .withSymbolConfiguration(config)
            {
                symbol.draw(in: NSRect(
                    x: rect.midX - symbol.size.width / 2, y: 4,
                    width: symbol.size.width, height: symbol.size.height))
            }
            return true
        }
        guard let tiff = image.tiffRepresentation, let bitmap = NSBitmapImageRep(data: tiff),
              let png = bitmap.representation(using: .png, properties: [:]) else { return Data() }
        return png
    }()

    /// Puts the demo's logins back as they were, for snapshots after changing them.
    func showDemoItems(_ items: [ItemSummary]) {
        self.items = items
    }

    /// Sets the logins copied lately, for snapshots of Recent without copying anything.
    func showDemoRecent(_ ids: [ItemSummary.ID]) {
        recentItemIDs = ids
    }

    /// Gives a demo login a saved website icon, or takes it away, for snapshots.
    func showDemoWebsiteIcon(_ shown: Bool, on itemID: ItemSummary.ID) {
        guard let index = items.firstIndex(where: { $0.id == itemID }) else { return }
        items[index].tileImageId = shown ? "demo" : ""
    }

    /// Logins that sign in without a password, for snapshots: Design tool with Google,
    /// through the Ops Google account login; Issue tracker, shared by Mo, with a code or link
    /// sent to a mailbox whose login isn't shared with Olivia; Team chat with one sent to the Ops
    /// Google account's mailbox.
    static let demoSignInLogins: [ItemSummary] = [
        ItemSummary(
            id: "00000000-0000-4000-8000-000000000011", folder: "Production",
            name: "Design tool", username: "ops@example.com", url: "https://design.example.com",
            owner: nil, sharedWith: [], sharedWithGroups: ["Engineering"], sharedWithMe: false,
            role: .manage, hasOneTimeCode: false, fields: [],
            description: "Mockups and the brand kit.", passwordLabel: "", tileColor: "purple",
            tileIcon: "symbol:tools", tileImageId: "", signIn: "google", signInName: "Google",
            signInLogin: "00000000-0000-4000-8000-000000000013", archivedAt: nil, archiveReason: "", related: []),
        ItemSummary(
            id: "00000000-0000-4000-8000-000000000012", folder: nil,
            name: "Issue tracker", username: "ops@example.com", url: "https://tracker.example.com",
            owner: "Mo", sharedWith: [], sharedWithGroups: [], sharedWithMe: true,
            role: .view, hasOneTimeCode: false, fields: [], description: "", passwordLabel: "",
            tileColor: "green", tileIcon: "symbol:document", tileImageId: "", signIn: "email",
            signInName: "By email", signInLogin: "00000000-0000-4000-8000-0000000000ff", archivedAt: nil, archiveReason: "", related: []),
        ItemSummary(
            id: "00000000-0000-4000-8000-000000000014", folder: "Production",
            name: "Team chat", username: "ops@example.com", url: "https://chat.example.com",
            owner: nil, sharedWith: [], sharedWithGroups: [], sharedWithMe: false,
            role: .manage, hasOneTimeCode: false, fields: [], description: "", passwordLabel: "",
            tileColor: "pink", tileIcon: "symbol:chat", tileImageId: "", signIn: "email",
            signInName: "By email", signInLogin: "00000000-0000-4000-8000-000000000013", archivedAt: nil, archiveReason: "", related: []),
        ItemSummary(
            id: "00000000-0000-4000-8000-000000000013", folder: "Production",
            name: "Ops Google account", username: "ops@example.com",
            url: "https://accounts.google.com", owner: nil, sharedWith: [], sharedWithGroups: [],
            sharedWithMe: false, role: .manage, hasOneTimeCode: true, fields: [], description: "",
            passwordLabel: "", tileColor: "blue", tileIcon: "", tileImageId: "", signIn: "",
            signInName: "", signInLogin: "", archivedAt: nil, archiveReason: "", related: []),
    ]

    /// The VoIP account Bank's and AWS root's phone number is on, for snapshots of related
    /// logins.
    static let demoVoipLogin = ItemSummary(
        id: "00000000-0000-4000-8000-000000000031", folder: "Production",
        name: "VoIP line", username: "ops@example.com", url: "https://voip.example.com",
        owner: nil, sharedWith: [], sharedWithGroups: [], sharedWithMe: false,
        role: .manage, hasOneTimeCode: false, fields: [], description: "+1 555 0134", passwordLabel: "",
        tileColor: "teal", tileIcon: "symbol:phone", tileImageId: "", signIn: "",
        signInName: "", signInLogin: "", archivedAt: nil, archiveReason: "", related: [])

    /// The demo's logins with Bank, and AWS root, related to the VoIP line their codes are
    /// texted to, the VoIP line itself, and archived Old CRM, which was too, for snapshots.
    static func demoWithRelated(_ items: [ItemSummary]) -> [ItemSummary] {
        let phone = RelatedLogin(login: demoVoipLogin.id, label: "Phone number")
        var oldCRM = demoArchivedLogins[1]
        oldCRM.related = [phone]
        return items.map { item in
            var item = item
            if item.name == "Bank" || item.name == "AWS root" { item.related = [phone] }
            return item
        } + [demoVoipLogin, oldCRM]
    }

    /// Archived logins, for snapshots: accounts closed, blocked or ended. Old CRM keeps its
    /// website's icon, and Trial: Analytics an emoji, both in grey.
    static let demoArchivedLogins: [ItemSummary] = [
        ItemSummary(
            id: "00000000-0000-4000-8000-000000000021", folder: "Production",
            name: "Ad network", username: "ads@example.com", url: "https://ads.example.com",
            owner: nil, sharedWith: [], sharedWithGroups: [], sharedWithMe: false,
            role: .manage, hasOneTimeCode: false, fields: [], description: "", passwordLabel: "",
            tileColor: "yellow", tileIcon: "symbol:chart", tileImageId: "", signIn: "",
            signInName: "", signInLogin: "", archivedAt: 1_796_400_000,
            archiveReason: "Blocked by their admin", related: []),
        ItemSummary(
            id: "00000000-0000-4000-8000-000000000022", folder: "Production",
            name: "Old CRM", username: "ops@example.com", url: "https://crm.example.com",
            owner: nil, sharedWith: ["Mo"], sharedWithGroups: [], sharedWithMe: false,
            role: .manage, hasOneTimeCode: false, fields: [], description: "", passwordLabel: "",
            tileColor: "teal", tileIcon: "symbol:people", tileImageId: "demo", signIn: "",
            signInName: "", signInLogin: "", archivedAt: 1_796_400_000,
            archiveReason: "Account closed", related: []),
        ItemSummary(
            id: "00000000-0000-4000-8000-000000000023", folder: nil,
            name: "Trial: Analytics", username: "olivia@example.com",
            url: "https://analytics.example.com", owner: nil, sharedWith: [], sharedWithGroups: [],
            sharedWithMe: false, role: .manage, hasOneTimeCode: false, fields: [], description: "",
            passwordLabel: "", tileColor: "orange", tileIcon: "emoji:\u{1F4C8}", tileImageId: "",
            signIn: "", signInName: "", signInLogin: "", archivedAt: 1_796_300_000,
            archiveReason: "", related: []),
    ]

    func showDemoCheckingPassword(_ checking: Bool) {
        checkingPassword = checking
    }

    func showDemoProgress(_ progress: ProgressCount?) {
        jobProgress = progress
    }

    /// Adds a dozen folders, more than the sidebar has room for, or takes them away.
    func showDemoManyFolders(_ shown: Bool) {
        let extra = (1...12).map { "Client \($0)" }
        if shown {
            folders = (folders + extra).sorted()
            for folder in extra {
                folderIDs[folder] = "demo-folder-\(folder)"
                folderRoles[folder] = .manage
            }
        } else {
            folders.removeAll { extra.contains($0) }
            for folder in extra {
                folderIDs[folder] = nil
                folderRoles[folder] = nil
            }
        }
    }

    /// Adds Old Agency, with Retainers inside it, for snapshots of archiving a folder: three
    /// logins in it and one in Retainers, all in use. Or takes them away.
    func showDemoAgency(_ shown: Bool) {
        let agency = "Old Agency", retainers = "Old Agency / Retainers"
        let login = { (number: Int, folder: String, name: String, color: String, icon: String) in
            ItemSummary(
                id: String(format: "00000000-0000-4000-8000-0000000000%02d", 40 + number),
                folder: folder, name: name, username: "ops@example.com",
                url: "https://\(name.lowercased().replacingOccurrences(of: " ", with: "-")).example.com",
                owner: nil, sharedWith: [], sharedWithGroups: ["Engineering"], sharedWithMe: false,
                role: .manage, hasOneTimeCode: false, fields: [], description: "", passwordLabel: "",
                tileColor: color, tileIcon: icon, tileImageId: "", signIn: "", signInName: "",
                signInLogin: "", archivedAt: nil, archiveReason: "", related: [])
        }
        let logins = [
            login(1, agency, "Agency Drive", "blue", "symbol:cloud"),
            login(2, agency, "Agency Figma", "purple", "symbol:tools"),
            login(3, agency, "Agency Slack", "pink", "symbol:chat"),
            login(4, retainers, "Agency billing", "green", "symbol:card"),
        ]
        if shown {
            folders = (folders + [agency, retainers]).sorted()
            for folder in [agency, retainers] {
                folderIDs[folder] = "demo-folder-\(folder)"
                folderRoles[folder] = .manage
            }
            items += logins
        } else {
            folders.removeAll { $0 == agency || $0 == retainers }
            for folder in [agency, retainers] {
                folderIDs[folder] = nil
                folderRoles[folder] = nil
            }
            let ids = Set(logins.map(\.id))
            items.removeAll { ids.contains($0.id) }
        }
    }

    /// Adds Clients / Acme, so Clients is a level that isn't a folder; or takes it away.
    func showDemoLevel(_ shown: Bool) {
        let acme = "Clients / Acme"
        if shown {
            folders = (folders + [acme]).sorted()
            folderIDs[acme] = "demo-folder-acme"
            folderRoles[acme] = .manage
        } else {
            folders.removeAll { $0 == acme }
            folderIDs[acme] = nil
            folderRoles[acme] = nil
        }
    }
    #endif

    init() {
        phase = store.isEnrolled ? .locked : .welcome
        readUnlockSetting()
    }

    /// How this Mac unlocks: Touch ID or the Mac password, or Touch ID or a Keystead
    /// password (Settings › Security), for Macs used over remote connections, whose apps
    /// can type the Mac password for you.
    enum UnlockSetting: Equatable {
        case macPassword
        /// `touchID`: Touch ID was set up when the password was, so it opens Keystead too.
        case keysteadPassword(touchID: Bool)
    }

    private(set) var unlockSetting = UnlockSetting.macPassword
    /// With a Keystead password, this Mac's sign-in key is still one from before, which
    /// Touch ID or the Mac password opens: its server couldn't swap in a new one.
    private(set) var signInAsksForMacPassword = false

    private func readUnlockSetting() {
        #if DEBUG
        if isDemo { return }
        #endif
        let unlock = (try? store.load())?.passwordUnlock
        unlockSetting = unlock.map { .keysteadPassword(touchID: $0.touchIDKey != nil) } ?? .macPassword
        signInAsksForMacPassword = unlock.map { $0.passwordSigningSecret == nil } ?? false
    }

    var isOwner: Bool { identity?.isOwner ?? false }

    /// Logins in `section` for what's typed, found and ordered as quick search finds them
    /// (see `quickSearch`): every word in name, username, URL, description, folder, who
    /// shared them or a field's name, or each word's letters in order. Everything in the
    /// section, in the list's order, when nothing is typed.
    func items(matching query: String, in section: Section = .allLogins) -> [ItemSummary] {
        if section == .recentlyDeleted { return [] }
        let snap = snapshot
        let items = snap.items
        guard !items.isEmpty else { return [] }
        let search = SearchWords(query)
        let archivedOnly = listsOnlyArchived(section)
        if search.isEmpty {
            var found: [ItemSummary] = []
            found.reserveCapacity(section == .allLogins ? items.count : min(items.count, 128))
            for item in items where lists(item, in: section, archivedOnly: archivedOnly) {
                found.append(item)
            }
            return found
        }
        let ranks = snap.nameRanks
        var hits: [(tier: Int, score: Int, rank: Int, index: Int)] = []
        snap.searchBytes.withUnsafeBufferPointer { searchBuf in
            snap.fuzzyBytes.withUnsafeBufferPointer { fuzzyBuf in
                let cBase = UnsafeRawPointer(searchBuf.baseAddress!).assumingMemoryBound(to: CChar.self)
                for index in items.indices {
                    // A search of Archive finds those in the folders under it too.
                    guard (snap.searchMasks[index] & search.mask) == search.mask,
                          section == .archive
                              ? items[index].isArchived
                              : lists(items[index], in: section, archivedOnly: archivedOnly)
                    else { continue }
                    if let hit = Self.searchRank(
                        of: index, for: search, snap: snap, cBase: cBase,
                        fuzzyBuf: fuzzyBuf, scratch: &fuzzyScratch)
                    {
                        hits.append((hit.tier, hit.score, ranks[index], index))
                    }
                }
            }
        }
        hits.sort { ($0.tier, $0.score, $0.rank) < ($1.tier, $1.score, $1.rank) }
        return hits.map { items[$0.index] }
    }

    /// Memoized `items(matching:in:)` for `LoginList` and section-switch selection restoration,
    /// so unrelated view-state updates don't rescan the vault.
    func listedItems(matching query: String, in section: Section = .allLogins) -> [ItemSummary] {
        let (iRev, tcRev, hRev) = (itemsRevision, toChangeRevision, healthRevision)
        if let memo = listMemo,
           memo.query == query, memo.section == section,
           memo.itemsRev == iRev, memo.toChangeRev == tcRev, memo.healthRev == hRev
        {
            return memo.results
        }
        let results = items(matching: query, in: section)
        listMemo = (query, section, iRev, tcRev, hRev, results)
        return results
    }

    /// Whether `section` is Archive or an archived folder, whose logins the other lists leave out.
    func listsOnlyArchived(_ section: Section) -> Bool {
        section == .archive || section.folderName.map { archivedFolder(containing: $0) != nil } == true
    }

    /// Whether `section`'s list has `item`, with nothing typed; `archivedOnly` for a list of
    /// archived logins alone, Archive's or an archived folder's.
    private func lists(_ item: ItemSummary, in section: Section, archivedOnly: Bool) -> Bool {
        if archivedOnly != item.isArchived { return false }
        switch section {
        case .folder(let folder): return item.folder == folder
        case .folders(let folders): return item.folder.map(folders.contains) == true
        case .sharedWithMe: return item.sharedWithMe
        case .noFolder: return item.folder == nil && !item.sharedWithMe
        case .toChange: return toChangeByItem[item.id] != nil
        case .health: return healthByItem[item.id] != nil
        case .archive:
            // Those in an archived folder are in that folder, under Archive, as Mail's
            // mailbox leaves out what's in the mailboxes inside it.
            return item.folder.map { archivedFolder(containing: $0) == nil } != false
        case .allLogins, .people, .groups, .recentlyDeleted: return true
        }
    }

    /// Whether `section` shows `item`: in its list, or under its Archived heading.
    private func shows(_ item: ItemSummary, in section: Section) -> Bool {
        switch section {
        case .people, .groups, .recentlyDeleted: return false
        default: break
        }
        return lists(item, in: section, archivedOnly: listsOnlyArchived(section))
            || (item.isArchived && archivedLogins(in: section).contains { $0.id == item.id })
    }

    /// Quick search's results, and the menu bar panel's: logins with every word typed, those
    /// whose name starts with the first word first, then by name, as always; then, below them,
    /// those with each word's letters in order but spread out, as MailMate's mailbox search
    /// finds them ("gacc" for Google account): in the name above the website, username or a
    /// field's name, letters starting words or running together above scattered ones; then,
    /// last, those where a word runs on from one of those into another, as "payoneer007" finds
    /// payo-007 at login.payoneer.com. At most `limit`. The main window's search finds them
    /// the same way.
    func quickSearch(_ query: String, limit: Int = 50) -> [ItemSummary] {
        guard limit > 0 else { return [] }
        let snap = snapshot
        let items = snap.items
        guard !items.isEmpty else { return [] }
        let search = SearchWords(query)
        if search.isEmpty {
            var results: [ItemSummary] = []
            results.reserveCapacity(min(limit, items.count))
            for index in snap.indicesByNameRank where !items[index].isArchived {
                results.append(items[index])
                if results.count == limit { break }
            }
            return results
        }
        let ranks = snap.nameRanks
        var hits: [(tier: Int, score: Int, rank: Int, index: Int)] = []
        snap.searchBytes.withUnsafeBufferPointer { searchBuf in
            snap.fuzzyBytes.withUnsafeBufferPointer { fuzzyBuf in
                let cBase = UnsafeRawPointer(searchBuf.baseAddress!).assumingMemoryBound(to: CChar.self)
                for index in items.indices where !items[index].isArchived {
                    guard (snap.searchMasks[index] & search.mask) == search.mask else { continue }
                    if let hit = Self.searchRank(
                        of: index, for: search, snap: snap, cBase: cBase,
                        fuzzyBuf: fuzzyBuf, scratch: &fuzzyScratch)
                    {
                        hits.append((hit.tier, hit.score, ranks[index], index))
                    }
                }
            }
        }
        hits.sort { ($0.tier, $0.score, $0.rank) < ($1.tier, $1.score, $1.rank) }
        return hits.prefix(limit).map { items[$0.index] }
    }

    /// What's typed, split into words as search compares them: lowercased and composed as
    /// the search texts are, so they're compared byte for byte, many times faster than a
    /// Unicode-aware search and with the same results.
    private struct SearchWords {
        /// Each word as a C string, for finding it as typed.
        let words: [[CChar]]
        /// Each word's bytes, for finding its letters spread out.
        let letters: [[UInt8]]
        /// Combined 64-bit byte-bloom mask across all query words, for O(1) rejection.
        let mask: UInt64

        init(_ query: String) {
            let typed = AppModel.normalized(query).split(whereSeparator: \.isWhitespace)
            var words: [[CChar]] = []
            var letters: [[UInt8]] = []
            words.reserveCapacity(typed.count)
            letters.reserveCapacity(typed.count)
            var mask: UInt64 = 0
            for part in typed {
                let s = String(part)
                words.append(Array(s.utf8CString))
                let utf8 = Array(s.utf8)
                mask |= VaultSnapshot.byteMask(utf8)
                letters.append(utf8)
            }
            self.words = words
            self.letters = letters
            self.mask = mask
        }

        var isEmpty: Bool { words.isEmpty }
    }

    /// Where `items[index]` comes for `search`, as quick search ranks it: tier 0 with every
    /// word as typed and its name starting with the first, 1 with every word as typed, 2
    /// with a word's letters spread out in one place, 3 with one running on from one place
    /// into another; and within a tier, how well the letters fall, the lower the better.
    /// Nil if it doesn't match.
    private static func searchRank(
        of index: Int,
        for search: SearchWords,
        snap: VaultSnapshot,
        cBase: UnsafePointer<CChar>,
        fuzzyBuf: UnsafeBufferPointer<UInt8>,
        scratch: inout FuzzyMatch.Scratch
    ) -> (tier: Int, score: Int)? {
        let cText = cBase.advanced(by: snap.searchRanges[index].offset)
        let wordCount = search.words.count
        var typedMask: UInt64 = 0
        var allTyped = true
        for w in 0..<wordCount {
            let hit = search.words[w].withUnsafeBufferPointer { strstr(cText, $0.baseAddress!) != nil }
            if hit {
                if w < 64 { typedMask |= (1 &<< UInt64(w)) }
            } else {
                allTyped = false
            }
        }
        if allTyped {
            // The name comes first in the search text.
            let starts = search.words.first.map { word in
                word.withUnsafeBufferPointer { strncmp(cText, $0.baseAddress!, $0.count - 1) == 0 }
            } ?? false
            return (starts ? 0 : 1, 0)
        }
        let itemPlace = snap.itemPlaces[index]
        let places = snap.placeRanges[itemPlace.start..<(itemPlace.start + itemPlace.count)]
        var score = 0
        var runsOn = false
        for w in 0..<wordCount {
            let typed: Bool
            if w < 64 {
                typed = (typedMask & (1 &<< UInt64(w))) != 0
            } else {
                typed = search.words[w].withUnsafeBufferPointer { strstr(cText, $0.baseAddress!) != nil }
            }
            let matchedScore: Int? = search.letters[w].withUnsafeBufferPointer { wordBuf in
                if let inOne = FuzzyMatch.scoreInOnePlace(wordBuf, bytes: fuzzyBuf, places: places, scratch: &scratch) {
                    return inOne
                } else if typed {
                    // As typed, in its folder, owner or description.
                    return 0
                } else if let across = FuzzyMatch.scoreRunningOn(wordBuf, bytes: fuzzyBuf, places: places, scratch: &scratch) {
                    runsOn = true
                    return across
                } else {
                    return nil
                }
            }
            guard let matchedScore else { return nil }
            score += matchedScore
        }
        return (runsOn ? 3 : 2, -score)
    }

    /// The menu bar panel's logins for what's typed, as quick search finds them: worked out
    /// once per search and list, however often the panel asks while it's drawn.
    func pickerResults(_ query: String) -> [ItemSummary] {
        let revision = itemsRevision
        if let memo = pickerMemo, memo.query == query, memo.revision == revision {
            return memo.results
        }
        let results = quickSearch(query, limit: 200)
        pickerMemo = (query, revision, results)
        return results
    }

    /// What search looks in for a login, lowercased: its name first, as quick search takes
    /// it, then its username, website, folder, owner, description, field names and the
    /// values of fields shown rather than hidden.
    nonisolated static func searchText(_ item: ItemSummary) -> String {
        normalized(
            "\(item.name) \(item.username) \(item.url) \(item.folder ?? "") \(item.owner ?? "") "
                + "\(item.description) \(item.fields.joined(separator: " ")) "
                + item.shownFields.map(\.value).joined(separator: " "))
    }

    /// Lowercased, with accents composed, so the same text always has the same bytes.
    nonisolated static func normalized(_ text: String) -> String {
        text.lowercased().precomposedStringWithCanonicalMapping
    }

    /// Whether any login was shared with you one by one, so the sidebar shows them.
    var hasSharedWithMe: Bool {
        _ = itemsRevision
        return snapshot.hasSharedWithMe
    }

    /// Who lost access to this login while its password stayed the same, most recent first.
    func toChange(for item: ItemSummary) -> [ToChange] {
        toChangeByItem[item.id] ?? []
    }

    /// The login selected in the main window's list, while a list of logins shows.
    var selectedItem: ItemSummary? {
        guard phase == .unlocked, let id = selectedItemID else { return nil }
        switch section ?? .allLogins {
        case .people, .groups, .recentlyDeleted: return nil
        case .allLogins, .sharedWithMe, .folder, .folders, .noFolder, .toChange, .health, .archive: break
        }
        _ = itemsRevision
        return item(id: id)
    }

    /// The logins selected, when there are several.
    var selectedItems: [ItemSummary] {
        guard phase == .unlocked, selectedItemIDs.count > 1 else { return [] }
        switch section ?? .allLogins {
        case .people, .groups, .recentlyDeleted: return []
        case .allLogins, .sharedWithMe, .folder, .folders, .noFolder, .toChange, .health, .archive: break
        }
        _ = itemsRevision
        return items(withIDs: selectedItemIDs)
    }

    /// How many logins are on the To Change list.
    var toChangeCount: Int { toChangeByItem.count }

    /// The last password health check, run after unlocking and kept current; nil until the
    /// first is done.
    private(set) var health: PasswordHealth? {
        didSet {
            healthByItem = Dictionary(
                (health?.logins ?? []).map { ($0.itemId, $0) }, uniquingKeysWith: { a, _ in a })
            healthCount = health?.logins.count { !$0.unignored.isEmpty } ?? 0
            healthRevision += 1
        }
    }
    private(set) var healthRevision = 0
    /// `health` by login, ignored or not.
    private(set) var healthByItem: [String: HealthLogin] = [:]
    /// How many logins have a password with something wrong you don't ignore: Password
    /// Health's badge.
    private(set) var healthCount = 0
    private(set) var checkingHealth = false
    /// Something changed what the check running would find, so it runs again when it's done.
    @ObservationIgnored private var healthAgain = false
    /// Whether Password Health shows the logins whose every problem you ignore, under their
    /// folded heading at the end of its list.
    var showsIgnoredHealth = false
    /// Whether a folder's list, No Folder's or Shared with Me's, shows its archived logins,
    /// under their folded heading at the end. One setting for them all, as Ignored is.
    var showsArchivedInFolders = false

    /// The archived logins a folder holds, or No Folder or Shared with Me, in its list's
    /// order: folded at the end of its list, so it's clear what it had. None in other lists:
    /// All Logins leaves them to Archive.
    func archivedLogins(in section: Section) -> [ItemSummary] {
        let rev = itemsRevision
        if let memo = archivedListMemo, memo.section == section, memo.itemsRev == rev {
            return memo.results
        }
        let results: [ItemSummary]
        switch section {
        case .folder(let folder):
            // An archived folder lists them as its logins, not folded.
            results = archivedFolder(containing: folder) != nil
                ? [] : snapshot.items.filter { $0.isArchived && $0.folder == folder }
        case .folders(let folders):
            results = snapshot.items.filter { $0.isArchived && $0.folder.map(folders.contains) == true }
        case .noFolder:
            results = snapshot.items.filter { $0.isArchived && $0.folder == nil && !$0.sharedWithMe }
        case .sharedWithMe:
            results = snapshot.items.filter { $0.isArchived && $0.sharedWithMe }
        case .allLogins, .toChange, .health, .archive, .people, .groups, .recentlyDeleted:
            return []
        }
        archivedListMemo = (section, rev, results)
        return results
    }

    /// The archived folder `folder` is, or the nearest one it's inside, if any.
    func archivedFolder(containing folder: String) -> String? {
        guard !archivedFolders.isEmpty else { return nil }
        return archivedFolders
            .filter { folder == $0 || folder.hasPrefix($0 + FolderNode.separator) }
            .max { $0.count < $1.count }
    }

    /// The folders in use, by name: those not archived nor inside an archived folder.
    var foldersInUse: [String] {
        archivedFolders.isEmpty ? folders : folders.filter { archivedFolder(containing: $0) == nil }
    }

    /// The archived folders not inside another, by name, as Archive lists them in the sidebar.
    var archivedFolderRoots: [String] {
        archivedFolders
            .filter { folder in
                !archivedFolders.contains { folder.hasPrefix($0 + FolderNode.separator) }
            }
            .sorted { $0.localizedStandardCompare($1) == .orderedAscending }
    }

    /// The logins in `folder` and the folders inside it.
    func logins(inside folder: String) -> [ItemSummary] {
        items.filter { item in
            item.folder.map { $0 == folder || $0.hasPrefix(folder + FolderNode.separator) } == true
        }
    }

    /// Whether Archive shows the archived folders under it in the sidebar. Kept across
    /// launches.
    var showsArchivedFolders = UserDefaults.standard.object(forKey: showsArchivedFoldersKey) as? Bool ?? true {
        didSet { UserDefaults.standard.set(showsArchivedFolders, forKey: Self.showsArchivedFoldersKey) }
    }
    static let showsArchivedFoldersKey = "showsArchivedFolders"

    /// Which folders are archived, as the core works it out: only a login archived with its
    /// folder can make one, so with none, as is usual, there's nothing to ask.
    nonisolated static func workOutArchivedFolders(_ items: [ItemSummary]) -> Set<String> {
        guard items.contains(where: { $0.archivedWith != nil }) else { return [] }
        let places = items.compactMap { item in
            item.folder.map {
                FolderLogin(folder: $0, archived: item.isArchived, archivedWith: item.archivedWith)
            }
        }
        return Set(Keystead.archivedFolders(logins: places))
    }

    /// Checks the passwords of the logins you can change: weak, reused or over a year old.
    /// They're opened in memory on this Mac, and nothing about them is kept. `quietly`, as
    /// after unlocking or a sync, a failure (such as being offline) keeps the last check
    /// without saying so; Password Health says.
    func checkHealth(quietly: Bool = false) async {
        #if DEBUG
        // The demo's results are made up; only how long a check takes is, for snapshots.
        if isDemo {
            guard !checkingHealth else { return }
            checkingHealth = true
            try? await Task.sleep(for: demoHealthDelay)
            checkingHealth = false
            return
        }
        #endif
        guard vault != nil, !checkingHealth else { return }
        checkingHealth = true
        defer { checkingHealth = false }
        repeat {
            healthAgain = false
            do {
                health = try await perform { try $0.passwordHealth() }
            } catch {
                if !quietly { message = describe(error) }
                return
            }
        } while healthAgain
    }

    /// Ignores what Password Health finds wrong with this login's password now, on each of
    /// your Macs, whatever its password is from then on: it leaves the list and the count,
    /// for the Ignored ones at the end. A new kind of problem brings it back.
    func ignoreHealth(of item: ItemSummary) async throws {
        guard let entry = healthByItem[item.id], !entry.unignored.isEmpty else { return }
        let problems = entry.unignored
        try await changeIgnored(of: item, to: entry.ignored + problems) {
            try $0.ignoreHealth(itemId: item.id, problems: problems)
        }
    }

    /// Shows what Password Health finds wrong with this login's password again.
    func stopIgnoringHealth(of item: ItemSummary) async throws {
        try await changeIgnored(of: item, to: []) { try $0.stopIgnoringHealth(itemId: item.id) }
    }

    /// Shows the login's findings as ignored or not at once, then saves that; puts them back
    /// if it can't be saved.
    private func changeIgnored(
        of item: ItemSummary, to ignored: [HealthProblem],
        save: @escaping @Sendable (Vault) throws -> SettingsSaved
    ) async throws {
        func show(_ ignored: [HealthProblem]) {
            guard var changed = health,
                  let index = changed.logins.firstIndex(where: { $0.itemId == item.id })
            else { return }
            changed.logins[index].ignored = ignored
            health = changed
        }
        guard let before = healthByItem[item.id]?.ignored else { return }
        show(ignored)
        #if DEBUG
        if isDemo {
            health?.ignoredOnlyHere = demoSettingsOnlyHere
            return
        }
        #endif
        do {
            switch try await perform(save) {
            case .everywhere: health?.ignoredOnlyHere = false
            case .onlyHere: health?.ignoredOnlyHere = true
            case .later: break
            }
        } catch {
            show(before)
            throw error
        }
        // A check that ran meanwhile may have found what was there before.
        if checkingHealth { healthAgain = true }
    }

    /// Shows a login, as a link to it does: in the list shown if it's there, otherwise where
    /// it lives.
    func showLogin(_ id: ItemSummary.ID) {
        let shown = section ?? .allLogins
        if archivedLogins(in: shown).contains(where: { $0.id == id }) {
            // Archived in the folder shown: there, under its heading, opened.
            showsArchivedInFolders = true
        } else if let login = item(id: id), !shows(login, in: shown) {
            // Where it lives, as Finder's Show in Enclosing Folder goes: its folder, opened in
            // the sidebar; No Folder for one of yours outside folders, Shared with Me for one
            // shared with you directly; Archive, the only list an archived one is in.
            // One in an archived folder goes to that folder, under Archive.
            let inArchivedFolder = login.folder.map { archivedFolder(containing: $0) != nil } == true
            let home: Section = login.isArchived && !inArchivedFolder ? .archive
                : login.folder.map { .folder($0) } ?? (login.sharedWithMe ? .sharedWithMe : .noFolder)
            if let folder = login.folder, !login.isArchived || inArchivedFolder {
                reveal(folder: folder)
                if inArchivedFolder { showsArchivedFolders = true }
            }
            selectInSidebar([home])
        }
        selectInList([id])
    }

    /// Goes to the folder a login is in, opened in the sidebar, with the login still selected
    /// there: an archived one under the folder's Archived heading, opened. A search ends, as
    /// it does with Finder's Show in Enclosing Folder, so all the folder has is listed.
    func showFolder(of id: ItemSummary.ID) {
        guard let folder = item(id: id)?.folder else { return }
        reveal(folder: folder)
        if archivedFolder(containing: folder) != nil { showsArchivedFolders = true }
        if archivedLogins(in: .folder(folder)).contains(where: { $0.id == id }) {
            showsArchivedInFolders = true
        }
        selectInSidebar([.folder(folder)])
        selectInList([id])
        endSearch()
    }

    /// Ends the main window's search, which goes back where it started unless another row was
    /// picked since.
    func endSearch() {
        searchesEnded += 1
    }

    /// Goes up when the main window's search is to end (see `SearchSession`).
    private(set) var searchesEnded = 0

    // MARK: - Back and Forward

    /// A login shown on its own, and the list it was shown in: a step of the main window's
    /// history, which Back and Forward (⌘[ and ⌘]) go through, as System Settings' and
    /// Finder's do. Every login shown is one, however it came to be: a click in the list,
    /// a related login followed, quick search.
    struct Visit: Equatable {
        let login: ItemSummary.ID
        var section: Section
    }

    /// The steps, oldest first, at most `mostVisits`.
    private var visits: [Visit] = []
    /// The step shown, or the one last shown while something else is, such as a person;
    /// -1 before any.
    private var visitIndex = -1
    private static let mostVisits = 100
    @ObservationIgnored private var visitNoted = true

    /// The login shown on its own in a list that has it: what's a step.
    private var shownVisit: Visit? {
        guard let id = selectedItemID, id != Self.newLoginID, let section,
              let item = item(id: id), shows(item, in: section)
        else { return nil }
        return Visit(login: id, section: section)
    }

    /// Notes the login shown as a step once what a change selects has settled: a list
    /// switched to brings back its own selection after the switch.
    private func noteVisitSoon() {
        guard visitNoted else { return }
        visitNoted = false
        DispatchQueue.main.async { [self] in noteVisit() }
    }

    private func noteVisit() {
        visitNoted = true
        // Not while a login edited with changes asks whether to save them: Cancel undoes
        // the click that asked.
        guard phase == .unlocked, leaving == nil, let shown = shownVisit else { return }
        if visits.indices.contains(visitIndex), visits[visitIndex].login == shown.login {
            // The same login, perhaps in another list that has it.
            visits[visitIndex].section = shown.section
            return
        }
        // A step taken after going back drops those that were ahead, as in Safari.
        visits.removeSubrange((visitIndex + 1)...)
        visits.append(shown)
        if visits.count > Self.mostVisits { visits.removeFirst(visits.count - Self.mostVisits) }
        visitIndex = visits.count - 1
    }

    /// Whether a step's login is still there to show: not deleted, and still yours to open.
    private func canShow(_ visit: Visit, besides shown: ItemSummary.ID?) -> Bool {
        visit.login != shown && snapshot.itemIndexByID[visit.login] != nil
    }

    /// Where Back goes: the step before the login shown, or the one last shown while
    /// something else is (a person, several logins, none). Logins gone since are passed over.
    private var backStep: Int? {
        guard visits.indices.contains(visitIndex) else { return nil }
        let shown = shownVisit?.login
        let from = shown == visits[visitIndex].login ? visitIndex - 1 : visitIndex
        return stride(from: from, through: 0, by: -1).first { canShow(visits[$0], besides: shown) }
    }

    private var forwardStep: Int? {
        let shown = shownVisit?.login
        return (max(visitIndex + 1, 0)..<visits.count).first { canShow(visits[$0], besides: shown) }
    }

    /// Back and Forward wait while a login is edited, as the toolbar's other buttons do,
    /// and while a sheet is up.
    private var canStep: Bool {
        phase == .unlocked && editingItemID == nil && sheet == nil
    }

    var canGoBack: Bool { canStep && backStep != nil || canTurnWelcomePage && welcomePage.back != nil }
    var canGoForward: Bool { canStep && forwardStep != nil || canTurnWelcomePage && !pagesAhead.isEmpty }

    /// Back (⌘[): the login shown before; while setting up, as the page's Back button.
    func goBack() {
        if phase == .welcome {
            guard canTurnWelcomePage, let back = welcomePage.back else { return }
            dismissMessage()
            welcomePage = back
            return
        }
        noteVisit()
        if canStep, let step = backStep { go(to: step) }
    }

    /// Forward (⌘]): the login gone back from; while setting up, the page, until another
    /// way is taken. Choosing how to unlock is gone on to as the form's Continue does, which
    /// checks what's typed again.
    func goForward() {
        if phase == .welcome {
            guard canTurnWelcomePage, let next = pagesAhead.last else { return }
            if case .unlock = next {
                goesOnFromForm += 1
            } else {
                dismissMessage()
                welcomePage = next
            }
            return
        }
        noteVisit()
        if canStep, let step = forwardStep { go(to: step) }
    }

    /// While waiting on someone, Cancel gives something up, so Back leaves it alone.
    private var canTurnWelcomePage: Bool {
        phase == .welcome && sheet == nil && joiningCode == nil && recoveryClaim == nil
            && !recoveryNeedsFinishing
    }

    /// Keeps the pages gone back from as the page changes.
    private func noteWelcomePage(after before: WelcomePage) {
        welcomePagesShown += 1
        if before.back == welcomePage {
            pagesAhead.append(before)
        } else if pagesAhead.last == welcomePage {
            pagesAhead.removeLast()
        } else {
            pagesAhead = []
        }
    }

    /// Shows a step's login in the list it was shown in, if that list still has it;
    /// otherwise where it lives now, as a link to it goes.
    private func go(to step: Int) {
        visitIndex = step
        let visit = visits[step]
        if visit.section != section, let item = item(id: visit.login),
           shows(item, in: visit.section)
        {
            section = visit.section
        }
        showLogin(visit.login)
    }

    /// Forgets the steps, as on locking.
    private func forgetVisits() {
        visits = []
        visitIndex = -1
    }

    /// What's wrong with this login's password, from the last check.
    func health(for item: ItemSummary) -> HealthLogin? {
        healthByItem[item.id]
    }

    var filteredItems: [ItemSummary] { items(matching: search) }

    // MARK: - Setting up this Mac

    /// Claims a new server with its setup code. This Mac's account becomes the owner. With
    /// `password`, this Mac unlocks with that Keystead password, never the Mac password.
    func setUp(server: String, setupCode: String, name: String, password: String? = nil) async {
        let server = server.trimmingCharacters(in: .whitespacesAndNewlines)
        let name = name.trimmingCharacters(in: .whitespacesAndNewlines)
        let done = await enroll(working: "Setting up your team…", password: password) {
            profilePath, secret, deviceId, deviceName, signer in
            try Vault.setup(
                profilePath: profilePath, server: server, setupCode: setupCode, name: name,
                accountSecret: secret, deviceId: deviceId, deviceName: deviceName, signer: signer)
        }
        if done {
            // The owner's account exists only on this Mac until there's a kit.
            sheet = .recoveryKit(afterSetup: true)
        }
    }

    /// Joins a team with an invite. With the invite's key, the owner's Keystead approves
    /// this account on its own; without one, the user reads their fingerprint to the owner.
    func join(invite text: String, password: String? = nil) async {
        let invite: Invitation
        do {
            invite = try parseInvite(text: text)
        } catch {
            message = "That doesn't look like an invite. Paste the whole line, starting with "
                + "\"keystead join\"."
            return
        }
        let joined = await enroll(working: "Joining…", password: password) {
            profilePath, secret, deviceId, deviceName, signer in
            try Vault.join(
                profilePath: profilePath, server: invite.server, token: invite.token,
                ownerFingerprint: invite.ownerFingerprint, key: invite.key, accountSecret: secret,
                deviceId: deviceId, deviceName: deviceName, signer: signer)
        }
        if joined {
            sheet = invite.key == nil ? .fingerprint : .joined
        }
    }

    /// Checks a Recovery Kit with its server before asking how this Mac will unlock: the
    /// words read, the server takes them, and the owner's fingerprint is right. If not, says
    /// why, such as that a newer kit replaced it. Registers nothing.
    func checkRecoveryKit(server: String, ownerFingerprint: String, words: String) async -> Bool {
        message = nil
        let server = server.trimmingCharacters(in: .whitespacesAndNewlines)
        let ownerFingerprint: String? = ownerFingerprint.trimmed.isEmpty ? nil : ownerFingerprint
        let secret: SymmetricKey
        do {
            secret = SymmetricKey(data: try accountSecretFromRecoveryWords(words: words))
        } catch {
            message = "Check the words: \(describe(error))."
            return false
        }
        checkingKit = true
        defer { checkingKit = false }
        do {
            _ = try await Task.detached {
                try Keystead.checkRecoveryKit(
                    server: server, accountSecret: secret.withUnsafeBytes { Data($0) },
                    ownerFingerprint: ownerFingerprint)
            }.value
            return true
        } catch {
            message = sentence(describe(error))
            return false
        }
    }

    /// Brings an account back on this Mac with the 24 words from its recovery kit. The
    /// owner's fingerprint from the kit is checked before anything is registered; the owner
    /// can leave it empty, and their own keys are checked instead.
    func recover(
        server: String, ownerFingerprint: String, words: String, password: String? = nil
    ) async {
        let server = server.trimmingCharacters(in: .whitespacesAndNewlines)
        let ownerFingerprint: String? = ownerFingerprint.trimmed.isEmpty ? nil : ownerFingerprint
        let secret: SymmetricKey
        do {
            secret = SymmetricKey(data: try accountSecretFromRecoveryWords(words: words))
        } catch {
            // For example "word 7 isn't on the recovery kit word list".
            message = "Check the words: \(describe(error))."
            return
        }
        let recovered = await enroll(
            working: "Recovering your account…", secret: secret, password: password
        ) {
            profilePath, secret, deviceId, deviceName, signer in
            try Vault.recover(
                profilePath: profilePath, server: server, ownerFingerprint: ownerFingerprint,
                accountSecret: secret, deviceId: deviceId, deviceName: deviceName, signer: signer)
        }
        if recovered, let identity {
            // Show the account's devices, so the lost Mac can be removed.
            section = .people
            selectedUserID = identity.userId
        }
    }

    /// While this Mac joins its account from another device: the code to type there.
    private(set) var joiningCode: String?
    private var joinTask: Task<Void, Never>?

    /// Adds this Mac to an account another device already has, with the setup line that
    /// device shows: shows the code to type there, waits for the account (ten minutes at
    /// most), then enrolls the way recovery does, checking the owner's fingerprint.
    func startAddingThisMac(line: String, password: String? = nil) {
        joinTask?.cancel()
        joinTask = Task { await addThisMac(line: line, password: password) }
    }

    func cancelAddingThisMac() {
        joinTask?.cancel()
        joinTask = nil
        joiningCode = nil
    }

    /// Copies the code this Mac shows while it waits, to paste on the other device. It isn't
    /// secret, only checks which device the account goes to, so it's copied as it is, and
    /// Universal Clipboard may carry it to another Mac.
    func copyJoiningCode() {
        guard let joiningCode else { return }
        Self.pasteboard.clearContents()
        Self.pasteboard.setString(joiningCode, forType: .string)
    }

    private func addThisMac(line: String, password: String?) async {
        message = nil
        let deviceName = Self.thisMacName
        let join: DeviceJoin
        do {
            join = try await Task.detached { try DeviceJoin.start(line: line, deviceName: deviceName) }.value
        } catch {
            message = describe(error)
            return
        }
        joiningCode = join.code()
        let deadline = Date().addingTimeInterval(10 * 60)
        var received: Data?
        while received == nil {
            if Task.isCancelled { return }
            do {
                received = try await Task.detached { try join.poll() }.value
            } catch {
                joiningCode = nil
                message = describe(error)
                return
            }
            if received == nil {
                if Date() > deadline {
                    joiningCode = nil
                    message = "Nothing arrived in ten minutes. Start again on your other device."
                    return
                }
                try? await Task.sleep(for: .seconds(2))
            }
        }
        joiningCode = nil
        guard let received, !Task.isCancelled else { return }
        await enroll(
            working: "Adding this Mac…", secret: SymmetricKey(data: received), password: password
        ) {
            profilePath, secret, deviceId, deviceName, signer in
            // Starts from what the other device had seen, so it turns away what that one would.
            try join.finish(
                profilePath: profilePath, accountSecret: secret, deviceId: deviceId,
                deviceName: deviceName, signer: signer)
        }
    }

    // MARK: Recovering with the owner's help

    /// While this Mac waits for the owner to approve its new keys: whose account, and the
    /// fingerprint to read to the owner.
    private(set) var recoveryClaim: RecoveryClaimInfo?
    /// The server couldn't be reached the last time this Mac asked; it keeps asking.
    private(set) var recoveryUnreachable = false
    private var recoveryTask: Task<Void, Never>?

    /// After the owner approved this Mac's new keys: what finishing needs, kept if it doesn't
    /// work out the first time (Touch ID cancelled, say), so the owner needn't start over.
    private struct ApprovedKeys {
        let line: String
        let device: DeviceStore.Device
        let secret: Data
        let deviceName: String
        /// With a Keystead password, signs in without asking anything.
        let signer: SecureEnclaveSigner?
    }
    private var approvedKeys: ApprovedKeys?

    /// The owner approved this Mac's new keys, and finishing needs another try.
    var recoveryNeedsFinishing: Bool { approvedKeys != nil }

    /// Recovers an account with the line the owner sent, when every device and the Recovery
    /// Kit are gone: makes new keys, shows their fingerprint to read to the owner, and waits
    /// for their approval. Nothing is kept on this Mac unless they approve.
    func startRecoveringWithHelp(line: String, password: String? = nil) {
        recoveryTask?.cancel()
        recoveryTask = Task { await recoverWithHelp(line: line, password: password) }
    }

    func cancelRecoveringWithHelp() {
        recoveryTask?.cancel()
        recoveryTask = nil
        recoveryClaim = nil
        recoveryUnreachable = false
    }

    /// Gives up on keys the owner approved but this Mac didn't finish with; the owner has to
    /// start again.
    func forgetApprovedRecovery() {
        approvedKeys = nil
    }

    private func recoverWithHelp(line: String, password: String?) async {
        message = nil
        do {
            _ = try parseRecoveryLine(text: line)
        } catch {
            message = "That doesn't look like a recovery line. Paste the whole line, starting "
                + "with \"keystead recover-with-help\"."
            return
        }
        do {
            let secret = SymmetricKey(size: .bits256)
            let keys = try newDeviceKeys(secret: secret, password: password)
            let (device, signingKey) = (keys.device, keys.signingKey)
            let secretBytes = secret.withUnsafeBytes { Data($0) }
            let deviceName = Self.thisMacName
            // Claiming only needs the public half of this Mac's key: no Touch ID yet.
            let publicSigner = SecureEnclaveSigner(key: signingKey)
            let deviceId = device.deviceId
            recoveryClaim = try await Task.detached {
                try claimRecovery(
                    line: line, accountSecret: secretBytes, deviceId: deviceId,
                    deviceName: deviceName, signer: publicSigner)
            }.value
            try await waitForApproval(line: line)
            recoveryClaim = nil
            approvedKeys = ApprovedKeys(
                line: line, device: device, secret: secretBytes, deviceName: deviceName,
                signer: keys.signer)
        } catch is CancellationError {
            recoveryClaim = nil
            recoveryUnreachable = false
            return
        } catch {
            recoveryClaim = nil
            recoveryUnreachable = false
            phase = .welcome
            message = describe(error)
            return
        }
        await finishRecoveringWithHelp()
    }

    /// Asks every few seconds whether the owner approved. A server it can't reach doesn't
    /// end the wait; a cancelled or expired recovery does.
    private func waitForApproval(line: String) async throws {
        while true {
            try Task.checkCancellation()
            let progress: RecoveryProgress
            do {
                progress = try await Task.detached { try recoveryProgress(line: line) }.value
                recoveryUnreachable = false
            } catch {
                recoveryUnreachable = true
                try await Task.sleep(for: .seconds(3))
                continue
            }
            switch progress {
            case .approved:
                // Cancel pressed while asking: stop here, before any Touch ID prompt.
                try Task.checkCancellation()
                recoveryUnreachable = false
                return
            case .ended:
                throw RecoveryEnded()
            case .waiting:
                try await Task.sleep(for: .seconds(3))
            }
        }
    }

    /// The owner approved this Mac's new keys: keeps them, asks for Touch ID and signs in.
    /// If that doesn't work out, the approval stays here to try again.
    func finishRecoveringWithHelp() async {
        guard let approved = approvedKeys else { return }
        message = nil
        do {
            try store.save(approved.device)
            readUnlockSetting()
            phase = .working("Recovering your account…")
            let signer: SecureEnclaveSigner
            if let ready = approved.signer {
                signer = ready
            } else {
                let context = try await DeviceAuthentication.authenticate(
                    reason: "set up Keystead on this Mac")
                signer = SecureEnclaveSigner(
                    key: try SecureEnclaveSigningKey.restore(
                        from: approved.device.signingKey, context: context),
                    context: context)
            }
            let profilePath = store.profileURL.path
            let (line, secret, deviceId, deviceName) =
                (approved.line, approved.secret, approved.device.deviceId, approved.deviceName)
            let vault = try await Task.detached {
                try Vault.finishRecovery(
                    profilePath: profilePath, line: line, accountSecret: secret,
                    deviceId: deviceId, deviceName: deviceName, signer: signer)
            }.value
            approvedKeys = nil
            try await finishUnlocking(vault, signer: signer)
            // New keys mean a new kit; the old one no longer works.
            sheet = .recoveryKit(afterSetup: false)
        } catch {
            if store.isEnrolled && vault == nil {
                store.removeDevice()
                readUnlockSetting()
            }
            phase = .welcome
            message = "The owner approved your new keys, but this Mac couldn't finish ("
                + reason(error) + "). Choose Finish Recovering to try again."
        }
    }

    /// Starts helping someone recover (owner only); returns the line to send them. Signing
    /// out their devices asks for Touch ID first.
    func startRecovery(for user: User, signOutDevices: Bool) async throws -> String {
        #if DEBUG
        if isDemo { return "keystead recover-with-help https://keys.example.com 3Fq…x9 --owner 1a2b-3c4d-5e6f-7a8b-9c0d" }
        #endif
        if signOutDevices {
            _ = try await approve(
                reason: "sign out \(user.name)'s devices")
        }
        let id = user.userId
        let line = try await perform {
            try $0.startRecovery(userId: id, signOutDevices: signOutDevices)
        }
        users = try await perform { try $0.users() }
        return line
    }

    /// Someone's recovery waiting for approval, fetched fresh (owner only).
    func recoveryRequest(for user: User) async throws -> PendingRecovery? {
        #if DEBUG
        if isDemo {
            await demoLatency()
            return PendingRecovery(claimed: true, escrow: true, kitChange: user.kitChange)
        }
        #endif
        let id = user.userId
        return try await perform { try $0.recoveryRequest(userId: id) }
    }

    func approveRecovery(for user: User, fingerprint: String) async throws -> RecoveryApproval {
        // It gives someone this person's account: only the owner, at this Mac, may.
        _ = try await approve(reason: "approve new keys for \(user.name)")
        let id = user.userId
        let approval = try await perform { try $0.approveRecovery(userId: id, fingerprint: fingerprint) }
        await refresh()
        return approval
    }

    /// Cancels a recovery: someone's (owner), or your own from this Mac.
    func cancelRecovery(for userId: Int64) async throws {
        try await perform { try $0.cancelRecovery(userId: userId) }
        await refresh()
    }

    /// Cancels a recovery of your own account, from this Mac; a problem shows as a message.
    func cancelOwnRecovery() async {
        guard let id = identity?.userId else { return }
        do {
            try await cancelRecovery(for: id)
        } catch {
            message = describe(error)
        }
    }

    /// Lets the owner recover your own logins and folders if you lose everything, or stops it.
    func setEscrow(_ on: Bool) async throws {
        if on {
            _ = try await approve(
                reason: "let the owner recover your own logins and folders")
        }
        try await perform { try $0.setEscrow(on: on) }
        identity = try await perform { try $0.identity() }
        users = try await perform { try $0.users() }
    }

    /// Creates this Mac's Secure Enclave keys, wraps the account secret (a new one, unless
    /// recovering) to them, then runs `create` to set up, join or recover. One Touch ID
    /// approval covers the whole thing; with a Keystead `password`, nothing is asked.
    @discardableResult
    private func enroll(
        working: String,
        secret: SymmetricKey = SymmetricKey(size: .bits256),
        password: String? = nil,
        create: @escaping @Sendable (
            _ profilePath: String, _ secret: Data, _ deviceId: String, _ deviceName: String,
            _ signer: SecureEnclaveSigner
        ) throws -> Vault
    ) async -> Bool {
        message = nil
        phase = .working(working)
        do {
            let keys = try newDeviceKeys(secret: secret, password: password)
            let device = keys.device
            try store.save(device)
            readUnlockSetting()

            let signer: SecureEnclaveSigner
            if let ready = keys.signer {
                signer = ready
            } else {
                let context = try await DeviceAuthentication.authenticate(
                    reason: "set up Keystead on this Mac")
                signer = SecureEnclaveSigner(
                    key: try SecureEnclaveSigningKey.restore(from: device.signingKey, context: context),
                    context: context)
            }
            let secretBytes = secret.withUnsafeBytes { Data($0) }
            let profilePath = store.profileURL.path
            let deviceId = device.deviceId
            let deviceName = Self.thisMacName
            let vault = try await Task.detached {
                try create(profilePath, secretBytes, deviceId, deviceName, signer)
            }.value
            try await finishUnlocking(vault, signer: signer)
            return true
        } catch {
            store.removeDevice()
            readUnlockSetting()
            phase = .welcome
            message = describe(error)
            return false
        }
    }

    /// A new Mac's keys for an account secret. Without `password`, Touch ID or the Mac
    /// password opens them, and signing in asks for one. With it, as Settings › Security's
    /// Keystead password: Touch ID, if it's set up, or that password opens them, never the
    /// Mac password, and the sign-in key opens with a secret wrapped to them, so `signer`
    /// signs in now without asking anything.
    private func newDeviceKeys(
        secret: SymmetricKey, password: String?
    ) throws -> (device: DeviceStore.Device, signingKey: SecureEnclaveSigningKey, signer: SecureEnclaveSigner?) {
        guard let password else {
            let agreementKey = try SecureEnclaveDeviceKey.create()
            let signingKey = try SecureEnclaveSigningKey.create()
            let device = DeviceStore.Device(
                deviceId: newDeviceId(),
                agreementKey: agreementKey.dataRepresentation,
                signingKey: signingKey.dataRepresentation,
                accountSecret: try AccountSecretWrap.wrap(secret, to: agreementKey.publicKey))
            return (device, signingKey, nil)
        }
        let passwordKey = try SecureEnclaveDeviceKey.create(password: password)
        let passwordSecret = try AccountSecretWrap.wrap(secret, to: passwordKey.publicKey)
        // The only key that opens the account without Touch ID, so it must: this asks nothing.
        let check = try SecureEnclaveDeviceKey.restore(
            from: passwordKey.dataRepresentation, context: DeviceAuthentication.context(password: password))
        let opened = try AccountSecretWrap.unwrap(passwordSecret, with: check.privateKey)
        guard opened.withUnsafeBytes({ Data($0) }) == secret.withUnsafeBytes({ Data($0) }) else {
            throw AppError("This Mac's new key didn't open your account, so nothing was set up.")
        }
        let signingSecret = SymmetricKey(size: .bits256)
        let credential = signingSecret.withUnsafeBytes { Data($0) }
        let signingKey = try SecureEnclaveSigningKey.create(credential: credential)
        let touchIDKey = SecureEnclaveDeviceKey.createForTouchID()
        let wrapSigning = { (key: SecureEnclaveDeviceKey) in
            try AccountSecretWrap.wrap(signingSecret, to: key.publicKey, info: AccountSecretWrap.signInKeyInfo)
        }
        var device = DeviceStore.Device(
            deviceId: newDeviceId(), agreementKey: nil, signingKey: signingKey.dataRepresentation,
            accountSecret: nil)
        device.passwordUnlock = DeviceStore.PasswordUnlock(
            touchIDKey: touchIDKey?.dataRepresentation,
            touchIDSecret: try touchIDKey.map { try AccountSecretWrap.wrap(secret, to: $0.publicKey) },
            passwordKey: passwordKey.dataRepresentation,
            passwordSecret: passwordSecret,
            touchIDSigningSecret: try touchIDKey.map(wrapSigning),
            passwordSigningSecret: try wrapSigning(passwordKey))
        let signer = SecureEnclaveSigner(
            key: signingKey, context: DeviceAuthentication.context(credential: credential))
        return (device, signingKey, signer)
    }

    // MARK: - Locking

    /// Unlocks: with Touch ID or the Mac password, or with a Keystead password, Touch ID or
    /// `password`, typed on the lock screen. Without one, it's asked for in a dialog, unless
    /// `askForPassword` is off: then without Touch ID it stays locked for the password to be
    /// typed on the lock screen.
    func unlock(password: String? = nil, askForPassword: Bool = true) async {
        #if DEBUG
        if isDemo, demoUnlock != nil {
            await unlockDemo()
            return
        }
        #endif
        message = nil
        let note = lockNote
        unlocking = true
        awayWhileUnlocking = false
        defer {
            unlocking = false
            checkingPassword = false
        }
        do {
            // Before asking: nothing to unlock on a Mac that isn't set up.
            _ = try store.load()
            // A typed password is checked on the lock screen, which shakes if it's wrong;
            // Touch ID and the Mac password ask over the working screen, as before.
            if password == nil {
                lockNote = nil
                phase = .working(Self.unlockingStatus)
            } else {
                checkingPassword = true
            }
            #if DEBUG
            launchSteps = LaunchSteps()
            #endif
            let approval = try await approve(
                reason: "unlock Keystead", password: password, askForPassword: askForPassword)
            launchSteps?.done("approved (Touch ID or a password)")
            checkingPassword = false
            lockNote = nil
            phase = .working(Self.unlockingStatus)
            let (vault, signer) = try await openVault(with: approval)
            launchSteps?.done("opened the vault")
            // A change of the Recovery Kit started here waits: the vault holds the new keys
            // too, for a sync to finish it with.
            if let newSecret = approval.newSecret {
                try vault.resumeKitChange(newSecret: newSecret.withUnsafeBytes { Data($0) })
            }
            try await finishUnlocking(vault, signer: signer)
            if awayWhileUnlocking {
                lockBecauseAway()
            }
        } catch is PasswordNeeded {
            lockNote = note
            phase = .locked
        } catch is WrongPassword {
            // As the login window does: a shake, no message. VoiceOver hears it.
            lockNote = note
            phase = .locked
            wrongPasswords += 1
            NSAccessibility.post(
                element: NSApp as Any, notification: .announcementRequested,
                userInfo: [.announcement: "Wrong password", .priority: NSAccessibilityPriorityLevel.high.rawValue])
        } catch {
            lockNote = note
            phase = .locked
            message = describe(error)
        }
    }

    /// Where unlocking's time goes, in the system log (Console, Keystead Dev, category
    /// `launch`), in Debug builds only: each step's milliseconds, then each request the first
    /// sync made, by path. Nothing secret, nor the server's address.
    nonisolated static let launchLog = Logger(subsystem: "io.github.elquimista.Keystead", category: "launch")

    /// Unlocking's steps being timed, until the first sync after it is done; nil otherwise,
    /// and always in Release builds.
    @ObservationIgnored private var launchSteps: LaunchSteps?

    /// Times unlocking's steps for `launchLog`: each since the one before, and in all.
    final class LaunchSteps {
        private let began = ContinuousClock.now
        private var last = ContinuousClock.now

        func done(_ step: String) {
            let now = ContinuousClock.now
            let took = Self.milliseconds(now - last)
            let all = Self.milliseconds(now - began)
            AppModel.launchLog.notice("\(step, privacy: .public): \(took) ms (\(all) ms in all)")
            last = now
        }

        static func milliseconds(_ duration: Duration) -> Int {
            Int(duration.components.seconds) * 1000 + Int(duration.components.attoseconds / 1_000_000_000_000_000)
        }
    }

    /// A Keystead password typed on the lock screen is being checked.
    private(set) var checkingPassword = false
    /// How many times a wrong Keystead password was typed on the lock screen: each one
    /// shakes the field.
    private(set) var wrongPasswords = 0

    /// What the window says while unlocking, on the lock screen's backdrop.
    static let unlockingStatus = "Unlocking\u{2026}"

    /// Unlocking is under way; and whether the screen locked or the Mac slept meanwhile,
    /// which locks again as soon as it's done.
    @ObservationIgnored private var unlocking = false
    @ObservationIgnored private var awayWhileUnlocking = false
    /// Unlocking is under way, such as while macOS asks for Touch ID: quick search stays open
    /// meanwhile.
    var isUnlocking: Bool { unlocking }

    /// This Mac's approval, just given: the account secret it opened, and the context this
    /// Mac's sign-in key signs with.
    struct Approval {
        /// What was approved with, for a sign-in key from before (Touch ID or the Mac
        /// password open it).
        let context: LAContext
        let secret: SymmetricKey
        /// The random secret that opens a sign-in key made since; nil for one from before.
        let signingSecret: SymmetricKey?
        /// The account's new secret, while a change of its Recovery Kit started on this Mac
        /// waits.
        let newSecret: SymmetricKey?

        /// What the sign-in key signs with: its secret, if it has one, so signing in never
        /// asks; else the approval, which asks again once it has run out.
        var signingContext: LAContext {
            signingSecret.map { DeviceAuthentication.context(credential: $0.withUnsafeBytes { Data($0) }) }
                ?? context
        }
    }

    /// The Keystead password is needed, and wasn't to be asked for in a dialog: the lock
    /// screen has a field for it.
    struct PasswordNeeded: Error {}

    /// Asks for this Mac's approval as it's set to unlock, and opens the account secret
    /// with it: Touch ID or the Mac password; or, with a Keystead password, Touch ID or that
    /// password, never the Mac password. `password` is one typed already, on the lock
    /// screen; without one, it's asked for in a dialog (unless `askForPassword` is off),
    /// when Touch ID isn't available or "Use Keystead Password" is chosen instead.
    func approve(
        reason: String, password: String? = nil, askForPassword: Bool = true
    ) async throws -> Approval {
        let device = try store.load()
        /// What `key` opens: the account secret, the sign-in key's secret if wrapped, and the
        /// account's new secret while a change of its kit waits.
        func open(
            _ key: SecureEnclaveDeviceKey, _ secret: WrappedKey, _ signing: WrappedKey?, _ context: LAContext,
            new: WrappedKey?
        ) throws -> Approval {
            Approval(
                context: context,
                secret: try AccountSecretWrap.unwrap(secret, with: key.privateKey),
                signingSecret: try signing.map {
                    try AccountSecretWrap.unwrap($0, with: key.privateKey, info: AccountSecretWrap.signInKeyInfo)
                },
                newSecret: try new.map { try AccountSecretWrap.unwrap($0, with: key.privateKey) })
        }
        guard let unlock = device.passwordUnlock else {
            let context = try await DeviceAuthentication.authenticate(reason: reason)
            guard let handle = device.agreementKey, let wrapped = device.accountSecret else {
                throw AppError("This Mac's key is missing. Sign out and recover your account with "
                    + "your Recovery Kit.")
            }
            let key = try SecureEnclaveDeviceKey.restore(from: handle, context: context)
            return try open(key, wrapped, device.signingSecret, context, new: device.newAccountSecret)
        }
        if password == nil, let handle = unlock.touchIDKey, let wrapped = unlock.touchIDSecret,
            DeviceAuthentication.touchIDAvailable
        {
            do {
                let context = try await DeviceAuthentication.authenticateWithTouchID(reason: reason)
                let key = try SecureEnclaveDeviceKey.restore(from: handle, context: context)
                return try open(key, wrapped, unlock.touchIDSigningSecret, context, new: unlock.newTouchIDSecret)
            } catch let error as LAError
                where [.userFallback, .biometryLockout, .biometryNotAvailable, .biometryNotEnrolled]
                    .contains(error.code)
            {
                // The Keystead password instead.
            }
        }
        /// What the Keystead password opens; nil if `typed` isn't it.
        func open(password typed: String) throws -> Approval? {
            do {
                let key = try SecureEnclaveDeviceKey.restore(
                    from: unlock.passwordKey, context: DeviceAuthentication.context(password: typed))
                // Without a secret of its own, the sign-in key asks for Touch ID or the Mac
                // password when signing in afresh.
                return try open(
                    key, unlock.passwordSecret, unlock.passwordSigningSecret, LAContext(),
                    new: unlock.newPasswordSecret)
            } catch where DeviceAuthentication.isWrongPassword(error) {
                return nil
            }
        }
        if let password {
            guard let approval = try open(password: password) else { throw WrongPassword() }
            return approval
        }
        guard askForPassword else { throw PasswordNeeded() }
        // A dialog that stays up, and shakes, until the password is right or it's cancelled,
        // as macOS's own password prompts do.
        var approval: Approval?
        var failure: Error?
        let given = PasswordPrompt.ask(reason: reason) { typed in
            do {
                approval = try open(password: typed)
                return approval != nil
            } catch {
                failure = error
                return true
            }
        }
        if let failure { throw failure }
        guard given, let approval else { throw LAError(.userCancel) }
        return approval
    }

    /// The Keystead password typed on the lock screen isn't the one: the field shakes.
    struct WrongPassword: Error {}

    /// Unlocks with a Keystead password from now on: the account secret is wrapped to a key
    /// only that password opens, and to one only Touch ID opens if Touch ID is set up now,
    /// and the key that the Mac password opened is forgotten. Also changes the password.
    ///
    /// The first time, this Mac also gets a new sign-in key, opened by a random secret
    /// wrapped the same way, so signing in to the server never asks for the Mac password:
    /// the server swaps it in, signed by the account (0.22.0). An older server keeps the
    /// old key, and a note says to update it.
    func useKeysteadPassword(_ password: String) async throws {
        let approval = try await approve(reason: unlockSetting == .macPassword
            ? "unlock with a \(appName) password from now on" : "change your \(appName) password")
        var device = try store.load()
        let passwordKey = try SecureEnclaveDeviceKey.create(password: password)
        let passwordSecret = try AccountSecretWrap.wrap(approval.secret, to: passwordKey.publicKey)
        // The key the Mac password opened is forgotten next, so the new one must open the
        // account first: this asks nothing. (The Touch ID key would ask; the password is
        // there if it ever failed.)
        let check = try SecureEnclaveDeviceKey.restore(
            from: passwordKey.dataRepresentation, context: DeviceAuthentication.context(password: password))
        let opened = try AccountSecretWrap.unwrap(passwordSecret, with: check.privateKey)
        guard opened.withUnsafeBytes({ Data($0) }) == approval.secret.withUnsafeBytes({ Data($0) }) else {
            throw AppError("This Mac's new key didn't open your account, so nothing was changed.")
        }
        let signingSecret = try await signingSecret(given: approval.signingSecret, device: &device)
        let touchIDKey = SecureEnclaveDeviceKey.createForTouchID()
        let wrapSigning = { (key: SecureEnclaveDeviceKey) in
            try signingSecret.map {
                try AccountSecretWrap.wrap($0, to: key.publicKey, info: AccountSecretWrap.signInKeyInfo)
            }
        }
        device.passwordUnlock = DeviceStore.PasswordUnlock(
            touchIDKey: touchIDKey?.dataRepresentation,
            touchIDSecret: try touchIDKey.map { try AccountSecretWrap.wrap(approval.secret, to: $0.publicKey) },
            passwordKey: passwordKey.dataRepresentation,
            passwordSecret: passwordSecret,
            touchIDSigningSecret: try touchIDKey.flatMap(wrapSigning),
            passwordSigningSecret: try wrapSigning(passwordKey),
            // A change of the kit waiting keeps its new secret, wrapped to the new keys too.
            newTouchIDSecret: try approval.newSecret.flatMap { new in
                try touchIDKey.map { try AccountSecretWrap.wrap(new, to: $0.publicKey) }
            },
            newPasswordSecret: try approval.newSecret.map {
                try AccountSecretWrap.wrap($0, to: passwordKey.publicKey)
            })
        device.agreementKey = nil
        device.accountSecret = nil
        device.newAccountSecret = nil
        device.signingSecret = nil
        try store.save(device)
        readUnlockSetting()
    }

    /// With a Keystead password, a sign-in key from before (Touch ID or the Mac password
    /// open it) is swapped for one the unlock opens, so macOS stops asking for the Mac
    /// password: after unlocking, quietly, once the server can (0.22.0). The new key's
    /// secret is wrapped to the unlock keys before the server hears of it, so it never
    /// holds a key this Mac couldn't open. A server before 0.22.0, or one out of reach,
    /// leaves it for the next unlock.
    private func upgradeSignInKey() async {
        guard vault != nil, var device = try? store.load(), var unlock = device.passwordUnlock,
            unlock.passwordSigningSecret == nil
        else { return }
        do {
            let secret = SymmetricKey(size: .bits256)
            let credential = secret.withUnsafeBytes { Data($0) }
            let key = try SecureEnclaveSigningKey.create(credential: credential)
            let wrap = { (handle: Data) in
                try AccountSecretWrap.wrap(
                    secret, to: try SecureEnclaveDeviceKey.publicKey(of: handle),
                    info: AccountSecretWrap.signInKeyInfo)
            }
            unlock.passwordSigningSecret = try wrap(unlock.passwordKey)
            unlock.touchIDSigningSecret = try unlock.touchIDKey.map(wrap)
            let newSigner = SecureEnclaveSigner(
                key: key, context: DeviceAuthentication.context(credential: credential))
            try await perform { try $0.replaceDeviceKey(signer: newSigner) }
            device.signingKey = key.dataRepresentation
            device.passwordUnlock = unlock
            try store.save(device)
            signer = newSigner
            readUnlockSetting()
        } catch {
            // Tried again at the next unlock.
        }
    }

    /// The secret that opens this Mac's sign-in key: the one it has, or, for a key from
    /// before, a new key with a new secret, swapped in on the server while unlocked. Nil
    /// when the old key stays: with a note, for a server before 0.22.0; while locked,
    /// quietly, as the next unlock swaps it (`upgradeSignInKey`).
    private func signingSecret(
        given: SymmetricKey?, device: inout DeviceStore.Device
    ) async throws -> SymmetricKey? {
        if let given { return given }
        guard vault != nil else { return nil }
        let secret = SymmetricKey(size: .bits256)
        let credential = secret.withUnsafeBytes { Data($0) }
        let key = try SecureEnclaveSigningKey.create(credential: credential)
        let newSigner = SecureEnclaveSigner(
            key: key, context: DeviceAuthentication.context(credential: credential))
        do {
            try await perform { try $0.replaceDeviceKey(signer: newSigner) }
        } catch let error where describe(error).contains("older than Keystead 0.22.0") {
            message = "Your server is older than Keystead 0.22.0, so macOS still asks for the "
                + "Mac password when \(appName) signs in to it. Update the server, then change "
                + "your \(appName) password to stop that."
            return nil
        }
        device.signingKey = key.dataRepresentation
        signer = newSigner
        return secret
    }

    /// Unlocks with Touch ID or the Mac password again, as at first. The sign-in key stays,
    /// its secret wrapped to the new key.
    func useMacPassword() async throws {
        let approval = try await approve(reason: "unlock with your Mac password from now on")
        var device = try store.load()
        let agreementKey = try SecureEnclaveDeviceKey.create()
        device.agreementKey = agreementKey.dataRepresentation
        device.accountSecret = try AccountSecretWrap.wrap(approval.secret, to: agreementKey.publicKey)
        device.newAccountSecret = try approval.newSecret.map {
            try AccountSecretWrap.wrap($0, to: agreementKey.publicKey)
        }
        device.signingSecret = try approval.signingSecret.map {
            try AccountSecretWrap.wrap($0, to: agreementKey.publicKey, info: AccountSecretWrap.signInKeyInfo)
        }
        device.passwordUnlock = nil
        try store.save(device)
        readUnlockSetting()
    }

    /// Opens this Mac's vault with an approval just given. Doesn't touch the network.
    private func openVault(with approval: Approval) async throws -> (Vault, SecureEnclaveSigner) {
        let device = try store.load()
        let context = approval.signingContext
        let signer = SecureEnclaveSigner(
            key: try SecureEnclaveSigningKey.restore(from: device.signingKey, context: context),
            context: context)
        let secretBytes = approval.secret.withUnsafeBytes { Data($0) }
        let profilePath = store.profileURL.path
        let vault = try await Task.detached {
            try Vault.open(profilePath: profilePath, accountSecret: secretBytes, signer: signer)
        }.value
        return (vault, signer)
    }

    /// Drops the unlocked vault; its keys are freed with it. Where the window was is kept,
    /// by ID, for unlocking to come back to (see `KeptPlace`).
    func lock() {
        #if DEBUG
        // The demo's made-up data, kept for unlocking the demo by hand or in snapshots.
        if isDemo, phase == .unlocked, demoUnlock == nil { keepDemoData() }
        #endif
        stopEditing()
        // After that: a new login not saved is gone, and what was selected before it is back.
        if phase == .unlocked {
            keptPlace = currentPlace()
        }
        autoSyncTask?.cancel()
        autoSyncTask = nil
        // Icons being changed stop: those saved keep theirs, and nothing more is said.
        iconChangeTask?.cancel()
        iconChange = nil
        vault = nil
        signer = nil
        lockNote = nil
        cachedAbilities = nil
        listMemo = nil
        archivedListMemo = nil
        pickerMemo = nil
        applyBuiltSnapshot(.empty)
        // Folders on their way get there, or not, on the server; unlocking shows which.
        foldersMoving = []
        folderGoingTo = nil
        folderAskedAbout = nil
        askedFolderMove = nil
        folders = []
        folderRoles = [:]
        folderIDs = [:]
        // Names, which locking forgets; the IDs on disk bring them back on unlocking.
        expandedFolders = []
        restoredExpandedFolders = false
        users = []
        groups = []
        toChange = []
        health = nil
        TileImages.shared.forget()
        Pictures.shared.forget()
        recentlyDeleted = []
        invites = []
        devices = []
        softwareDevices = nil
        devicesProblem = nil
        hasSynced = false
        search = ""
        sheet = nil
        section = .allLogins
        selectedItemID = nil
        forgetVisits()
        selectedBySection = [:]
        scrolledBySection = [:]
        selectedUserID = nil
        selectedInviteID = nil
        selectedDeletedID = nil
        selectedGroupID = nil
        identity = nil
        copiedName = nil
        message = nil
        approvedNames = []
        kitDevices = []
        kitChange = nil
        kitChanged = false
        kitChangeEnded = nil
        ownerChangeNotice = nil
        revokedInvites = []
        hidesPlainHTTPNotice = false
        phase = .locked
    }

    /// Locks because the user seems to be away (see `AutoLock`), and clears the clipboard if
    /// it still holds a password Keystead copied.
    func lockBecauseAway() {
        guard phase == .unlocked else {
            if unlocking { awayWhileUnlocking = true }
            return
        }
        clipboard.clearNow()
        copiedNoticeTask?.cancel()
        lock()
    }

    /// Locks instead of macOS asking for Touch ID or the Mac password out of the blue.
    /// Signing in to the server again needs this Mac's key, and its approval from unlocking
    /// lasts only minutes: this comes 24 hours after the last sign-in, when the server has
    /// forgotten the session (after a restart, say), or every 15 minutes with a server too
    /// old to renew sessions. Unlocking signs in again.
    private func lockToSignInAgain(_ vault: Vault) async {
        let renews = (try? await Task.detached { try vault.serverRenewsSessions() }.value) ?? true
        guard self.vault === vault else { return }
        lock()
        lockNote = Self.signInAgainNote(serverRenews: renews)
    }

    static func signInAgainNote(serverRenews: Bool) -> String {
        "Unlock to sign in to your team's server again."
            + (serverRenews
                ? "" : " Until your server is on 0.14.0 or later, this comes every 15 minutes.")
    }

    // MARK: - Back where you were

    /// Where the main window was when Keystead locked, for unlocking to come back to: the
    /// rows selected in the sidebar, the logins selected, where each list was scrolled to and
    /// what each last had selected, and who or what was selected under People, Groups and
    /// Recently Deleted. Kept by ID, never by name: names are encrypted, and locking forgets
    /// them. Only in memory, and gone on signing out. What's typed in the search field,
    /// sheets, a login's editing and passwords shown aren't kept.
    private struct KeptPlace {
        var sidebar: Set<KeptSection>
        var logins: Set<ItemSummary.ID>
        var selectedBySection: [KeptSection: Set<ItemSummary.ID>]
        var scrolledBySection: [KeptSection: (row: Int, down: CGFloat)]
        var userID: User.ID?
        var inviteID: PendingInvitation.ID?
        var groupID: GroupSummary.ID?
        var deletedIDs: Set<DeletedLogin.ID>
    }

    /// A sidebar row as it's kept while locked: one folder or several by `placeKey`; any
    /// other row as it is, as none has a name.
    private enum KeptSection: Hashable {
        case row(Section)
        case folders(Set<String>)
    }

    @ObservationIgnored private var keptPlace: KeptPlace?

    /// Where the window is now, as `KeptPlace` keeps it.
    private func currentPlace() -> KeptPlace {
        func keyed<Value>(_ bySection: [Section: Value]) -> [KeptSection: Value] {
            Dictionary(
                bySection.compactMap { section, value in kept(section).map { ($0, value) } },
                uniquingKeysWith: { a, _ in a })
        }
        return KeptPlace(
            sidebar: Set(sidebarSelection.compactMap(kept)),
            logins: selectedItemIDs,
            selectedBySection: keyed(selectedBySection),
            scrolledBySection: keyed(scrolledBySection),
            userID: selectedUserID,
            inviteID: selectedInviteID,
            groupID: selectedGroupID,
            deletedIDs: selectedDeletedIDs)
    }

    /// Puts the window back where it was when Keystead locked, once the logins and folders
    /// are loaded again. What's gone meanwhile isn't brought back: a folder deleted, a login
    /// deleted or moved out of the list shown, a person removed.
    private func bringBackPlace() {
        guard let place = keptPlace else { return }
        keptPlace = nil
        let names = Dictionary(folderIDs.map { ($1, $0) }, uniquingKeysWith: { a, _ in a })
        func keyed<Value>(_ byKept: [KeptSection: Value]) -> [Section: Value] {
            Dictionary(
                byKept.compactMap { kept, value in section(kept, names: names).map { ($0, value) } },
                uniquingKeysWith: { a, _ in a })
        }
        let rows = Set(place.sidebar.compactMap { section($0, names: names) })
        sidebarSelection = rows.isEmpty ? [.allLogins] : rows
        for name in sidebarSelection.compactMap(\.folderName) { reveal(folder: name) }
        selectedBySection = keyed(place.selectedBySection)
        scrolledBySection = keyed(place.scrolledBySection)
        let shown = section ?? .allLogins
        var listed: Set<ItemSummary.ID>
        switch shown {
        case .people, .groups, .recentlyDeleted:
            // Not shown now; kept for going back to a list of logins.
            listed = Set(items.map(\.id))
        default:
            listed = Set(items(matching: "", in: shown).map(\.id))
            if showsArchivedInFolders { listed.formUnion(archivedLogins(in: shown).map(\.id)) }
        }
        selectedItemIDs = place.logins.intersection(listed)
        selectedUserID = place.userID.flatMap { id in users.contains { $0.id == id } ? id : nil }
        selectedGroupID = place.groupID.flatMap { id in groups.contains { $0.id == id } ? id : nil }
        // Loaded once synced: one gone by then leaves its page empty, as when someone else
        // deletes it while you look.
        selectedInviteID = place.inviteID
        selectedDeletedIDs = place.deletedIDs
    }

    /// A sidebar row as `KeptPlace` keeps it; nil for a folder it can't find an ID for.
    private func kept(_ section: Section) -> KeptSection? {
        let names = section.folderNames
        guard !names.isEmpty else { return .row(section) }
        let keys = names.compactMap(placeKey)
        return keys.count == names.count ? .folders(Set(keys)) : nil
    }

    /// The sidebar row a kept one stands for now, with the folders' names by ID; nil if its
    /// folders are gone.
    private func section(_ kept: KeptSection, names: [String: String]) -> Section? {
        switch kept {
        case .row(let section):
            return section
        case .folders(let keys):
            let found = Set(keys.compactMap { folderName(forKey: $0, names: names) })
            guard found.count == keys.count, let first = found.first else { return nil }
            return found.count == 1 ? .folder(first) : .folders(found)
        }
    }

    private func finishUnlocking(_ vault: Vault, signer: SecureEnclaveSigner) async throws {
        self.vault = vault
        self.signer = signer
        // Its syncs are followed by waiting for changes (see `startAutoSync`).
        try vault.willWaitForChanges()
        lockNote = nil
        // The window opens with the copy on this Mac, read and indexed in one off-thread
        // pass, then syncs: the server may be slow or out of reach, and an empty list
        // meanwhile looks like the logins are gone. Password Health waits until after the
        // sync so it doesn't sign in on its own while the sync waits for the vault.
        await reloadLocal(checkingHealth: false)
        TileImages.shared.model = self
        Pictures.shared.model = self
        // Before the window shows, so its lists start where they were.
        bringBackPlace()
        phase = .unlocked
        launchSteps?.done("showed this Mac's copy")
        _ = takeRequestTimings()
        await refresh()
        // Waiting for changes from where that sync left off: started before it was done, the
        // first wait would answer at once and call for the same sync again.
        startAutoSync()
        if launchSteps != nil {
            for request in takeRequestTimings() {
                Self.launchLog.notice(
                    "  \(request.method, privacy: .public) \(request.path, privacy: .public) \(request.status): \(request.millis) ms")
            }
        }
        await upgradeSignInKey()
        launchSteps?.done("checked the sign-in key")
        launchSteps = nil
        // Signed in, while the approval from unlocking still holds. Later uses of the key
        // lock Keystead instead of asking; see `lockToSignInAgain`.
        signer.stopAsking()
    }

    /// Keeps this Mac's copy fresh without a button. With a server that can (0.31.0 and
    /// later), it waits on the server and syncs as soon as anything it can see changes, and
    /// at least every 15 minutes, or every five while waiting fails. With an older one,
    /// every five minutes, or every minute while the owner has invites out, so whoever
    /// joins with one is approved soon after.
    /// Also when Keystead comes back to the front after a minute or more.
    private func startAutoSync() {
        autoSyncTask?.cancel()
        autoSyncTask = Task { [weak self] in
            // Waits and syncs that failed in a row: each waits longer before the next try.
            var failures = 0
            while !Task.isCancelled {
                guard let self, self.phase == .unlocked, self.vault != nil else { return }
                let outcome = await self.waitForChanges()
                guard !Task.isCancelled, self.phase == .unlocked else { return }
                switch outcome {
                case .changed?:
                    // At most every two seconds, while someone saves a lot at once.
                    if let lastSync = self.lastSync {
                        let since = ContinuousClock.now - lastSync
                        if since < .seconds(2) { try? await Task.sleep(for: .seconds(2) - since) }
                    }
                    await self.refresh()
                    failures = self.lastSyncFailed ? failures + 1 : 0
                case .quiet?:
                    failures = 0
                    if let lastSync = self.lastSync, ContinuousClock.now - lastSync < .seconds(15 * 60) {
                        continue
                    }
                    await self.refresh()
                case .unsupported?:
                    failures = 0
                    let invited = self.isOwner && !self.invites.isEmpty
                    try? await Task.sleep(for: .seconds(invited ? 60 : 300))
                    guard !Task.isCancelled, self.phase == .unlocked else { return }
                    await self.refresh()
                case nil:
                    failures += 1
                    // Waits keep failing, as when a proxy cuts them short: sync as before.
                    if self.lastSync.map({ ContinuousClock.now - $0 >= .seconds(300) }) ?? true {
                        await self.refresh()
                    }
                }
                if failures > 0 {
                    // 5 seconds, then 10, 20 and so on, up to five minutes.
                    let seconds = min(5 << min(failures - 1, 6), 300)
                    try? await Task.sleep(for: .seconds(seconds))
                }
            }
        }
        if activationObserver == nil {
            activationObserver = NotificationCenter.default.addObserver(
                forName: NSApplication.didBecomeActiveNotification, object: nil, queue: .main
            ) { [weak self] _ in
                Task { @MainActor in self?.syncIfStale() }
            }
        }
    }

    /// Waits on the server, up to about a minute, for anything a sync would bring. The wait
    /// holds none of the vault's keys, so locking meanwhile frees them at once. Nil if the
    /// server couldn't be reached.
    private func waitForChanges() async -> WaitOutcome? {
        guard let wait = try? await perform({ try $0.beginWait() }) else { return nil }
        return try? await Task.detached { try wait.wait() }.value
    }

    private func syncIfStale() {
        guard phase == .unlocked, vault != nil else { return }
        if let lastSync, ContinuousClock.now - lastSync < .seconds(60) { return }
        Task { await refresh() }
    }

    // MARK: - Reading

    /// Fetches changes and the people on the server. If the server can't be reached,
    /// keeps showing the copy on this Mac.
    func refresh() async {
        // One at a time: a sync asked for during another runs right after it.
        if isSyncing {
            syncAgain = true
            return
        }
        isSyncing = true
        repeat {
            syncAgain = false
            await syncOnce()
        } while syncAgain
        isSyncing = false
        lastSync = .now
        // Not if it locked meanwhile: the next unlock gets its logins afresh.
        if !hasSynced && phase == .unlocked { hasSynced = true }
    }

    private func syncOnce() async {
        var needsReload = false
        var checkInvites = !hasSynced
        do {
            let result = try await perform { try $0.sync() }
            launchSteps?.done("synced")
            // First, even if Keystead locked meanwhile: the vault moved to the new keys, and
            // opens only with the new secret from now on.
            if result.kitChanged {
                keepNewSecret()
                kitChanged = true
            }
            if result.kitChangeEnded {
                dropNewSecret()
            }
            lastSyncFailed = false
            if !result.approved.isEmpty {
                approvedNames += result.approved
            }
            if !result.revokedInvites.isEmpty {
                revokedInvites = result.revokedInvites
            }
            needsReload = result.changed || result.kitChanged || result.kitChangeEnded
                || !result.approved.isEmpty || !result.revokedInvites.isEmpty
            checkInvites = checkInvites || needsReload
            if result.older > 0 || result.serverWentBack {
                // A server restored from a backup looks like this; so does one that lies.
                message = (result.older > 0
                    ? "The server sent older copies of \(result.older) login(s), folder(s) or "
                        + "group(s) than this Mac has already seen; it kept its own."
                    : "The server went back to an earlier point.")
                    + " If it was restored from a backup, save your recent changes again. "
                    + "If not, don't trust it."
            } else if result.rejected > 0 {
                message = "Ignored \(result.rejected) change(s) by someone who isn't approved, who was "
                    + "removed from the team, or who can only view the folder."
            } else if let problem = result.rekeyProblems.first {
                // Copies for someone who recovered say what they are; new keys don't.
                let what = problem.hasPrefix("couldn't")
                    ? problem.prefix(1).uppercased() + problem.dropFirst()
                    : "Couldn't give a folder or group its new key (\(problem))"
                message = what + ". The next sync tries again."
            } else {
                message = nil
            }
        } catch {
            lastSyncFailed = true
            // Locked meanwhile, as to sign in again: the lock screen says why.
            guard phase == .unlocked else { return }
            message = "Couldn't sync (\(reason(error))). Showing the copy on this Mac."
            return
        }
        if needsReload {
            await reloadLocal()
            launchSteps?.done("listed the logins")
        } else if !hasSynced && health == nil {
            // The first sync after unlocking brought nothing new, so `finishUnlocking`'s
            // snapshot still stands; run the deferred initial Password Health check now.
            Task { await checkHealth(quietly: section != .health) }
        }
        // Recently Deleted only while it's shown; showing it or opening Delete fetches it.
        if section == .recentlyDeleted && (!hasSynced || needsReload) {
            await reloadDeleted()
        }
        if checkInvites {
            await reloadInvites()
            launchSteps?.done("fetched the invites")
        }
    }

    /// Sets a property only if its value changed, so the views that show it aren't drawn
    /// again for nothing after a sync that brought nothing new.
    private func update<Value: Equatable>(
        _ keyPath: ReferenceWritableKeyPath<AppModel, Value>, to value: Value
    ) {
        if self[keyPath: keyPath] != value {
            self[keyPath: keyPath] = value
        }
    }

    /// Loads Recently Deleted on its own, like the device list: when it's shown, and after
    /// a sync while it is.
    func reloadDeleted() async {
        #if DEBUG
        if isDemo { return }
        #endif
        do {
            let deleted = try await perform { try $0.deletedLogins() }
            update(\.keepsDeleted, to: deleted != nil)
            update(\.recentlyDeleted, to: deleted ?? [])
        } catch {
            recentlyDeleted = []
        }
    }

    /// Delete All… in the sidebar's menu: shows Recently Deleted as it is now, so what would
    /// go is seen, then asks. With nothing there, its list says so.
    func askToPurgeAll() {
        afterEditing { [self] in
            selectInSidebar([.recentlyDeleted])
            Task {
                await reloadDeleted()
                if section == .recentlyDeleted && !recentlyDeleted.isEmpty {
                    purgeAsked = recentlyDeleted
                }
            }
        }
    }

    /// Brings back a deleted login for everyone who had it. Returns a note if someone else
    /// changed it first, in which case nothing was saved.
    func undelete(_ login: DeletedLogin) async throws -> String? {
        let id = login.itemId
        let outcome = try await perform { try $0.undeleteLogin(itemId: id) }
        await reloadLocal()
        await reloadDeleted()
        if case .saved = outcome {
            section = .allLogins
            selectedItemID = id
        }
        return conflictNote(outcome, doing: "it wasn't brought back")
    }

    /// Recovers logins from Recently Deleted for everyone who had them. One goes as
    /// `undelete` does, and shows in All Logins. Several go fifty to a request with a 0.19.0
    /// server: as Photos recovers, they stay on Recently Deleted, leaving its list as they
    /// go, under a sheet with how far it's got and Stop. Notes say which stayed.
    func recover(_ logins: [DeletedLogin]) async {
        message = nil
        if logins.count == 1 {
            do {
                message = try await undelete(logins[0])
            } catch {
                message = describe(error)
            }
            return
        }
        let ids = logins.map(\.itemId)
        guard !ids.isEmpty else { return }
        let result = await runDeletedJob(ids, sheet: .recoveringDeleted) {
            try $0.undeleteLogins(itemIds: ids, progress: $1)
        }
        await reloadLocal()
        await reloadDeleted()
        guard let result else { return }
        var stayed: [String] = []
        if result.changedFirst > 0 {
            stayed.append("\(result.changedFirst) stayed as someone saved a newer version first.")
        }
        if result.gone > 0 {
            stayed.append("\(result.gone) weren't in Recently Deleted any more: someone recovered "
                + "them or deleted them for good.")
        }
        if !stayed.isEmpty {
            message = "Recovered \(Self.logins(result.broughtBack)). " + stayed.joined(separator: " ")
        }
    }

    /// Deletes logins in Recently Deleted for good: a hundred to a request with a 0.23.0
    /// server, one at a time with an older one. The server lists only logins you can
    /// change, so each is yours to delete. For several, as Finder's Empty Trash does, a
    /// sheet shows how far it's got, logins leave the list as they go, and Stop stops it
    /// after the request under way. Stops at the first that fails and says why; the ones
    /// before it are gone.
    func purge(_ logins: [DeletedLogin]) async {
        let ids = logins.map(\.itemId)
        guard !ids.isEmpty else { return }
        message = nil
        if ids.count == 1 {
            do {
                try await perform { try $0.purgeLogin(itemId: ids[0]) }
            } catch {
                message = describe(error)
            }
        } else {
            _ = await runDeletedJob(ids, sheet: .purgingDeleted) {
                try $0.purgeLogins(itemIds: ids, progress: $1)
            }
        }
        await reloadDeleted()
    }

    /// Runs a job on logins in Recently Deleted under its progress sheet, each leaving the
    /// list as it's done. Says what stopped it, if anything did.
    private func runDeletedJob<T: Sendable>(
        _ ids: [String], sheet job: Sheet,
        _ work: @escaping @Sendable (Vault, ProgressRelay) throws -> T
    ) async -> T? {
        jobProgress = ProgressCount(done: 0, total: ids.count)
        sheet = job
        let relay = ProgressRelay { [weak self] done, total in
            // Not after it's over: the last report can arrive late.
            guard let self, self.jobProgress != nil else { return }
            self.jobProgress = ProgressCount(done: done, total: total)
            let gone = Set(ids.prefix(done))
            self.recentlyDeleted.removeAll { gone.contains($0.itemId) }
            self.selectedDeletedIDs.subtract(gone)
        }
        running = relay
        defer {
            running = nil
            jobProgress = nil
            if sheet?.id == job.id { sheet = nil }
        }
        do {
            return try await perform { try work($0, relay) }
        } catch {
            message = describe(error)
            return nil
        }
    }

    /// Stops the job under way that can stop part way (recovering or deleting logins in
    /// Recently Deleted, or importing), after the request under way.
    func stopJob() {
        running?.stop()
    }

    /// How far a long job on logins has got, for its progress bar: deleting folders or
    /// several logins, recovering or deleting them in Recently Deleted, or importing. Nil
    /// while none is running.
    private(set) var jobProgress: ProgressCount?
    /// The job under way that can be stopped part way, if any.
    @ObservationIgnored private var running: ProgressRelay?

    struct ProgressCount: Equatable {
        /// Logins done so far.
        var done: Int
        var total: Int
    }

    /// Loads the owner's unused invites on its own, like Recently Deleted. A server older
    /// than 0.16.0 lists none; if it can't be asked, the ones already shown stay.
    func reloadInvites() async {
        #if DEBUG
        if isDemo { return }
        #endif
        guard isOwner else { return }
        do {
            update(\.invites, to: try await perform { try $0.pendingInvites() } ?? [])
        } catch {}
    }

    /// Loads the device list on its own, so an older server that has no device list
    /// doesn't make syncing look broken. Asked for where it's shown, not on every sync.
    func reloadDevices() async {
        #if DEBUG
        if isDemo { return }
        #endif
        do {
            update(\.devices, to: try await perform { try $0.devices() })
            devicesProblem = nil
        } catch {
            devices = []
            devicesProblem = describe(error)
        }
    }

    /// Asks the server, as the owner, about devices without a security chip: what's shown
    /// stays if it can't be asked.
    func reloadSoftwareDevices() async {
        #if DEBUG
        if isDemo { return }
        #endif
        guard isOwner else { return }
        do {
            update(\.softwareDevices, to: try await perform { try $0.softwareDevices() })
        } catch {}
    }

    /// Lets the team use such devices from now on, or no longer (owner only). Those added
    /// already stay.
    func takeSoftwareDevices(_ allowed: Bool) async throws {
        #if DEBUG
        if isDemo {
            softwareDevices?.allowed = allowed
            return
        }
        #endif
        try await perform { try $0.takeSoftwareDevices(allowed: allowed) }
        softwareDevices?.allowed = allowed
    }

    func password(of item: ItemSummary) async throws -> String {
        #if DEBUG
        if isDemo { return Self.demoPassword(of: item) }
        #endif
        return try await perform { try $0.password(itemId: item.id) }
    }

    /// Copies a password to this Mac's clipboard only, cleared after 30 seconds. A login that
    /// signs in another way has none: its username, the address or account, is copied
    /// instead, so Return, a double-click or ⌘C never empties the clipboard. Returns whether
    /// anything was copied, as the others here do.
    @discardableResult
    func copyPassword(of item: ItemSummary) async -> Bool {
        if item.signsIn { return copyUsername(of: item) }
        return await copySecret(item.passwordWord, of: item) { try await self.password(of: item) }
    }

    /// Copies a secret of a login's to this Mac's clipboard only, cleared after 30 seconds,
    /// and says so; or if there's none, as a login saved without a password, says that, and
    /// leaves the clipboard as it was.
    private func copySecret(
        _ what: String, of item: ItemSummary, _ secret: () async throws -> String
    ) async -> Bool {
        do {
            let text = try await secret()
            guard !text.isEmpty else { return noteNone(what, of: item) }
            clipboard.copy(text)
            noteCopied(what, of: item)
            return true
        } catch {
            message = describe(error)
            return false
        }
    }

    /// One of a login's custom fields, decrypted for copying it.
    func fieldValue(_ name: String, of item: ItemSummary) async throws -> String {
        #if DEBUG
        if isDemo { return Self.demoFieldValue(name) }
        #endif
        let id = item.id
        return try await perform { try $0.fieldValue(itemId: id, name: name) }
    }

    /// Copies a custom field's value the way passwords are copied: to this Mac's clipboard
    /// only, cleared after 30 seconds. One shown rather than hidden isn't secret, so it's
    /// copied as a username is, and stays.
    @discardableResult
    func copyField(_ name: String, of item: ItemSummary) async -> Bool {
        if let shown = item.shownField(name) { return copy(shown, as: name, of: item) }
        return await copySecret(name, of: item) { try await self.fieldValue(name, of: item) }
    }

    /// A login's current one-time code, if it has one-time codes.
    func oneTimeCode(of item: ItemSummary) async throws -> OneTimeCode? {
        #if DEBUG
        if isDemo {
            let now = UInt64(Date().timeIntervalSince1970)
            return item.hasOneTimeCode ? OneTimeCode(code: "492039", period: 30, remaining: 30 - now % 30) : nil
        }
        #endif
        let id = item.id
        return try await perform { try $0.oneTimeCode(itemId: id) }
    }

    /// Copies a login's current one-time code the way passwords are copied.
    @discardableResult
    func copyOneTimeCode(of item: ItemSummary) async -> Bool {
        await copySecret("one-time code", of: item) { try await self.oneTimeCode(of: item)?.code ?? "" }
    }

    /// Says that a login has nothing of the kind to copy.
    private func noteNone(_ what: String, of item: ItemSummary) -> Bool {
        nothingCopied = "\(item.name) has no \(what)."
        message = nothingCopied
        return false
    }

    /// Says what was copied, in place of what was copied before: a secret until the
    /// clipboard clears, anything else long enough to read.
    private func noteCopied(_ what: String, of item: ItemSummary, clears: Bool = true) {
        // What a login had none of, said before this, is over.
        if let nothingCopied, message == nothingCopied { message = nil }
        nothingCopied = nil
        copiedWhat = what
        copiedName = item.name
        copiedClears = clears
        copiedItemID = item.id
        copiedUntil = clears ? Date.now.addingTimeInterval(TimeInterval(SecureClipboard.clearAfter.components.seconds)) : nil
        recentItemIDs = Array(([item.id] + recentItemIDs.filter { $0 != item.id }).prefix(Self.recentCount))
        copiedNoticeTask?.cancel()
        copiedNoticeTask = Task {
            try? await Task.sleep(for: clears ? SecureClipboard.clearAfter : .seconds(5))
            if !Task.isCancelled { copiedName = nil }
        }
    }

    /// The notice about the last copy, while it shows.
    var copiedNotice: String? {
        guard let copiedName else { return nil }
        return "Copied the \(copiedWhat) for \(copiedName)."
            + (copiedClears ? " It clears in 30 seconds." : "")
    }

    func dismissMessage() {
        message = nil
    }

    func dismissApproved() {
        approvedNames = []
    }

    func dismissPlainHTTPNotice() {
        hidesPlainHTTPNotice = true
    }

    /// Quitting ends the timer that clears a copied password, so it's cleared now.
    func clearClipboardBeforeQuitting() {
        clipboard.clearNow()
    }

    /// Copies an invite or add-device line the way passwords are copied: to this Mac only,
    /// hidden from clipboard managers, and cleared after 30 seconds. Until it's used,
    /// whoever has it can join the team or add a device.
    func copyLine(_ line: String) {
        clipboard.copy(line)
    }

    /// Copies a login's username, which isn't secret, to the clipboard as it is.
    @discardableResult
    func copyUsername(of item: ItemSummary) -> Bool {
        copy(item.username, as: "username", of: item)
    }

    /// Copies a login's URL (⇧⌘U, ⇧⌘Return in quick search and the menu bar panel). It isn't
    /// secret, so it stays on the clipboard, as a username does.
    @discardableResult
    func copyURL(of item: ItemSummary) -> Bool {
        copy(item.url, as: "URL", of: item)
    }

    /// Copies something of a login's that isn't secret, like its URL, to the clipboard as it
    /// is, saying so in place of what was copied before; or says there's none, as of a custom
    /// field left empty.
    @discardableResult
    func copy(_ text: String, as what: String, of item: ItemSummary) -> Bool {
        guard !text.isEmpty else { return noteNone(what, of: item) }
        Self.pasteboard.clearContents()
        Self.pasteboard.setString(text, forType: .string)
        noteCopied(what, of: item, clears: false)
        return true
    }

    // MARK: - Changing things (each throws, so the sheet that asked can show why)

    /// Adds a login to `folder`, or with none as yours alone until you share it. Returns
    /// its id, to show it.
    @discardableResult
    func addLogin(folder: String?, _ fields: LoginFields) async throws -> ItemSummary.ID {
        #if DEBUG
        if isDemo {
            let id = UUID().uuidString.lowercased()
            items.append(ItemSummary(
                id: id, folder: folder, name: fields.name, username: fields.username,
                url: fields.url, owner: nil, sharedWith: [], sharedWithGroups: [],
                sharedWithMe: false, role: .manage, hasOneTimeCode: !fields.oneTimeCode.isEmpty,
                fields: fields.fields.map(\.name), description: fields.description,
                passwordLabel: fields.passwordLabel, tileColor: fields.tileColor,
                tileIcon: fields.tileIcon, tileImageId: fields.tileImage?.isEmpty == false ? "demo" : "",
                signIn: fields.signIn, signInName: Keystead.signInName(with: fields.signIn),
                signInLogin: fields.signInLogin, archivedAt: nil, archiveReason: "", related: fields.related,
                shownFields: fields.fields.filter { !$0.hidden }))
            return id
        }
        #endif
        let id = try await perform { try $0.addLogin(folder: folder, fields: fields) }
        await reloadLocal()
        return id
    }

    /// A login's password and notes, decrypted for showing or editing.
    func details(of item: ItemSummary) async throws -> LoginDetails {
        #if DEBUG
        if isDemo {
            return LoginDetails(
                password: Self.demoPassword(of: item),
                notes: "Recovery codes are in the safe.\nThe hardware key is with Mo; ask before using it.",
                oneTimeCode: item.hasOneTimeCode
                    ? "otpauth://totp/AWS:root?secret=JBSWY3DPEHPK3PXP&issuer=AWS" : "",
                fields: item.fields.map { name in
                    item.shownFields.first { $0.name == name }
                        ?? LoginField(name: name, value: Self.demoFieldValue(name))
                })
        }
        #endif
        return try await perform { try $0.details(itemId: item.id) }
    }

    /// Whether the server keeps people's pictures (0.28.0 and later).
    func serverTakesAvatars() async -> Bool {
        #if DEBUG
        if isDemo { return true }
        #endif
        if cachedAbilities?.avatars == true { return true }
        let takes = (try? await perform { try $0.serverTakesAvatars() }) ?? false
        if takes { cachedAbilities?.avatars = true }
        return takes
    }

    /// Someone's picture by its contents, as the people list says; empty without one.
    func avatarID(of userID: Int64) -> String {
        userByID[userID]?.avatarId ?? ""
    }

    /// Someone's picture, a PNG, for drawing it; nil without one.
    func avatar(of userID: Int64) async -> Data? {
        #if DEBUG
        if isDemo { return demoAvatars[userID] }
        #endif
        return try? await perform { try $0.avatar(userId: userID) }
    }

    /// Sets your picture for everyone in the team: drawn by the shared client as everyone
    /// sees it (its middle, 128 pixels square), then signed and saved.
    func setAvatar(_ picture: NSImage) async throws {
        guard let data = Self.pngData(of: picture) else { throw AppError("That picture can\u{2019}t be read.") }
        let png = try await Task.detached { try avatarPicture(image: data) }.value
        #if DEBUG
        if isDemo {
            try? await Task.sleep(for: .milliseconds(300))
            showDemoAvatar(png)
            return
        }
        #endif
        try await perform { try $0.setAvatar(png: png) }
        Pictures.shared.keep(png, as: tileImageId(png: png))
        update(\.users, to: try await perform { try $0.knownUsers() })
    }

    /// Takes your picture away, for everyone in the team: your initials again.
    func removeAvatar() async throws {
        #if DEBUG
        if isDemo {
            showDemoAvatar(nil)
            return
        }
        #endif
        try await perform { try $0.removeAvatar() }
        update(\.users, to: try await perform { try $0.knownUsers() })
    }

    /// Whose account this Mac keeps, and its server, read from its profile without
    /// unlocking, for the lock screen; nil without one.
    func lockedAccount() async -> LockedAccount? {
        #if DEBUG
        if isDemo { return LockedAccount(name: "Olivia", server: "https://keys.example.com", avatar: demoAvatars[1]) }
        #endif
        let path = store.profileURL.path
        return await Task.detached { Keystead.lockedAccount(profilePath: path) }.value
    }

    /// Whether the server stores a login's website icon (0.27.0 and later).
    func serverTakesWebsiteIcons() async -> Bool {
        #if DEBUG
        if isDemo { return true }
        #endif
        if cachedAbilities?.websiteIcons == true { return true }
        let takes = (try? await perform { try $0.serverTakesWebsiteIcons() }) ?? false
        if takes { cachedAbilities?.websiteIcons = true }
        return takes
    }

    /// All five server abilities `LoginEditor` asks for, checked in a single vault call (or
    /// immediately from memory once known).
    func editorAbilities() async -> LocalAbilities {
        #if DEBUG
        if isDemo {
            return LocalAbilities(
                namesPasswords: true, tiles: true, websiteIcons: true,
                signIn: true, related: true, archive: true, avatars: true)
        }
        #endif
        if let cached = cachedAbilities, cached.websiteIcons {
            return cached
        }
        let fetched = try? await perform { vault in
            let namesPasswords = try vault.serverNamesPasswords()
            return LocalAbilities(
                namesPasswords: namesPasswords,
                tiles: try vault.serverTakesTiles(),
                websiteIcons: try vault.serverTakesWebsiteIcons(),
                signIn: try vault.serverTakesSignIn(),
                related: try vault.serverTakesRelated(),
                archive: try vault.serverTakesRelated(),
                avatars: try vault.serverTakesAvatars())
        }
        if let fetched {
            cachedAbilities = fetched
            if keepsDeleted == nil && fetched.namesPasswords { keepsDeleted = true }
            return fetched
        }
        return cachedAbilities ?? LocalAbilities(
            namesPasswords: false, tiles: false, websiteIcons: false,
            signIn: false, related: false, archive: false, avatars: false)
    }

    /// Archives logins whose accounts are no longer in use, for everyone who has them, with
    /// why in a few words (or nothing). Those you can only view, or already archived, stay.
    func archive(_ logins: [ItemSummary], reason: String) async throws {
        let ids = logins.filter { $0.role != .view && !$0.isArchived }.map(\.id)
        guard !ids.isEmpty else { return }
        #if DEBUG
        if isDemo {
            let now = Int64(Date().timeIntervalSince1970)
            for index in items.indices where ids.contains(items[index].id) {
                items[index].archivedAt = now
                items[index].archiveReason = reason.trimmed
            }
            return
        }
        #endif
        _ = try await perform { try $0.archiveLogins(itemIds: ids, reason: reason) }
        await reloadLocal()
    }

    /// Brings archived logins back into use, for everyone who has them, each in its folder.
    /// They're shown back in use at once, as Mail moves a message the moment it's asked: their
    /// tiles take their colour again and they leave Archive, while the server catches up in
    /// one batch. The reload after it puts back any it didn't take, saying why.
    func unarchive(_ logins: [ItemSummary]) async {
        let ids = Set(logins.filter { $0.role != .view && $0.isArchived }.map(\.id))
        guard !ids.isEmpty else { return }
        // In one go: each change to the list works out its search text again.
        items = items.map { item in
            guard ids.contains(item.id) else { return item }
            var item = item
            item.archivedAt = nil
            item.archiveReason = ""
            item.archivedWith = nil
            return item
        }
        #if DEBUG
        if isDemo { return }
        #endif
        do {
            _ = try await perform { try $0.unarchiveLogins(itemIds: Array(ids)) }
        } catch {
            message = describe(error)
        }
        await reloadLocal()
    }

    /// Archives a folder as a whole, for everyone who has it: its logins and those in the
    /// folders inside it, with why in a few words (or nothing), so it moves to Archive with
    /// them, shown open there. Ones you can only view stay in use, and so does the folder.
    func archiveFolder(_ folder: String, reason: String) async throws {
        #if DEBUG
        if isDemo {
            // As the core does it.
            let inside = Set(logins(inside: folder).map(\.id))
            let allArchived = logins(inside: folder).allSatisfy(\.isArchived)
            let now = Int64(Date().timeIntervalSince1970)
            items = items.map { item in
                guard inside.contains(item.id), item.role != .view else { return item }
                var item = item
                if !item.isArchived {
                    item.archivedAt = now
                    item.archiveReason = reason.trimmed
                    item.archivedWith = folder
                } else if allArchived {
                    item.archivedWith = folder
                }
                return item
            }
            showsArchivedFolders = true
            reveal(folder: folder)
            return
        }
        #endif
        _ = try await perform { try $0.archiveFolder(folder: folder, reason: reason) }
        showsArchivedFolders = true
        reveal(folder: folder)
        await reloadLocal()
    }

    /// Brings an archived folder back into use, for everyone who has it: the logins archived
    /// with it, at once, as `unarchive` does, so it's back under Folders straight away. Those
    /// archived on their own stay archived, folded in its list.
    func unarchiveFolder(_ folder: String) async {
        let ids = Set(logins(inside: folder)
            .filter { $0.role != .view && $0.isArchived && $0.archivedWith == folder }
            .map(\.id))
        guard !ids.isEmpty else { return }
        items = items.map { item in
            guard ids.contains(item.id) else { return item }
            var item = item
            item.archivedAt = nil
            item.archiveReason = ""
            item.archivedWith = nil
            return item
        }
        reveal(folder: folder)
        #if DEBUG
        if isDemo { return }
        #endif
        do {
            _ = try await perform { try $0.unarchiveFolder(folder: folder) }
        } catch {
            message = describe(error)
        }
        await reloadLocal()
    }

    /// Whether the server stores how a login signs in when it has no password (0.27.0 and
    /// later).
    func serverTakesSignIn() async -> Bool {
        #if DEBUG
        if isDemo { return true }
        #endif
        return (try? await perform { try $0.serverTakesSignIn() }) ?? false
    }

    /// Whether the server stores related logins (0.27.0 and later).
    func serverTakesRelated() async -> Bool {
        #if DEBUG
        if isDemo { return true }
        #endif
        return (try? await perform { try $0.serverTakesRelated() }) ?? false
    }

    /// The logins that may hold the mailbox or account a login signs in with, to offer for
    /// linking it: on a mail service's site, or on that account's own, and with `username`
    /// once one is typed. `itemID`, the login itself, is left out.
    func signInCandidates(with: String, username: String, itemID: ItemSummary.ID) async -> [ItemSummary.ID] {
        #if DEBUG
        if isDemo {
            // The demo's one mailbox and Google login, with that address.
            return items.filter {
                $0.id != itemID && !$0.signsIn && $0.url.contains("google.com")
                    && (username.isEmpty || $0.username == username)
            }.map(\.id)
        }
        #endif
        let id = itemID == Self.newLoginID ? "" : itemID
        return (try? await perform {
            try $0.signInCandidates(with: with, username: username, itemId: id)
        }) ?? []
    }

    /// The icon of the website `url` is on, as a login keeps it: one another login already
    /// keeps for that site, or fetched from the site itself, once.
    func websiteIcon(for url: String) async throws -> Data {
        #if DEBUG
        if isDemo {
            try? await Task.sleep(for: .milliseconds(400))
            return Self.demoWebsiteIcon
        }
        #endif
        return try await perform { try $0.websiteIcon(url: url) }
    }

    /// The icon of the website `url` is on, fetched afresh from the site even if a login
    /// already keeps one, for Get from Website. Needs no vault.
    func freshWebsiteIcon(for url: String) async throws -> Data {
        #if DEBUG
        if isDemo {
            try? await Task.sleep(for: .milliseconds(400))
            return Self.demoWebsiteIcon
        }
        #endif
        return try await Task.detached { try fetchWebsiteIcon(url: url) }.value
    }

    /// A picture of the user's own, as PNG data, drawn as a login keeps it (by the shared
    /// client, off the main thread). Needs no vault.
    func pictureForTile(from data: Data) async throws -> Data {
        try await Task.detached { try tilePicture(image: data) }.value
    }

    /// A picture as PNG data for the client to draw on a tile, no bigger than 512 points on
    /// its longer side, so a huge screenshot stays quick. Nil if it has no size.
    static func pngData(of image: NSImage) -> Data? {
        let size = image.size
        guard size.width >= 1, size.height >= 1 else { return nil }
        let scale = min(1, 512 / max(size.width, size.height))
        let width = max(1, Int((size.width * scale).rounded()))
        let height = max(1, Int((size.height * scale).rounded()))
        guard let bitmap = NSBitmapImageRep(
            bitmapDataPlanes: nil, pixelsWide: width, pixelsHigh: height, bitsPerSample: 8,
            samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB,
            bytesPerRow: 0, bitsPerPixel: 0)
        else { return nil }
        NSGraphicsContext.saveGraphicsState()
        NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: bitmap)
        image.draw(in: NSRect(x: 0, y: 0, width: width, height: height))
        NSGraphicsContext.restoreGraphicsState()
        return bitmap.representation(using: .png, properties: [:])
    }

    /// The website icon a login keeps, for drawing its tile; nil for none or if it can't be
    /// opened.
    func tileImage(of itemID: String) async -> Data? {
        #if DEBUG
        if isDemo { return Self.demoWebsiteIcon }
        #endif
        let data = try? await perform { try $0.tileImage(itemId: itemID) }
        return data?.isEmpty == false ? data : nil
    }

    /// Several logins' icons changing at once, from the Icon menu: how far it's got, and
    /// which logins are still waiting, for their rows' spinners.
    struct IconChange: Equatable {
        enum Kind { case websiteIcons, picture, reset }
        let kind: Kind
        let total: Int
        var done = 0
        var waiting: Set<ItemSummary.ID>
        /// Stop was clicked: what's under way finishes, then nothing more is saved.
        var stopping = false
    }

    private(set) var iconChange: IconChange?
    @ObservationIgnored private var iconChangeTask: Task<Void, Never>?

    /// Whether a login can take its website's icon from the Icon menu: you can change it, it
    /// has a website, and it doesn't keep its icon yet. Get from Website in the tile popover
    /// fetches one it keeps afresh.
    func canUseWebsiteIcon(_ login: ItemSummary) -> Bool {
        login.role != .view && login.tileImageId.isEmpty
            && !login.url.trimmingCharacters(in: .whitespaces).isEmpty
    }

    /// Whether a login's tile can go back to its letter: you can change it, and it has a
    /// colour, symbol, emoji or website icon of its own.
    func canResetIcon(_ login: ItemSummary) -> Bool {
        login.role != .view
            && !(login.tileColor.isEmpty && login.tileIcon.isEmpty && login.tileImageId.isEmpty)
    }

    /// Whether a login can have a picture put on its tile: you can change it.
    func canPutPicture(_ login: ItemSummary) -> Bool {
        login.role != .view
    }

    /// Paste Image: puts the picture that's copied on these logins' tiles, one picture for
    /// them all, as for several logins of a site that won't give its icon.
    func pasteImage(on logins: [ItemSummary]) {
        guard let picture = NSImage(pasteboard: Self.pasteboard) else {
            message = "There\u{2019}s no picture to paste. Copy one first: from a web page, "
                + "Preview or a screenshot."
            return
        }
        usePicture(picture, on: logins)
    }

    /// Puts a picture, pasted or dropped, on these logins' tiles: drawn once as a login
    /// keeps it, then saved in each one you can change.
    func usePicture(_ picture: NSImage, on logins: [ItemSummary]) {
        // Not while another is under way, even before it shows.
        guard iconChangeTask == nil, logins.contains(where: canPutPicture) else { return }
        guard let data = Self.pngData(of: picture) else {
            message = "That picture can\u{2019}t be read."
            return
        }
        let ids = logins.filter(canPutPicture).map(\.id)
        iconChangeTask = Task { await putPicture(data, on: ids) }
    }

    /// Gives these logins their site's icon, as Use Site Icon in the tile popover does:
    /// each site fetched once, from the site only, a few sites at a time, and each login
    /// saved as its icon arrives, so its tile changes then. Ones that can't take one (see
    /// `canUseWebsiteIcon`) stay as they are. One note at the end names any site that gave
    /// no icon.
    func useWebsiteIcons(_ logins: [ItemSummary]) {
        // Not while another is under way, even before it shows.
        guard iconChangeTask == nil, logins.contains(where: canUseWebsiteIcon) else { return }
        iconChangeTask = Task { await getWebsiteIcons(logins.filter(canUseWebsiteIcon).map(\.id)) }
    }

    /// What Use Site Icons does, for its tooltip: a site's icon is the one any of your logins
    /// keeps for it, pasted or fetched, so a site that won't give its icon needs it only once.
    static let useSiteIconsHelp = "Uses the icon another of your logins keeps for each site, "
        + "or else fetches it from the website"

    /// Puts these logins' tiles back to their letter on the automatic colour, as Reset in the
    /// tile popover does.
    func resetIcons(_ logins: [ItemSummary]) {
        // Not while another is under way, even before it shows.
        guard iconChangeTask == nil, logins.contains(where: canResetIcon) else { return }
        iconChangeTask = Task { await resetTiles(logins.filter(canResetIcon).map(\.id)) }
    }

    /// Stops changing icons: the logins already changed keep their new icon.
    func stopChangingIcons() {
        guard iconChange != nil else { return }
        iconChange?.stopping = true
        iconChangeTask?.cancel()
    }

    /// How many sites are fetched at once.
    private static let websiteIconsAtOnce = 4

    private func getWebsiteIcons(_ ids: [ItemSummary.ID]) async {
        defer { iconChangeTask = nil }
        guard await serverTakesWebsiteIcons() else {
            message = "Site icons need your team\u{2019}s server on Keystead 0.27.0 or later. "
                + "Ask whoever runs it to update it."
            return
        }
        let jobs: [WebsiteIconJob]
        do {
            jobs = try await websiteIconJobs(ids)
        } catch {
            message = describe(error)
            return
        }
        let total = jobs.reduce(0) { $0 + $1.itemIds.count }
        guard total > 0 else { return }
        iconChange = IconChange(kind: .websiteIcons, total: total, waiting: Set(jobs.flatMap(\.itemIds)))
        defer { iconChange = nil }
        // Only plain values go to the tasks fetching.
        let fetches = jobs.map { (url: $0.url, saved: $0.saved) }
        var demoDelay = Duration.zero
        #if DEBUG
        if isDemo { demoDelay = demoIconDelay }
        #endif
        var got = 0
        var sitesWithout: [String] = []
        var changedFirst = 0
        var problem: String?
        await withTaskGroup(of: (Int, Data?).self) { group in
            var started = 0
            func start() {
                guard started < fetches.count else { return }
                let index = started
                let fetch = fetches[index]
                group.addTask { (index, await Self.websiteIcon(fetch.url, saved: fetch.saved, demoDelay: demoDelay)) }
                started += 1
            }
            for _ in 0..<Self.websiteIconsAtOnce { start() }
            arriving: while let (index, icon) = await group.next() {
                let job = jobs[index]
                if Task.isCancelled { break }
                if let icon {
                    do {
                        let outcome = try await saveTileImages(icon, to: job.itemIds)
                        got += Int(outcome.changed)
                        changedFirst += Int(outcome.changedFirst)
                        showTileIcon(icon, on: Set(job.itemIds))
                    } catch {
                        problem = describe(error)
                        break arriving
                    }
                } else {
                    sitesWithout.append(job.site)
                }
                iconChange?.done += job.itemIds.count
                iconChange?.waiting.subtract(job.itemIds)
                start()
            }
            group.cancelAll()
        }
        // Locked meanwhile: nothing to reload or say.
        guard stillUnlocked else { return }
        await reloadAfterIcons()
        var notes: [String] = []
        if !sitesWithout.isEmpty {
            let sites = Self.sites(sitesWithout)
            notes.append(got == 0
                ? "Couldn\u{2019}t get \(sitesWithout.count == 1 ? "an icon" : "icons") from \(sites)."
                : "Got \(got == 1 ? "a site icon for 1 login" : "site icons for \(got) logins"), "
                    + "but none from \(sites).")
        }
        if changedFirst > 0 { notes.append(Self.changedFirstNote(changedFirst, kept: "icon")) }
        if let problem { notes.append(problem) }
        if !notes.isEmpty { message = notes.joined(separator: " ") }
    }

    private func putPicture(_ data: Data, on ids: [ItemSummary.ID]) async {
        defer { iconChangeTask = nil }
        guard await serverTakesWebsiteIcons() else {
            message = "Pictures on tiles need your team\u{2019}s server on Keystead 0.27.0 or later. "
                + "Ask whoever runs it to update it."
            return
        }
        let png: Data
        do {
            png = try await pictureForTile(from: data)
        } catch {
            message = "That picture can\u{2019}t be used: \(describe(error))."
            return
        }
        iconChange = IconChange(kind: .picture, total: ids.count, waiting: Set(ids))
        defer { iconChange = nil }
        var changedFirst = 0
        var problem: String?
        #if DEBUG
        if isDemo {
            for id in ids {
                if Task.isCancelled { break }
                try? await Task.sleep(for: demoIconDelay)
                showTileIcon(png, on: [id])
                iconChange?.done += 1
                iconChange?.waiting.remove(id)
            }
        } else {
            let chunkSize = 100
            for start in stride(from: 0, to: ids.count, by: chunkSize) {
                if Task.isCancelled { break }
                let chunk = Array(ids[start..<min(start + chunkSize, ids.count)])
                do {
                    let result = try await saveTileImages(png, to: chunk)
                    changedFirst += Int(result.changedFirst)
                    showTileIcon(png, on: Set(chunk))
                } catch {
                    problem = describe(error)
                    break
                }
                iconChange?.done += chunk.count
                iconChange?.waiting.subtract(chunk)
            }
        }
        #else
        let chunkSize = 100
        for start in stride(from: 0, to: ids.count, by: chunkSize) {
            if Task.isCancelled { break }
            let chunk = Array(ids[start..<min(start + chunkSize, ids.count)])
            do {
                let result = try await saveTileImages(png, to: chunk)
                changedFirst += Int(result.changedFirst)
                showTileIcon(png, on: Set(chunk))
            } catch {
                problem = describe(error)
                break
            }
            iconChange?.done += chunk.count
            iconChange?.waiting.subtract(chunk)
        }
        #endif
        // Locked meanwhile: nothing to reload or say.
        guard stillUnlocked else { return }
        await reloadAfterIcons()
        var notes: [String] = []
        if changedFirst > 0 { notes.append(Self.changedFirstNote(changedFirst, kept: "icon")) }
        if let problem { notes.append(problem) }
        if !notes.isEmpty { message = notes.joined(separator: " ") }
    }

    private func resetTiles(_ ids: [ItemSummary.ID]) async {
        defer { iconChangeTask = nil }
        iconChange = IconChange(kind: .reset, total: ids.count, waiting: Set(ids))
        defer { iconChange = nil }
        var changedFirst = 0
        var problem: String?
        #if DEBUG
        if isDemo {
            for id in ids {
                if Task.isCancelled { break }
                try? await Task.sleep(for: demoIconDelay)
                showLetters(on: [id])
                iconChange?.done += 1
                iconChange?.waiting.remove(id)
            }
        } else {
            let chunkSize = 100
            for start in stride(from: 0, to: ids.count, by: chunkSize) {
                if Task.isCancelled { break }
                let chunk = Array(ids[start..<min(start + chunkSize, ids.count)])
                do {
                    let result = try await perform { try $0.resetTiles(itemIds: chunk) }
                    changedFirst += Int(result.changedFirst)
                    showLetters(on: Set(chunk))
                } catch {
                    problem = describe(error)
                    break
                }
                iconChange?.done += chunk.count
                iconChange?.waiting.subtract(chunk)
            }
        }
        #else
        let chunkSize = 100
        for start in stride(from: 0, to: ids.count, by: chunkSize) {
            if Task.isCancelled { break }
            let chunk = Array(ids[start..<min(start + chunkSize, ids.count)])
            do {
                let result = try await perform { try $0.resetTiles(itemIds: chunk) }
                changedFirst += Int(result.changedFirst)
                showLetters(on: Set(chunk))
            } catch {
                problem = describe(error)
                break
            }
            iconChange?.done += chunk.count
            iconChange?.waiting.subtract(chunk)
        }
        #endif
        // Locked meanwhile: nothing to reload or say.
        guard stillUnlocked else { return }
        await reloadAfterIcons()
        var notes: [String] = []
        if changedFirst > 0 { notes.append(Self.changedFirstNote(changedFirst, kept: "icon")) }
        if let problem { notes.append(problem) }
        if !notes.isEmpty { message = notes.joined(separator: " ") }
    }

    /// The icon for a site: the one a login already keeps, or fetched from the site, off the
    /// main thread and outside the vault. Nil if the site gave none or couldn't be reached.
    private nonisolated static func websiteIcon(_ url: String, saved: Data?, demoDelay: Duration) async -> Data? {
        if let saved { return saved }
        #if DEBUG
        if demoDelay > .zero {
            // AWS slower, so a snapshot catches one icon got and one still coming.
            try? await Task.sleep(for: url.contains("aws") ? demoDelay * 3 : demoDelay)
            // The demo's AWS has no icon, to show the note naming it.
            return url.contains("aws") ? nil : demoWebsiteIcon
        }
        #endif
        return try? await Task.detached { try fetchWebsiteIcon(url: url) }.value
    }

    private func websiteIconJobs(_ ids: [ItemSummary.ID]) async throws -> [WebsiteIconJob] {
        #if DEBUG
        if isDemo {
            var jobs: [WebsiteIconJob] = []
            for login in items where ids.contains(login.id) {
                let site = URL(string: login.url)?.host() ?? login.url
                if let index = jobs.firstIndex(where: { $0.site == site }) {
                    jobs[index].itemIds.append(login.id)
                } else {
                    jobs.append(WebsiteIconJob(site: site, url: login.url, saved: nil, itemIds: [login.id]))
                }
            }
            return jobs
        }
        #endif
        return try await perform { try $0.websiteIconJobs(itemIds: ids) }
    }

    private func saveTileImages(_ icon: Data, to ids: [ItemSummary.ID]) async throws -> ChangedLogins {
        #if DEBUG
        if isDemo {
            return ChangedLogins(
                changed: UInt32(ids.count), unchanged: 0, viewOnly: 0, changedFirst: 0)
        }
        #endif
        let updates = ids.map { TileImageUpdate(itemId: $0, png: icon) }
        return try await perform { try $0.setTileImages(updates: updates) }
    }

    /// Logins' new website icon on their tiles at once, in a single state update that skips
    /// rebuilding search text and fuzzy buffers.
    private func showTileIcon(_ icon: Data, on ids: Set<ItemSummary.ID>) {
        guard !ids.isEmpty else { return }
        let imageID = tileImageId(png: icon)
        TileImages.shared.keep(icon, as: imageID)
        var updated = items
        var any = false
        for id in ids {
            if let index = snapshot.itemIndexByID[id] {
                updated[index].tileImageId = imageID
                updated[index].tileIcon = ""
                any = true
            }
        }
        if any { applyTileUpdates(updated) }
    }

    /// Logins' letters back on their tiles at once, in a single state update.
    private func showLetters(on ids: Set<ItemSummary.ID>) {
        guard !ids.isEmpty else { return }
        var updated = items
        var any = false
        for id in ids {
            if let index = snapshot.itemIndexByID[id] {
                updated[index].tileColor = ""
                updated[index].tileIcon = ""
                updated[index].tileImageId = ""
                any = true
            }
        }
        if any { applyTileUpdates(updated) }
    }

    /// Whether the vault is still open, as it may not be after waiting for something.
    private var stillUnlocked: Bool {
        #if DEBUG
        if isDemo { return true }
        #endif
        return vault != nil
    }

    private func reloadAfterIcons() async {
        #if DEBUG
        // The demo has no vault to reload from.
        if isDemo { return }
        #endif
        await reloadLocal()
    }

    /// Sites named in a note: all of them up to three, else the first two and how many more.
    static func sites(_ sites: [String]) -> String {
        sites.count <= 3
            ? ListFormatter.localizedString(byJoining: sites)
            : "\(sites.prefix(2).joined(separator: ", ")) and \(sites.count - 2) other sites"
    }

    /// For logins someone saved a newer version of first, so they kept what they had.
    private static func changedFirstNote(_ count: Int, kept what: String) -> String {
        count == 1
            ? "One login kept its \(what) because someone saved a newer version first; you now have theirs."
            : "\(count) logins kept their \(what) because someone saved a newer version first; you now have theirs."
    }

    /// Whether the server stores a login's tile colour and icon (0.26.0 and later).
    func serverTakesTiles() async -> Bool {
        #if DEBUG
        if isDemo { return true }
        #endif
        return (try? await perform { try $0.serverTakesTiles() }) ?? false
    }

    /// Whether the server stores a name for a login's password (0.25.0 and later).
    func serverNamesPasswords() async -> Bool {
        #if DEBUG
        if isDemo { return true }
        #endif
        return (try? await perform { try $0.serverNamesPasswords() }) ?? false
    }

    /// Saves all of a login's fields. Returns a note if someone else changed it first, in
    /// which case nothing was saved.
    func update(_ item: ItemSummary, _ fields: LoginFields) async throws -> String? {
        #if DEBUG
        // The demo keeps what's saved in its list, as a reload from the vault would show it.
        if isDemo, let index = items.firstIndex(where: { $0.id == item.id }) {
            var saved = items[index]
            saved.name = fields.name
            saved.username = fields.username
            saved.url = fields.url
            saved.description = fields.description
            saved.related = fields.related
            saved.fields = fields.fields.map(\.name)
            saved.shownFields = fields.fields.filter { !$0.hidden }
            items[index] = saved
            return nil
        }
        #endif
        let id = item.id
        let outcome = try await perform { try $0.updateLogin(itemId: id, fields: fields) }
        await reloadLocal()
        return conflictNote(outcome, doing: "your changes weren't saved")
    }

    /// Whether a login can be moved by you: you can change it, and it's in a folder or
    /// yours.
    func canMove(_ item: ItemSummary) -> Bool {
        item.role != .view && item.owner == nil && !(item.folder == nil && item.sharedWithMe)
    }

    /// Logins Move To was chosen for: the Move panel shows over the main window while set,
    /// asking where they go (see MovePanel.swift).
    var moveAsked: [ItemSummary]?

    /// Opens the Move panel for those of `logins` you can move, if any.
    func askWhereToMove(_ logins: [ItemSummary]) {
        let movable = logins.filter(canMove)
        guard !movable.isEmpty, editingItemID == nil else { return }
        moveAsked = movable
    }

    /// Logins dropped on a folder in the sidebar, asked about before they move (see
    /// DragToFolders.swift).
    struct LoginMove {
        let logins: [ItemSummary]
        /// Where they go; nil is no folder.
        let folder: String?
    }

    var askedMove: LoginMove?
    /// Logins being moved, from the drop until the server has them where they go: their rows
    /// show it.
    private(set) var movingIDs: Set<ItemSummary.ID> = []
    /// Goes up as logins move on screen, ahead of the server, for the list to animate it.
    private(set) var movesShown = 0

    /// Which of `ids` can go to `folder` (nil: no folder): those you can move that aren't
    /// there already, and only to a folder you can do more in than view.
    func movable(_ ids: [ItemSummary.ID], to folder: String?) -> [ItemSummary] {
        guard folder.map({ folderRoles[$0] != .view }) ?? true else { return [] }
        return items(withIDs: Set(ids)).filter { canMove($0) && $0.folder != folder }
    }

    /// Moves logins dropped on a folder, asking first if that changes anyone's access but
    /// yours. False when none of them can go there, so the drag goes back.
    func askToMove(_ ids: [ItemSummary.ID], to folder: String?) -> Bool {
        let logins = movable(ids, to: folder)
        guard !logins.isEmpty else { return false }
        // Shown at once, while who'd gain or lose them is found out.
        movingIDs.formUnion(logins.map(\.id))
        Task { await moveOrAsk(LoginMove(logins: logins, folder: folder)) }
        return true
    }

    /// Moves dropped logins at once when nobody but you gains or loses them: the people and
    /// groups in each one's folder are those in the folder it goes to, with no folder (or a
    /// level that isn't a folder yet) being nobody's but yours. Otherwise, or if who's in a
    /// folder can't be found out, asks first.
    private func moveOrAsk(_ move: LoginMove) async {
        var found: [String?: Set<String>] = [:]
        func others(in folder: String?) async throws -> Set<String> {
            if let known = found[folder] { return known }
            var people: Set<String> = []
            if let folder, folders.contains(folder) {
                let sharing = try await sharing(of: folder)
                people = Set(sharing.people.filter { !$0.isMe }.map { "person \($0.userId)" }
                    + sharing.groups.map { "group \($0.groupId)" })
            }
            found[folder] = people
            return people
        }
        do {
            let after = try await others(in: move.folder)
            var unchanged = true
            for login in move.logins {
                if try await others(in: login.folder) != after {
                    unchanged = false
                    break
                }
            }
            if unchanged {
                await self.move(move)
                return
            }
        } catch {}
        // The question takes over until it's answered.
        movingIDs.subtract(move.logins.map(\.id))
        askedMove = move
    }

    /// Moves logins dropped on a folder there. The list shown stays, as in Mail: those that
    /// leave it are no longer selected.
    func move(_ move: LoginMove) async {
        let ids = Set(move.logins.map(\.id))
        movingIDs.formUnion(ids)
        defer { movingIDs.subtract(ids) }
        // On screen at once, as Mail moves messages, with the server's copy following; the
        // reload after puts back any it didn't take. Those leaving the list shown are no
        // longer selected there.
        items = items.map { var item = $0; if ids.contains(item.id) { item.folder = move.folder }; return item }
        movesShown += 1
        let shown = Set(items(matching: "", in: section ?? .allLogins).map(\.id))
        selectedItemIDs = selectedItemIDs.filter { shown.contains($0) || !ids.contains($0) }
        var notes: [String] = []
        do {
            #if DEBUG
            if isDemo {
                for _ in move.logins {
                    try? await Task.sleep(for: demoMoveDelay)
                }
            } else if move.logins.count == 1, let login = move.logins.first {
                let id = login.id
                let outcome = try await perform { try $0.moveLogin(itemId: id, toFolder: move.folder) }
                if let note = conflictNote(outcome, doing: "\u{201C}\(login.name)\u{201D} wasn't moved") {
                    notes.append(note)
                }
            } else if !move.logins.isEmpty {
                let itemIds = move.logins.map(\.id)
                let target = move.folder
                let moved = try await perform { try $0.moveLogins(itemIds: itemIds, toFolder: target) }
                if moved.changedFirst > 0 {
                    notes.append(Self.changedFirstNote(Int(moved.changedFirst), kept: "folder"))
                }
            }
            #else
            if move.logins.count == 1, let login = move.logins.first {
                let id = login.id
                let outcome = try await perform { try $0.moveLogin(itemId: id, toFolder: move.folder) }
                if let note = conflictNote(outcome, doing: "\u{201C}\(login.name)\u{201D} wasn't moved") {
                    notes.append(note)
                }
            } else if !move.logins.isEmpty {
                let itemIds = move.logins.map(\.id)
                let target = move.folder
                let moved = try await perform { try $0.moveLogins(itemIds: itemIds, toFolder: target) }
                if moved.changedFirst > 0 {
                    notes.append(Self.changedFirstNote(Int(moved.changedFirst), kept: "folder"))
                }
            }
            #endif
        } catch {
            notes.append(describe(error))
        }
        #if DEBUG
        // The demo has no vault to reload from.
        if !isDemo { await reloadLocal() }
        #else
        await reloadLocal()
        #endif
        if !notes.isEmpty { message = notes.joined(separator: " ") }
    }

    /// A login's history, newest first, fetched fresh (editors and managers).
    func history(of item: ItemSummary) async throws -> [HistoryEntry] {
        #if DEBUG
        if isDemo {
            await demoLatency()
            return Self.demoHistory
        }
        #endif
        let id = item.id
        return try await perform { try $0.history(itemId: id) }
    }

    /// A version from the history last fetched, every field as it was.
    func historyVersion(of item: ItemSummary, version: UInt64) async throws -> HistoryVersion {
        #if DEBUG
        if isDemo { return Self.demoHistoryVersion(version) }
        #endif
        let id = item.id
        return try await perform { try $0.historyVersion(itemId: id, version: version) }
    }

    /// Copies a secret from an earlier version the way current ones are copied: cleared
    /// from the clipboard after 30 seconds.
    func copyFromHistory(_ value: String, as what: String, of item: ItemSummary) {
        clipboard.copy(value)
        noteCopied(what, of: item)
    }

    /// Brings back an earlier version as a new one. Returns a note if someone else changed
    /// the login first, in which case nothing was saved.
    func restore(_ item: ItemSummary, version: UInt64) async throws -> String? {
        #if DEBUG
        if isDemo {
            try? await Task.sleep(for: demoRestoreDelay)
            return nil
        }
        #endif
        let id = item.id
        let outcome = try await perform { try $0.restoreVersion(itemId: id, version: version) }
        await reloadLocal()
        return conflictNote(outcome, doing: "the earlier version wasn't brought back")
    }

    /// Deletes a login for everyone who can open it. Returns a note if someone else changed
    /// it first, in which case nothing was deleted.
    func delete(_ item: ItemSummary) async throws -> String? {
        let id = item.id
        let outcome = try await perform { try $0.deleteLogin(itemId: id) }
        if case .saved = outcome, selectedItemID == id {
            selectedItemID = nil
        }
        await reloadLocal()
        return conflictNote(outcome, doing: "it wasn't deleted")
    }

    /// Deletes several logins at once. Returns a note if some stayed: ones you can only
    /// view, or that someone changed first.
    func delete(_ items: [ItemSummary]) async throws -> String? {
        let ids = items.map(\.id)
        jobProgress = ProgressCount(done: 0, total: items.filter { $0.role != .view }.count)
        defer { jobProgress = nil }
        let relay = ProgressRelay { [weak self] done, total in
            // Not after it's over: the last report can arrive late.
            guard let self, self.jobProgress != nil else { return }
            self.jobProgress = ProgressCount(done: done, total: total)
        }
        let result = try await perform { try $0.deleteLogins(itemIds: ids, progress: relay) }
        selectedItemIDs = []
        await reloadLocal()
        var stayed: [String] = []
        if result.viewOnly > 0 {
            stayed.append(result.viewOnly == 1
                ? "The one you can only view stayed."
                : "The \(result.viewOnly) you can only view stayed.")
        }
        if result.changedFirst > 0 {
            stayed.append("\(result.changedFirst) stayed because someone saved a newer version "
                + "first; check \(result.changedFirst == 1 ? "it" : "them"), then delete again.")
        }
        guard !stayed.isEmpty else { return nil }
        return "Deleted \(Self.logins(result.deleted)). " + stayed.joined(separator: " ")
    }

    /// "1 login", "3 logins".
    static func logins(_ count: some BinaryInteger) -> String {
        count == 1 ? "1 login" : "\(count) logins"
    }

    /// For buttons, menus and titles: "Delete 3 Logins…".
    static func deleteLoginsTitle(_ items: [ItemSummary], ending: String = "…") -> String {
        let count = items.filter { $0.role != .view }.count
        return (count == 1 ? "Delete 1 Login" : "Delete \(count) Logins") + ending
    }

    private func conflictNote(_ outcome: SaveOutcome, doing: String) -> String? {
        switch outcome {
        case .saved:
            return nil
        case .conflict(_, let author):
            return "\(author) changed this login first, so \(doing). You now have their "
                + "version; look at it, then try again if you still need to."
        }
    }

    func createFolder(named name: String) async throws {
        let name = name.trimmingCharacters(in: .whitespacesAndNewlines)
        try await perform { try $0.createFolder(name: name) }
        await reloadLocal()
    }

    /// Creates a folder inside another, shared like it unless asked not to, and shows it.
    func createFolder(named name: String, inside parent: String, shareLikeParent: Bool) async throws {
        let created = try await perform {
            try $0.createFolderInside(parent: parent, name: name, shareLikeParent: shareLikeParent)
        }
        await reloadLocal()
        section = .folder(created.name)
        if !created.problems.isEmpty {
            message = "Created \(created.name), but couldn't share it with "
                + ListFormatter.localizedString(byJoining: created.problems) + "."
        }
    }

    /// Renames a folder, and the folders inside it you manage, and keeps showing it. Says
    /// which ones inside kept their names or couldn't be renamed.
    func rename(folder: String, to name: String) async throws {
        let name = name.trimmingCharacters(in: .whitespacesAndNewlines)
        let renamed = try await perform { try $0.renameFolder(folder: folder, name: name) }
        await reloadLocal()
        follow(folder, to: renamed.name)
        sayFollowed(renamed, moved: false)
    }

    /// After a folder is renamed or moved: it and the folders inside it stay selected and
    /// open under their new names.
    private func follow(_ folder: String, to name: String) {
        // Where a folder, or a step in the sidebar, went.
        func went(_ old: String) -> String? {
            if old == folder { return name }
            if old.hasPrefix(folder + FolderNode.separator) { return name + String(old.dropFirst(folder.count)) }
            return nil
        }
        let shown = sidebarSelection.map { row in
            row.folderName.flatMap(went).map { Section.folder($0) } ?? row
        }
        sidebarSelection = Set(shown)
        unselectGoneFolders()
        expandedFolders = Set(expandedFolders.map { went($0) ?? $0 })
        // How deep each is goes with it on disk (see `expandedKey`).
        saveExpandedFolders()
    }

    /// Says which folders inside one renamed or moved stayed, or couldn't go with it.
    private func sayFollowed(_ renamed: FolderRenamed, moved: Bool) {
        var notes: [String] = []
        if !renamed.kept.isEmpty {
            let one = renamed.kept.count == 1
            notes.append(ListFormatter.localizedString(byJoining: renamed.kept.map { "\u{201C}\($0)\u{201D}" })
                + (moved
                    ? (one ? " stayed where it was" : " stayed where they were")
                    : (one ? " kept its name" : " kept their names"))
                + ": you don't manage \(one ? "it" : "them").")
        }
        if !renamed.problems.isEmpty {
            notes.append((moved ? "Couldn't move " : "Couldn't rename ")
                + ListFormatter.localizedString(byJoining: renamed.problems) + ".")
        }
        if !notes.isEmpty { message = notes.joined(separator: " ") }
    }

    // MARK: Dragging onto the sidebar (DragToFolders.swift)

    /// What's being dragged onto the sidebar, from when the drag starts: logins from the
    /// list, or a folder from the sidebar. The drag carries a token for it, checked when
    /// it's dropped, so a drag from elsewhere, or one left over, does nothing; a folder's
    /// carries nothing else, so its name, which is secret, stays in the app.
    struct SidebarDrag {
        let token = UUID()
        let logins: [ItemSummary.ID]
        /// The folder dragged, by name; nil for logins.
        let folder: String?
    }

    /// Where on the sidebar something is dropped: a folder's row, No Folder, or the Folders
    /// heading, which takes a folder out to the top.
    enum DropPlace: Equatable {
        case folder(String)
        case noFolder
        case folders
    }

    @ObservationIgnored private(set) var sidebarDrag: SidebarDrag?

    /// Where a folder just dropped is going: the row stays highlighted while it slides in.
    private(set) var folderGoingTo: DropPlace?

    /// Starts a drag of logins: what it carries.
    func startDragging(logins ids: [ItemSummary.ID]) -> DraggedLogins {
        let drag = SidebarDrag(logins: ids, folder: nil)
        sidebarDrag = drag
        return DraggedLogins(ids: ids, token: drag.token)
    }

    /// Starts a drag of a folder: what it carries.
    func startDragging(folder: String) -> DraggedFolder {
        let drag = SidebarDrag(logins: [], folder: folder)
        sidebarDrag = drag
        return DraggedFolder(token: drag.token)
    }

    /// Whether a folder can be dragged to move it: one you can rename, not archived.
    func canDrag(folder: String) -> Bool {
        manages(folder: folder) && archivedFolder(containing: folder) == nil
            // Nor one on its way, or that holds one, until the server has it there.
            && !isMoving(folder: folder)
            && !foldersMoving.contains { $0.shownAs.hasPrefix(folder + FolderNode.separator) }
    }

    /// Whether `folder` can go into `parent` (nil: out to the top), as far as the sidebar
    /// knows: not into itself or a folder inside it, nor where it is already, nor into an
    /// archived folder or one on its way itself. A folder there with its name is found out
    /// when it's dropped.
    func canMove(folder: String, into parent: String?) -> Bool {
        if let parent {
            guard parent != folder, !parent.hasPrefix(folder + FolderNode.separator),
                  archivedFolder(containing: parent) == nil, !isMoving(folder: parent)
            else { return false }
        }
        return FolderNode.parent(of: folder) != parent
    }

    /// Whether a sidebar row takes what's dragged: logins onto a folder some of them can go
    /// to, or No Folder; a folder into a folder it can go into, or onto the Folders heading.
    func takes(_ drag: SidebarDrag, on place: DropPlace) -> Bool {
        switch (drag.folder, place) {
        case (let folder?, .folder(let parent)): canMove(folder: folder, into: parent)
        case (let folder?, .folders): canMove(folder: folder, into: nil)
        case (nil, .folder(let folder)): !isMoving(folder: folder) && !movable(drag.logins, to: folder).isEmpty
        case (nil, .noFolder): !movable(drag.logins, to: nil).isEmpty
        default: false
        }
    }

    /// What's dragged, dropped on a sidebar row, once the drop's token is found to be the
    /// drag's: logins move, asking first if that changes who has them; a folder moves,
    /// asking first if anyone else would see it move. False if it isn't.
    func drop(token: UUID, on place: DropPlace) -> Bool {
        guard let drag = sidebarDrag, drag.token == token, takes(drag, on: place) else { return false }
        sidebarDrag = nil
        let folder: String? = if case .folder(let folder) = place { folder } else { nil }
        if let dragged = drag.folder {
            folderGoingTo = place
            Task { await moveOrAsk(folder: dragged, into: folder) }
        } else {
            _ = askToMove(drag.logins, to: folder)
        }
        return true
    }

    /// A folder dropped somewhere anyone else would see it move: asked about first.
    struct FolderMoveAsked {
        let folder: String
        let parent: String?
        let plan: FolderMove
        let moving: FolderMoving
    }

    var askedFolderMove: FolderMoveAsked?

    /// A folder on its way into another, or out to the top. It's there on screen from when
    /// it's dropped, as Mail moves messages, with a spinner until the server has it there
    /// too: that takes a few requests for each folder going with it, seconds with a distant
    /// server and many folders.
    struct FolderMoving: Equatable, Sendable {
        let id = UUID()
        let folder: String
        /// Its name where it's going, "Parent / Name".
        let name: String
        /// Each folder that goes, by the name it had, and the one it gets. Empty if it isn't
        /// shown there yet, as another has its name.
        let names: [String: String]
        /// What it's called on screen meanwhile.
        var shownAs: String { names.isEmpty ? folder : name }
    }

    private(set) var foldersMoving: [FolderMoving] = []

    /// Whether a folder, or the one it's inside, is on its way somewhere.
    func isMoving(folder: String) -> Bool {
        foldersMoving.contains { folder == $0.shownAs || folder.hasPrefix($0.shownAs + FolderNode.separator) }
    }

    /// The one of them that waits for your answer, until it goes on or back.
    private var folderAskedAbout: FolderMoving?

    /// Whether a folder's row shows a spinner: it's on its way, and not waiting for your answer.
    func showsMoving(folder: String) -> Bool {
        foldersMoving.contains { $0.shownAs == folder && $0 != folderAskedAbout }
    }

    /// Moves a folder dropped into another, or onto Folders, at once when nobody else can
    /// open it or the folders going with it; otherwise asks first. Says why if it can't go.
    private func moveOrAsk(folder: String, into parent: String?) async {
        let moving = startMoving(folder, into: parent)
        do {
            let plan: FolderMove
            #if DEBUG
            if isDemo {
                await demoLatency()
                plan = try demoFolderMove(moving)
            } else {
                plan = try await perform { try $0.folderMove(folder: folder, parent: parent) }
            }
            #else
            plan = try await perform { try $0.folderMove(folder: folder, parent: parent) }
            #endif
            // One question at a time, the last one's sheet gone, if several were dropped.
            while plan.seenByOthers, folderAskedAbout != nil {
                try? await Task.sleep(for: .milliseconds(400))
            }
            // Locked meanwhile.
            guard foldersMoving.contains(moving) else { return }
            if plan.seenByOthers {
                folderAskedAbout = moving
                askedFolderMove = FolderMoveAsked(folder: folder, parent: parent, plan: plan, moving: moving)
            } else {
                await finish(moving, into: parent)
            }
        } catch {
            await putBack(moving, saying: describe(error))
        }
    }

    /// Moves a folder into another, or out to the top, with the folders inside it you
    /// manage, and shows it there: the folders it's inside open, and selected, it stays so.
    func move(folder: String, into parent: String?) async {
        await finish(startMoving(folder, into: parent), into: parent)
    }

    /// Shows a folder where it's going. Not beside another with its name, where it can't go:
    /// the server's answer says so.
    private func startMoving(_ folder: String, into parent: String?) -> FolderMoving {
        let last = FolderNode.lastPart(of: folder)
        let name = parent.map { $0 + FolderNode.separator + last } ?? last
        let taken = folders.contains { $0 == name || $0.hasPrefix(name + FolderNode.separator) }
        let going = taken ? [] : folders.filter {
            ($0 == folder || $0.hasPrefix(folder + FolderNode.separator)) && folderRoles[$0] == .manage
        }
        let moving = FolderMoving(
            folder: folder, name: name,
            names: Dictionary(uniqueKeysWithValues: going.map { ($0, name + String($0.dropFirst(folder.count))) }))
        foldersMoving.append(moving)
        let place = parent.map { DropPlace.folder($0) } ?? .folders
        folderGoingTo = taken ? nil : place
        guard !taken else { return moving }
        // All at once, so its row slides from where it was to where it is now, rather than go
        // from one and turn up in the other.
        withAnimation(.folders) { show(moving.names, folder, as: name) }
        // Lit until its row is there: going out in the same change, the list put its rows in
        // place without sliding them.
        Task {
            try? await Task.sleep(for: .milliseconds(250))
            if folderGoingTo == place { folderGoingTo = nil }
        }
        return moving
    }

    /// Has the server move a folder that's shown where it's going, and says which inside it
    /// stayed; if it can't, it goes back.
    func finish(_ moving: FolderMoving, into parent: String?) async {
        if folderAskedAbout == moving { folderAskedAbout = nil }
        do {
            #if DEBUG
            if isDemo {
                // As a tree of them takes with a slow server.
                await demoLatency()
                await demoLatency()
                await demoLatency()
                try? await Task.sleep(for: demoMoveGap)
                _ = try demoFolderMove(moving)
                foldersMoving.removeAll { $0 == moving }
                return
            }
            #endif
            let folder = moving.folder
            let moved = try await perform { try $0.moveFolder(folder: folder, parent: parent) }
            guard foldersMoving.contains(moving) else { return }
            foldersMoving.removeAll { $0 == moving }
            await reloadLocal {
                // It wasn't shown there yet.
                if moving.names.isEmpty { self.follow(folder, to: moved.name); self.reveal(folder: moved.name) }
            }
            sayFollowed(moved, moved: true)
        } catch {
            await putBack(moving, saying: describe(error))
        }
    }

    /// Slides a folder back to where it was: it can't be moved, or you chose not to.
    func putBack(_ moving: FolderMoving, saying why: String? = nil) async {
        // Locked meanwhile, it's nowhere on screen.
        guard foldersMoving.contains(moving) else { return }
        if folderAskedAbout == moving { folderAskedAbout = nil }
        foldersMoving.removeAll { $0 == moving }
        folderGoingTo = nil
        if let why { message = why }
        guard !moving.names.isEmpty else { return }
        let back = Dictionary(uniqueKeysWithValues: moving.names.map { ($0.value, $0.key) })
        withAnimation(.folders) { show(back, moving.name, as: moving.folder) }
        #if DEBUG
        if isDemo { return }
        #endif
        await reloadLocal()
    }

    /// Gives folders other names on screen, `folder` being the one the others are inside, and
    /// opens those it's inside now.
    private func show(_ names: [String: String], _ folder: String, as name: String) {
        folders = folders.map { names[$0] ?? $0 }.sorted()
        folderIDs = Dictionary(folderIDs.map { (names[$0.key] ?? $0.key, $0.value) }, uniquingKeysWith: { a, _ in a })
        folderRoles = Dictionary(folderRoles.map { (names[$0.key] ?? $0.key, $0.value) }, uniquingKeysWith: { a, _ in a })
        if items.contains(where: { $0.folder.map { names[$0] != nil } ?? false }) {
            items = items.map { var item = $0; item.folder = item.folder.map { names[$0] ?? $0 }; return item }
        }
        follow(folder, to: name)
        reveal(folder: name)
    }

    #if DEBUG
    /// Where the demo's folder would go, as the core says: Production is shared, so a move
    /// of it, or of Databases with it, is seen by others.
    private func demoFolderMove(_ asked: FolderMoving) throws -> FolderMove {
        guard !asked.names.isEmpty else {
            throw AppError("There's already a folder named \u{201C}\(asked.name)\u{201D}.")
        }
        if CommandLine.arguments.contains("-failMoves") { throw CoreError.NoAnswer(message: "lost the connection to the server") }
        let name = asked.name
        let moving = folders.filter { $0 == name || $0.hasPrefix(name + FolderNode.separator) }
        // By the name each had at first: it follows the folder, as its ID does.
        let first = ["demo-folder-0": "Production", "demo-folder-1": "Production / Databases", "demo-folder-2": "Staging"]
        let others = moving.contains {
            let sharing = Self.demoSharing(folderIDs[$0].flatMap { first[$0] } ?? $0)
            return !sharing.groups.isEmpty || sharing.people.contains { !$0.isMe }
        }
        return FolderMove(name: name, inside: UInt32(max(moving.count - 1, 0)), kept: 0, seenByOthers: others)
    }
    #endif

    /// What deleting a folder would delete, fetched fresh.
    func deletion(of chosen: [String]) async throws -> FolderDeletion {
        #if DEBUG
        if isDemo { return Self.demoDeletion(of: chosen, folders: folders) }
        #endif
        return try await perform { try $0.folderDeletion(folders: chosen) }
    }

    /// Deletes folders for everyone: a folder and those inside it, the deepest first, each
    /// with how many logins were agreed to. Their logins go to Recently Deleted, as yours.
    func delete(folders chosen: [FolderToDelete]) async throws {
        jobProgress = ProgressCount(done: 0, total: Int(chosen.reduce(0) { $0 + $1.logins }))
        defer { jobProgress = nil }
        let relay = ProgressRelay { [weak self] done, total in
            // Not after it's over: the last report can arrive late.
            guard let self, self.jobProgress != nil else { return }
            self.jobProgress = ProgressCount(done: done, total: total)
        }
        let result: SyncResult
        do {
            result = try await perform { try $0.deleteFolders(folders: chosen, progress: relay) }
        } catch {
            // Some may have gone before it stopped.
            await refresh()
            throw error
        }
        let names = Set(chosen.map(\.name))
        unselect(folders: names.contains)
        if let id = selectedItemID, let folder = item(id: id)?.folder,
            names.contains(folder)
        {
            selectedItemID = nil
        }
        await refresh()
        note(result)
    }

    /// The sidebar's folders and levels shown open, by name ("Clients / Acme"); the rest
    /// start collapsed, as Finder's sidebar and outlines do, so a new team's or an import's
    /// many folders don't fill it. Kept across launches under `expandedFolderIDsKey`, by
    /// folder ID, never by name: names are encrypted.
    private(set) var expandedFolders: Set<String> = []
    @ObservationIgnored private var restoredExpandedFolders = false
    static let expandedFolderIDsKey = "expandedFolderIDs"
    /// Where 0.22 and before kept the folders collapsed, which no longer counts.
    private static let oldCollapsedFolderIDsKey = "collapsedFolderIDs"

    /// Opens or collapses a folder or level in the sidebar, and remembers it.
    func setFolder(_ name: String, expanded: Bool) {
        if expanded {
            expandedFolders.insert(name)
        } else {
            expandedFolders.remove(name)
        }
        saveExpandedFolders()
    }

    /// Opens or closes a folder in the sidebar, or with `all`, it and every one inside it.
    func open(_ name: String, _ open: Bool, all: Bool) {
        let inside = all ? Set(folders).union(folderLevels).filter { $0.hasPrefix(name + FolderNode.separator) } : []
        if open {
            expandedFolders.formUnion(inside + [name])
        } else {
            expandedFolders.subtract(inside + [name])
        }
        saveExpandedFolders()
    }

    /// Opens the levels a folder is inside, so its row shows.
    private func reveal(folder name: String) {
        let path = name.components(separatedBy: FolderNode.separator)
        let above = (1..<max(path.count, 1)).map { path.prefix($0).joined(separator: FolderNode.separator) }
        guard !Set(above).isSubset(of: expandedFolders) else { return }
        expandedFolders.formUnion(above)
        saveExpandedFolders()
    }

    private func saveExpandedFolders() {
        #if DEBUG
        if isDemo { return }
        #endif
        // Not before those kept are known, which would forget them.
        guard restoredExpandedFolders else { return }
        let kept = expandedFolders.compactMap(expandedKey).sorted()
        UserDefaults.standard.set(kept, forKey: Self.expandedFolderIDsKey)
    }

    /// How an open row is kept: "<folder ID>#<depth>", the ID of the folder itself or, for
    /// a level that's no folder, only holds folders (imports make these), of one inside it.
    /// Either follows renames, since IDs don't change.
    private func expandedKey(_ name: String) -> String? {
        let depth = name.components(separatedBy: FolderNode.separator).count
        let id = folderIDs[name]
            ?? folderIDs.filter { $0.key.hasPrefix(name + FolderNode.separator) }.values.min()
        return id.map { "\($0)#\(depth)" }
    }

    /// How a folder or level selected in the sidebar is kept while locked (see `KeptPlace`):
    /// a folder by its ID alone, so it's found even if renamed or moved meanwhile; a level
    /// that's no folder as `expandedKey` keeps it.
    private func placeKey(_ name: String) -> String? {
        folderIDs[name] ?? expandedKey(name)
    }

    /// The folder or level a key from `expandedKey` or `placeKey` stands for, with the
    /// folders' names by ID; nil if it's gone. A folder's ID alone is that folder.
    private func folderName(forKey key: String, names: [String: String]) -> String? {
        let parts = key.split(separator: "#", maxSplits: 1).map(String.init)
        guard let name = names[parts[0]] else { return nil }
        let path = name.components(separatedBy: FolderNode.separator)
        let depth = parts.count == 2 ? Int(parts[1]) ?? path.count : path.count
        guard depth >= 1 && depth <= path.count else { return nil }
        return path.prefix(depth).joined(separator: FolderNode.separator)
    }

    /// Opens the rows kept open, once the folders' names are known after unlocking.
    private func restoreExpandedFolders() {
        guard !restoredExpandedFolders, !folderIDs.isEmpty else { return }
        restoredExpandedFolders = true
        UserDefaults.standard.removeObject(forKey: Self.oldCollapsedFolderIDsKey)
        let names = Dictionary(folderIDs.map { ($1, $0) }, uniquingKeysWith: { a, _ in a })
        for kept in UserDefaults.standard.stringArray(forKey: Self.expandedFolderIDsKey) ?? [] {
            if let name = folderName(forKey: kept, names: names) {
                expandedFolders.insert(name)
            }
        }
        // Those opened before now, such as to show a folder, are kept too.
        saveExpandedFolders()
    }
    func share(folder: String, with user: User, role: Role) async throws {
        _ = try await perform {
            try $0.shareFolder(folder: folder, userId: user.userId, role: role)
        }
    }

    /// Shares one login with an approved person, without the rest of its folder.
    func share(login item: ItemSummary, with user: User, role: Role) async throws {
        let id = item.id
        _ = try await perform { try $0.shareLogin(itemId: id, userId: user.userId, role: role) }
        await reloadLocal()
    }

    /// Shares several logins at once with a person (`userId`) or a group (`group`, by name),
    /// each as sharing one does; `shareable` is how many should change, for the progress
    /// bar. Ones you don't manage, or that they already have, stay as they are, as the sheet
    /// showed. Returns a note if some couldn't be shared: others kept saving newer versions.
    func share(logins items: [ItemSummary], userId: Int64?, group: String?, role: Role, shareable: Int)
        async throws -> String?
    {
        let ids = items.map(\.id)
        jobProgress = ProgressCount(done: 0, total: shareable)
        defer { jobProgress = nil }
        let relay = ProgressRelay { [weak self] done, total in
            // Not after it's over: the last report can arrive late.
            guard let self, self.jobProgress != nil else { return }
            self.jobProgress = ProgressCount(done: done, total: total)
        }
        let result = try await perform {
            try $0.shareLogins(itemIds: ids, userId: userId, group: group, role: role, progress: relay)
        }
        await reloadLocal()
        guard result.changedFirst > 0 else { return nil }
        let left = result.changedFirst == 1 ? "1 wasn't" : "\(result.changedFirst) weren't"
        return "Shared \(Self.logins(result.shared)). \(left) shared: others kept saving newer "
            + "versions, so share \(result.changedFirst == 1 ? "it" : "them") again."
    }

    /// Shares a folder with a group: everyone in it gets the folder.
    func share(folder: String, with group: GroupSummary, role: Role) async throws {
        let name = group.name
        _ = try await perform {
            try $0.shareFolderWithGroup(folder: folder, group: name, role: role)
        }
    }

    /// Shares one login with a group, without the rest of its folder.
    func share(login item: ItemSummary, with group: GroupSummary, role: Role) async throws {
        let id = item.id
        let name = group.name
        _ = try await perform { try $0.shareLoginWithGroup(itemId: id, group: name, role: role) }
        await reloadLocal()
    }

    /// Whether you manage a folder: share it, change roles, remove people.
    /// Whether you manage a folder; a level that isn't one becomes yours when acted on.
    func manages(folder: String) -> Bool {
        folderRoles[folder] == .manage || folderLevels.contains(folder)
    }

    /// Shows a sheet about folders, first making any that's a level a folder of yours:
    /// sharing, renaming or deleting one needs a folder.
    func show(_ sheet: Sheet, making chosen: [String]) {
        let levels = chosen.filter(folderLevels.contains)
        #if DEBUG
        if isDemo { self.sheet = sheet; return }
        #endif
        guard !levels.isEmpty else {
            self.sheet = sheet
            return
        }
        Task {
            do {
                for level in levels {
                    try await perform { try $0.makeFolder(name: level) }
                }
                await reloadLocal()
                self.sheet = sheet
            } catch {
                message = describe(error)
            }
        }
    }

    /// Everyone in a folder and the groups it's shared with, with their roles.
    func sharing(of folder: String) async throws -> Sharing {
        #if DEBUG
        if isDemo {
            await demoLatency()
            return Self.demoSharing(folder)
        }
        #endif
        return try await perform { try $0.folderSharing(folder: folder) }
    }

    func setRole(_ role: Role, for share: GroupShare, in folder: String) async throws {
        let name = share.name
        try await perform { try $0.setFolderGroupRole(folder: folder, group: name, role: role) }
    }

    /// Stops sharing a folder with a group; the folder then gets a new key.
    func remove(_ share: GroupShare, from folder: String) async throws {
        let name = share.name
        let result = try await perform { try $0.removeGroupFromFolder(folder: folder, group: name) }
        note(result)
        await reloadLocal()
    }

    func setRole(_ role: Role, for person: Person, in folder: String) async throws {
        try await perform { try $0.setFolderRole(folder: folder, userId: person.userId, role: role) }
    }

    /// Takes someone out of a folder; the folder then gets a new key. Taking yourself out
    /// is leaving it.
    func remove(_ person: Person, from folder: String) async throws {
        try await perform { try $0.removeFromFolder(folder: folder, userId: person.userId) }
        if person.isMe {
            unselect { $0 == folder }
        }
        await reloadLocal()
    }

    /// Who has a login directly, its owner and everyone it's shared with, and the groups
    /// it's shared with.
    func sharing(of item: ItemSummary) async throws -> Sharing {
        #if DEBUG
        if isDemo {
            await demoLatency()
            return Self.demoSharing(item)
        }
        #endif
        let id = item.id
        return try await perform { try $0.loginSharing(itemId: id) }
    }

    func setRole(_ role: Role, for share: GroupShare, on item: ItemSummary) async throws {
        let id = item.id
        let name = share.name
        try await perform { try $0.setLoginGroupRole(itemId: id, group: name, role: role) }
    }

    /// Takes a group's copy of a login away.
    func unshare(_ item: ItemSummary, from share: GroupShare) async throws {
        let id = item.id
        let name = share.name
        _ = try await perform { try $0.unshareLoginGroup(itemId: id, group: name) }
        await reloadLocal()
    }

    func setRole(_ role: Role, for person: Person, on item: ItemSummary) async throws {
        let id = item.id
        try await perform { try $0.setLoginRole(itemId: id, userId: person.userId, role: role) }
    }

    /// Takes away someone's copy of a login.
    func unshare(_ item: ItemSummary, from person: Person) async throws {
        let id = item.id
        _ = try await perform { try $0.unshareLogin(itemId: id, userId: person.userId) }
        await reloadLocal()
    }

    // MARK: - Groups

    /// Makes a group (owner only) with you, as its manager, and these people in it.
    func createGroup(named name: String, with members: [Int64]) async throws {
        let name = name.trimmingCharacters(in: .whitespacesAndNewlines)
        try await perform { try $0.createGroup(name: name, memberIds: members) }
        await reloadLocal()
        selectedGroupID = groups.first { $0.name == name }?.id
    }

    /// Adds someone to a group: they get everything shared with it.
    func add(_ user: User, to group: GroupSummary) async throws {
        let name = group.name
        _ = try await perform { try $0.addToGroup(group: name, userId: user.userId) }
        await refresh()
    }

    /// Takes someone out of a group, or you, to leave it. The group, and folders shared
    /// with it, then get new keys.
    func remove(_ member: GroupMember, from group: GroupSummary) async throws {
        let name = group.name
        let result = try await perform { try $0.removeFromGroup(group: name, userId: member.userId) }
        await refresh()
        note(result)
    }

    /// Deletes a group (the owner, or a manager in it). Folders shared with it get new keys,
    /// from here if this account manages them.
    func delete(_ group: GroupSummary) async throws {
        let name = group.name
        let result = try await perform { try $0.deleteGroup(group: name) }
        if selectedGroupID == group.id { selectedGroupID = nil }
        await refresh()
        note(result)
    }

    func setManager(_ member: GroupMember, of group: GroupSummary, to manager: Bool) async throws {
        let name = group.name
        try await perform { try $0.setGroupManager(group: name, userId: member.userId, manager: manager) }
        await reloadLocal()
    }

    func rename(_ group: GroupSummary, to name: String) async throws {
        let old = group.name
        let name = name.trimmingCharacters(in: .whitespacesAndNewlines)
        try await perform { try $0.renameGroup(group: old, name: name) }
        await reloadLocal()
    }

    /// Says when a removal's new keys couldn't be made here.
    private func note(_ result: SyncResult) {
        if let problem = result.rekeyProblems.first {
            message = "Couldn't give a folder or group its new key (\(problem)). "
                + "The next sync tries again."
        }
    }

    /// Removes someone from the team (owner only), then says how many of the passwords they
    /// could see you can change.
    func remove(user: User) async throws {
        _ = try await perform { try $0.removeUser(userId: user.userId) }
        users = try await perform { try $0.users() }
        await reloadLocal()
        let count = Set(toChange.filter { $0.userId == user.userId }.map(\.itemId)).count
        if count > 0 {
            message = "\(user.name) could see \(count == 1 ? "1 password" : "\(count) passwords") "
                + "you can change. They're listed under To Change."
        }
    }

    /// Takes a login off To Change without changing its password, for everyone listed on it.
    func dismissToChange(of item: ItemSummary) async throws {
        #if DEBUG
        if isDemo {
            toChange.removeAll { $0.itemId == item.id }
            return
        }
        #endif
        let id = item.id
        _ = try await perform { try $0.dismissItemToChange(itemId: id) }
        await reloadLocal()
    }

    /// Takes everything one person could see off To Change, as when they only moved teams.
    func dismissAllToChange(for userId: Int64) async throws {
        _ = try await perform { try $0.dismissAllToChange(userId: userId) }
        await reloadLocal()
    }

    /// Creates a single-use invite (owner only).
    func invite(name: String) async throws -> Invitation {
        let name = name.trimmingCharacters(in: .whitespacesAndNewlines)
        let invitation = try await perform { try $0.invite(name: name) }
        await reloadInvites()
        return invitation
    }

    /// Revokes an invite nobody has used (owner only): its line stops working at once.
    func revokeInvite(_ invite: PendingInvitation) async throws {
        #if DEBUG
        if isDemo {
            invites.removeAll { $0.id == invite.id }
            return
        }
        #endif
        let id = invite.id
        do {
            try await perform { try $0.revokeInvite(id: id) }
        } catch {
            // Used or run out meanwhile: show what's waiting now.
            await reloadInvites()
            throw error
        }
        await reloadInvites()
    }

    /// Approves a user (owner only) if the fingerprint they read out matches their keys.
    func approve(_ user: User, fingerprint: String) async throws {
        _ = try await perform { try $0.approve(userId: user.userId, fingerprint: fingerprint) }
        users = try await perform { try $0.users() }
    }

    // MARK: - Recovery kit and devices

    /// The recovery kit: the account secret as 24 words, after Touch ID. Nothing keeps it;
    /// it's only shown, and printed if the user asks.
    func recoveryKit() async throws -> RecoveryKit {
        guard let identity else { throw AppError("Unlock Keystead first.") }
        let secret: Data
        #if DEBUG
        if isDemo {
            return try RecoveryKit(secret: Data(count: 32), identity: identity)
        }
        #endif
        secret = try await approve(reason: "show your recovery kit").secret
            .withUnsafeBytes { Data($0) }
        return try RecoveryKit(secret: secret, identity: identity)
    }

    // MARK: - Changing the Recovery Kit

    /// Starts changing this account's Recovery Kit, after Touch ID: a new secret, kept on
    /// this Mac wrapped as the account's is before the server hears of it, until the change
    /// is done or ends. Returns the new kit, to save now. From now on the old kit adds no
    /// device; a member's change waits for the owner to approve it, the owner's for 72 hours.
    ///
    /// If the server's answer never comes, the change may have started all the same, and then
    /// this Mac has the only copy of the new kit: it's kept until a sync says.
    func startKitChange() async throws -> RecoveryKit {
        guard let identity else { throw AppError("Unlock \(appName) first.") }
        #if DEBUG
        if isDemo {
            // For trying the sheet, as it goes from the question to the new kit.
            guard CommandLine.arguments.contains("-demoKitChange") else {
                throw AppError("The demo can't change its Recovery Kit.")
            }
            let kit = try await recoveryKit()
            try? await Task.sleep(for: .milliseconds(400))
            showDemoKitChange(here: true, owner: !CommandLine.arguments.contains("member"))
            return kit
        }
        #endif
        if try keepsNewSecret() {
            // From a start that went unanswered. Never replaced until it's known not to count.
            await syncThrough()
            // It did start: its kit is the one to save.
            if kitChange?.here == true { return try await newRecoveryKit() }
            if try keepsNewSecret() {
                throw AppError("It isn't known yet whether the change you started before went through, "
                    + "as the server can't be reached. Try again once it can.")
            }
        }
        let approval = try await approve(reason: "change your Recovery Kit")
        let secret = SymmetricKey(size: .bits256)
        var device = try store.load()
        try wrapNewSecret(secret, into: &device, context: approval.context)
        try store.save(device)
        let bytes = secret.withUnsafeBytes { Data($0) }
        let started: KitChangeStarted
        do {
            started = try await perform { try $0.startKitChange(newSecret: bytes) }
        } catch {
            dropNewSecret()
            throw error
        }
        if let why = started.unanswered {
            await syncThrough()
            if kitChangeEnded?.why == .notStarted {
                await dismissKitChangeEnded()
                throw AppError("The change didn't start (\(why)). Your kit works as before. Try again.")
            }
            // Waiting here now, or done already.
            guard kitChange?.here == true || kitChanged else {
                throw AppError("The server didn't answer (\(why)), so the change may have started or not. "
                    + "\(appName) finds out at its next sync, and if it did, offers you the new kit to save.")
            }
        } else {
            await refresh()
        }
        return try RecoveryKit(secret: bytes, identity: identity)
    }

    /// Whether this Mac keeps the secret of a new kit: of a change started here that waits,
    /// or that may.
    private func keepsNewSecret() throws -> Bool {
        let device = try store.load()
        return device.newAccountSecret != nil || device.passwordUnlock?.newPasswordSecret != nil
    }

    /// Syncs, and waits for it, also when one that began earlier is still running.
    private func syncThrough() async {
        await refresh()
        while isSyncing {
            try? await Task.sleep(for: .milliseconds(50))
        }
    }

    /// The new kit of the change started on this Mac, again, after Touch ID.
    func newRecoveryKit() async throws -> RecoveryKit {
        guard let identity else { throw AppError("Unlock \(appName) first.") }
        guard let secret = try await approve(reason: "show your new Recovery Kit").newSecret else {
            throw AppError("No change of your Recovery Kit was started on this Mac.")
        }
        return try RecoveryKit(secret: secret.withUnsafeBytes { Data($0) }, identity: identity)
    }

    /// Stops a change of this account's kit before it's done, from any of its devices.
    func cancelKitChange() async {
        do {
            try await perform { try $0.cancelKitChange() }
            dropNewSecret()
            kitChange = nil
        } catch {
            message = describe(error)
        }
    }

    func dismissKitChanged() {
        kitChanged = false
    }

    func dismissKitChangeEnded() async {
        kitChangeEnded = nil
        try? await perform { try $0.dismissKitChangeEnded() }
    }

    func dismissOwnerChangeNotice() async {
        ownerChangeNotice = nil
        try? await perform { try $0.dismissOwnerChangeNotice() }
    }

    func dismissRevokedInvites() {
        revokedInvites = []
    }

    /// Wraps the new secret to this Mac's keys as the account secret is wrapped: to the key
    /// Touch ID or the Mac password opens, or to the Touch ID and Keystead password keys.
    /// Only their public halves are used, so this asks nothing.
    private func wrapNewSecret(
        _ secret: SymmetricKey, into device: inout DeviceStore.Device, context: LAContext
    ) throws {
        if var unlock = device.passwordUnlock {
            let passwordKey = try SecureEnclaveDeviceKey.restore(from: unlock.passwordKey, context: context)
            unlock.newPasswordSecret = try AccountSecretWrap.wrap(secret, to: passwordKey.publicKey)
            unlock.newTouchIDSecret = try unlock.touchIDKey.map {
                try AccountSecretWrap.wrap(
                    secret, to: try SecureEnclaveDeviceKey.restore(from: $0, context: context).publicKey)
            }
            device.passwordUnlock = unlock
        } else if let handle = device.agreementKey {
            let key = try SecureEnclaveDeviceKey.restore(from: handle, context: context)
            device.newAccountSecret = try AccountSecretWrap.wrap(secret, to: key.publicKey)
        } else {
            throw AppError("This Mac's key is missing. Sign out and recover your account with your "
                + "Recovery Kit.")
        }
    }

    /// The change is done: the new secret is the account's from now on, the old forgotten.
    private func keepNewSecret() {
        guard var device = try? store.load() else { return }
        if let new = device.newAccountSecret {
            device.accountSecret = new
        }
        if var unlock = device.passwordUnlock {
            if let new = unlock.newPasswordSecret { unlock.passwordSecret = new }
            if let new = unlock.newTouchIDSecret { unlock.touchIDSecret = new }
            unlock.newPasswordSecret = nil
            unlock.newTouchIDSecret = nil
            device.passwordUnlock = unlock
        }
        device.newAccountSecret = nil
        do {
            try store.save(device)
        } catch {
            message = "Couldn't keep your new Recovery Kit's secret on this Mac (\(describe(error))). "
                + "Keep \(appName) open and try again."
        }
    }

    /// The change ended without being done: the new secret is forgotten.
    private func dropNewSecret() {
        guard var device = try? store.load() else { return }
        device.newAccountSecret = nil
        device.passwordUnlock?.newPasswordSecret = nil
        device.passwordUnlock?.newTouchIDSecret = nil
        try? store.save(device)
    }

    /// Starts adding another device to this account; returns the setup line to copy to it.
    func startAddingDevice() async throws -> String {
        #if DEBUG
        if isDemo {
            await demoLatency()
            return "keystead add-device https://keys.example.com Qh5bMqdKvaJzJWde-ibpjJIar5ey9rAXIAhPOK1F4NA "
                + "--owner ab12-cd34-ef56-7890-abcd"
        }
        #endif
        return try await perform { try $0.startAddingDevice() }
    }

    /// The new device's name, once it has joined with the setup line.
    func newDevice() async throws -> String? {
        #if DEBUG
        if isDemo {
            await demoLatency()
            return "Olivia's MacBook Air"
        }
        #endif
        return try await perform { try $0.newDevice() }
    }

    /// Sends this account to the new device, sealed for it, if `code` is the one it shows.
    /// Takes Touch ID, as it unwraps the account secret. Returns the device's name.
    func sendAccount(toNewDevice code: String) async throws -> String {
        let secret = try await approve(reason: "send your account to your new device").secret
            .withUnsafeBytes { Data($0) }
        return try await perform { try $0.sendAccountToNewDevice(code: code, accountSecret: secret) }
    }

    func cancelAddingDevice() async {
        _ = try? await perform { try $0.cancelAddingDevice() }
    }

    /// After sending the account to a new device: it registers itself once its own Touch ID
    /// or Windows Hello prompts are answered, which can take a while, so the device list is
    /// fetched again every few seconds until it shows a device it didn't, for up to two
    /// minutes, or until Keystead locks.
    func noteAddedDevice() {
        let opened = vault
        let known = Set(devices.map(\.deviceId))
        Task {
            for _ in 0..<40 {
                try? await Task.sleep(for: .seconds(3))
                guard let opened, vault === opened else { return }
                await reloadDevices()
                if devices.contains(where: { !known.contains($0.deviceId) }) { return }
            }
        }
    }

    /// Copies the kit's 24 words, and nothing else, the way passwords are copied: to this Mac
    /// only, kept out of clipboard history, and cleared after 30 seconds.
    func copyRecoveryWords(of kit: RecoveryKit) {
        clipboard.copy(kit.words.joined(separator: " "))
    }

    /// Signs out: the server forgets this Mac, so it can't sign in again, and the account's
    /// files and keys on this Mac are deleted. Coming back takes the Recovery Kit. Ends on the
    /// welcome screen.
    ///
    /// It takes Touch ID or the Mac password first, locked or not: signing out deletes the
    /// account from this Mac, which for an owner with one device and no Recovery Kit loses
    /// the team. Throws, with nothing done, if that isn't given. Once it is, the Mac
    /// forgets the account even if the vault won't open or the server can't be told, so a
    /// Mac whose account is broken can still be reset.
    func signOut() async throws {
        #if DEBUG
        if isDemo {
            forgetAccount(note: nil)
            return
        }
        #endif
        let approval = try await approve(reason: "sign out of this Mac")
        let context = approval.signingContext
        var notTold: String?
        do {
            if vault != nil, let signer {
                // The approval from unlocking has stopped signing; this one tells the server.
                let device = try store.load()
                signer.approveAgain(
                    key: try SecureEnclaveSigningKey.restore(from: device.signingKey, context: context),
                    context: context)
                notTold = try await perform { try $0.signOut() }
            } else {
                let (vault, _) = try await openVault(with: approval)
                notTold = try await Task.detached { try vault.signOut() }.value
            }
        } catch {
            notTold = reason(error)
        }
        store.forgetAccount()
        forgetAccount(
            note: notTold.map {
                "Signed out, but the server couldn't be told (\($0)). This Mac stays in your "
                    + "device list until you remove it from another device."
            })
    }

    private func forgetAccount(note: String?) {
        lock()
        keptPlace = nil
        recentItemIDs = []
        UserDefaults.standard.removeObject(forKey: Self.expandedFolderIDsKey)
        UserDefaults.standard.removeObject(forKey: Self.oldCollapsedFolderIDsKey)
        identity = nil
        welcomePage = .start
        message = note
        phase = .welcome
    }

    /// Removes another of this account's devices, such as a lost Mac.
    func removeDevice(_ device: AccountDevice) async throws {
        let id = device.deviceId
        #if DEBUG
        if isDemo {
            devices.removeAll { $0.deviceId == id }
            kitDevices.removeAll { $0.deviceId == id }
            return
        }
        #endif
        try await perform { try $0.removeDevice(deviceId: id) }
        update(\.kitDevices, to: try await perform { try $0.kitDevices() })
        // A change of the kit started on it ended with it.
        update(\.kitChange, to: try await perform { try $0.kitChange() })
        await reloadDevices()
    }

    /// Renames one of this account's devices, this Mac or another. A name only tells them
    /// apart: the server keeps it without characters that could disguise it.
    func renameDevice(_ device: AccountDevice, to name: String) async throws {
        let id = device.deviceId
        #if DEBUG
        if isDemo {
            let cleaned = cleanDeviceName(name: name)
            if let index = devices.firstIndex(where: { $0.deviceId == id }) {
                devices[index].name = cleaned
            }
            if let index = kitDevices.firstIndex(where: { $0.deviceId == id }) {
                kitDevices[index].name = cleaned
            }
            return
        }
        #endif
        _ = try await perform { try $0.renameDevice(deviceId: id, name: name) }
        update(\.kitDevices, to: try await perform { try $0.kitDevices() })
        await reloadDevices()
    }

    /// The person added this device with the Recovery Kit themselves: this Mac stops
    /// saying so.
    func dismissKitDevice(_ device: AccountDevice) async {
        let id = device.deviceId
        kitDevices.removeAll { $0.deviceId == id }
        #if DEBUG
        if isDemo { return }
        #endif
        do {
            try await perform { try $0.dismissKitDevice(deviceId: id) }
        } catch {
            message = describe(error)
        }
    }

    /// How this Mac shows in the device list: its name from Sharing settings.
    static var thisMacName: String {
        (SCDynamicStoreCopyComputerName(nil, nil) as String?) ?? "Mac"
    }

    // MARK: -

    /// `movingFolders` does what follows from folders having moved, in one animation with
    /// their new places.
    private func reloadLocal(checkingHealth: Bool = true, movingFolders: (() -> Void)? = nil) async {
        do {
            let moving = foldersMoving
            let (raw, built, sortedGroups, sortedFolders) = try await perform { vault in
                let raw = try vault.localSnapshot().showing(moving)
                let built = VaultSnapshot.build(
                    items: raw.items, archivedFolders: Set(raw.archivedFolders))
                let sortedGroups = raw.groups.sorted { $0.name < $1.name }
                let sortedFolders = raw.folders.map(\.name).sorted()
                return (raw, built, sortedGroups, sortedFolders)
            }
            // A folder set off, or got there, as this was read: it would jump back.
            guard moving == foldersMoving else {
                return await reloadLocal(checkingHealth: checkingHealth, movingFolders: movingFolders)
            }
            update(\.identity, to: raw.identity)
            update(\.users, to: raw.knownUsers)
            update(\.kitDevices, to: raw.kitDevices)
            update(\.kitChange, to: raw.kitChange)
            update(\.kitChangeEnded, to: raw.kitChangeEnded)
            update(\.ownerChangeNotice, to: raw.ownerChangeNotice)
            cachedAbilities = raw.abilities
            if keepsDeleted == nil && raw.abilities.namesPasswords {
                keepsDeleted = true
            }
            applyBuiltSnapshot(built)
            checkEditingItemStillPresent()
            update(\.groups, to: sortedGroups)
            update(\.toChange, to: raw.toChange)
            if raw.tooNew > 0 && message == nil {
                message = "\(raw.tooNew == 1 ? "A login is" : "\(raw.tooNew) logins are") from a newer "
                    + "Keystead and can't be shown. Update Keystead to see them."
            }
            localRevision += 1
            // What's wrong with which passwords, for each login's page as well as Password
            // Health, from unlocking on: a login just saved or synced may have a better one.
            if checkingHealth {
                Task { await checkHealth(quietly: section != .health) }
            }
            let summaries = raw.folders
            withAnimation(movingFolders == nil ? nil : .folders) {
                update(
                    \.folderIDs,
                    to: Dictionary(summaries.map { ($0.name, $0.id) }, uniquingKeysWith: { a, _ in a }))
                restoreExpandedFolders()
                update(\.folders, to: sortedFolders)
                update(
                    \.folderRoles,
                    to: Dictionary(summaries.map { ($0.name, $0.role) }, uniquingKeysWith: { a, _ in a }))
                movingFolders?()
            }
        } catch {
            movingFolders?()
            message = describe(error)
        }
    }

    /// Runs a blocking call on the vault off the main thread.
    private func perform<T: Sendable>(_ work: @escaping @Sendable (Vault) throws -> T) async throws -> T {
        guard let vault else { throw AppError("Keystead is locked.") }
        let signer = self.signer
        do {
            return try await Task.detached { try work(vault) }.value
        } catch {
            guard let signer, signer.neededYou else { throw error }
            await lockToSignInAgain(vault)
            throw AppError("Keystead locked to sign in to your team's server again.")
        }
    }
}

extension LocalSnapshot {
    /// With folders on their way shown where they're going, those the server doesn't have
    /// there yet.
    fileprivate func showing(_ moving: [AppModel.FolderMoving]) -> LocalSnapshot {
        var shown = self
        for names in moving.map(\.names) where !names.isEmpty {
            for index in shown.folders.indices {
                if let name = names[shown.folders[index].name] { shown.folders[index].name = name }
            }
            for index in shown.items.indices {
                if let name = shown.items[index].folder.flatMap({ names[$0] }) { shown.items[index].folder = name }
            }
        }
        return shown
    }
}

extension ItemSummary {
    /// What this login calls its password: "Password", or a name of its own, such as
    /// "Passcode" or "PIN".
    var passwordName: String { passwordLabel.isEmpty ? "Password" : passwordLabel }

    /// That name inside a sentence: "password", "passcode", "PIN".
    var passwordWord: String { Self.inSentence(passwordName) }

    /// Its account is no longer in use, closed or blocked: it's kept as it was, in Archive.
    var isArchived: Bool { archivedAt != nil }

    /// It signs in another way than with a password: with an emailed code, or with an
    /// account elsewhere, such as Sign in with Google. Its username is the address or the
    /// account, and it has no password.
    var signsIn: Bool { !signIn.isEmpty }

    /// The code or link it signs in with comes by email.
    var signsInByEmail: Bool { signIn == "email" }

    /// The row that says how it signs in, with the address or account beside it: "Sign in
    /// with Google", or "Code or link sent to".
    var signInLabel: String { signsInByEmail ? "Code or link sent to" : "Sign in with \(signInName)" }

    /// What Return, a click or ⌘C copies: its password, or the username of one that signs
    /// in another way.
    var copyWord: String { signsIn ? "username" : passwordWord }

    /// Its second line in lists: how it signs in, if not with a password, then its username
    /// and, where it's asked for, where it lives.
    func subtitle(place: String) -> String {
        [signInName, username, place].filter { !$0.isEmpty }.joined(separator: " \u{00B7} ")
    }

    /// A field's name inside a sentence: each word lowercased, unless it's in capitals, as
    /// PIN is.
    static func inSentence(_ name: String) -> String {
        name.split(separator: " ", omittingEmptySubsequences: false).map { word in
            word.count > 1 && word == word.uppercased() && word != word.lowercased()
                ? String(word) : word.lowercased()
        }.joined(separator: " ")
    }
}

extension HealthLogin {
    /// What Password Health found wrong with this login's password, ignored or not.
    var problems: [HealthProblem] {
        [weak ? .weak : nil, reusedWith.isEmpty ? nil : .reused, oldSince == nil ? nil : .old]
            .compactMap { $0 }
    }

    /// What it found that you don't ignore.
    var unignored: [HealthProblem] { problems.filter { !ignored.contains($0) } }
}

#if DEBUG
extension AppModel {
    /// A model filled with made-up data and no vault, for looking at the main window
    /// without a server or Touch ID. Debug builds only: launch with `-demo`, or with
    /// `-demo alone` for an owner who hasn't invited anyone yet. Actions that need the
    /// vault fail with "Keystead is locked."
    private static func demoUser(
        _ id: Int64, _ name: String, owner: Bool = false, approved: Bool = true,
        removed: Bool = false, escrow: Bool = false, inviteMismatch: Bool = false
    ) -> User {
        User(
            userId: id, name: name, approved: approved, isOwner: owner, removed: removed,
            escrow: escrow, recovering: false, kitChange: false, keysReplaced: false,
            inviteMismatch: inviteMismatch,
            avatarId: id == 2 ? tileImageId(png: demoMoPicture) : "")
    }

    /// With `-slowDemo`, demo loads take as long as a slow server's, to see sheets as
    /// they load and then grow.
    func demoLatency() async {
        if CommandLine.arguments.contains("-slowDemo") {
            try? await Task.sleep(for: .milliseconds(700))
        }
    }

    static func demo(alone: Bool, big: Bool = false, manyFolders: Bool = false) -> AppModel {
        let model = AppModel()
        model.isDemo = true
        model.phase = .unlocked
        TileImages.shared.model = model
        Pictures.shared.model = model
        model.hasSynced = true
        model.identity = Identity(
            name: "Olivia", userId: 1, fingerprint: "ab12-cd34-ef56-7890-abcd-1f2e-3d4c-5b6a",
            server: "https://keys.example.com", isOwner: true,
            ownerFingerprint: "ab12-cd34-ef56-7890-abcd-1f2e-3d4c-5b6a", escrow: false, recovering: false,
            privateConnection: true)
        model.users = [demoUser(1, "Olivia", owner: true)]
        model.devices = [
            AccountDevice(
                deviceId: "00000000-0000-4000-8000-0000000000d1", name: "Olivia's MacBook Air",
                addedAt: 1_760_000_000, current: false, addedWith: "device", passwordOnly: false),
            AccountDevice(
                deviceId: "00000000-0000-4000-8000-0000000000d2", name: "Olivia's MacBook Pro",
                addedAt: 1_795_000_000, current: true, addedWith: "setup", passwordOnly: false),
        ]
        model.softwareDevices = SoftwareDevices(allowed: !alone, people: alone ? [] : [1, 2])
        if alone {
            // A new owner's only device, as right after setup.
            model.devices.removeFirst()
        } else {
            model.devices.append(AccountDevice(
                deviceId: "00000000-0000-4000-8000-0000000000d4", name: "Olivia's old PC",
                addedAt: 1_796_000_000, current: false, addedWith: "device", passwordOnly: true))
        }
        if !alone {
            model.users += [
                demoUser(2, "Mo", escrow: true),
                demoUser(3, "Sam", approved: false),
                demoUser(4, "Pat", removed: true),
                // Joined with an invite's key that doesn't prove the keys on the server.
                demoUser(5, "Tom", approved: false, inviteMismatch: true),
            ]
            model.invites = [
                PendingInvitation(
                    id: 7, name: "Riley", createdAt: 1_795_300_000,
                    expiresAt: 1_795_300_000 + 7 * 86_400),
            ]
            model.folders = ["Production", "Production / Databases", "Staging"]
            model.folderIDs = Dictionary(
                uniqueKeysWithValues: model.folders.enumerated().map { ($1, "demo-folder-\($0)") })
            // Opened by Olivia; Staging stays collapsed, as every folder starts.
            model.expandedFolders = ["Production"]
            // Mo's Staging folder, shared with Olivia to view.
            model.folderRoles = [
                "Production": .manage, "Production / Databases": .manage, "Staging": .view,
            ]
            model.items = [
                ItemSummary(
                    id: "00000000-0000-4000-8000-000000000001", folder: "Production",
                    name: "AWS root", username: "root@example.com", url: "https://aws.amazon.com",
                    owner: nil, sharedWith: ["Mo"], sharedWithGroups: [], sharedWithMe: false,
                    role: .manage, hasOneTimeCode: true, fields: ["Account ID", "Root MFA serial", "2FA backup codes"],
                    description: "Root of the company's AWS organization. Use only to fix IAM.",
                    passwordLabel: "", tileColor: "orange", tileIcon: "symbol:cloud", tileImageId: "",
                    signIn: "", signInName: "", signInLogin: "", archivedAt: nil, archiveReason: "", related: [],
                    // Its account ID isn't secret: it's shown, as it's read out to AWS support.
                    shownFields: [LoginField(name: "Account ID", value: "1234-5678-9012", hidden: false)]),
                ItemSummary(
                    id: "00000000-0000-4000-8000-000000000002", folder: "Staging",
                    name: "Database", username: "admin", url: "",
                    owner: nil, sharedWith: [], sharedWithGroups: [], sharedWithMe: false,
                    role: .view, hasOneTimeCode: false, fields: [], description: "", passwordLabel: "",
                    tileColor: "indigo", tileIcon: "symbol:database", tileImageId: "",
                    signIn: "", signInName: "", signInLogin: "", archivedAt: nil, archiveReason: "", related: []),
                ItemSummary(
                    id: "00000000-0000-4000-8000-000000000003", folder: nil,
                    name: "Bank", username: "olivia@example.com", url: "https://bank.example.com",
                    owner: nil, sharedWith: [], sharedWithGroups: ["On-call"], sharedWithMe: false,
                    role: .manage, hasOneTimeCode: false, fields: ["PIN"],
                    description: "The company's current account.", passwordLabel: "",
                    tileColor: "green", tileIcon: "symbol:bank", tileImageId: "",
                    signIn: "", signInName: "", signInLogin: "", archivedAt: nil, archiveReason: "", related: []),
                ItemSummary(
                    id: "00000000-0000-4000-8000-000000000004", folder: nil,
                    name: "Domain registrar", username: "ops@example.com", url: "",
                    owner: "Mo", sharedWith: [], sharedWithGroups: [], sharedWithMe: true,
                    role: .edit, hasOneTimeCode: false, fields: [], description: "",
                    passwordLabel: "Passcode", tileColor: "", tileIcon: "", tileImageId: "",
                    signIn: "", signInName: "", signInLogin: "", archivedAt: nil, archiveReason: "", related: []),
            ]
            model.groups = [
                GroupSummary(
                    id: "00000000-0000-4000-8000-0000000000a1", name: "Engineering",
                    members: [
                        GroupMember(userId: 1, name: "Olivia", isManager: true, isMe: true),
                        GroupMember(userId: 2, name: "Mo", isManager: false, isMe: false),
                    ],
                    isMember: true, canManage: true, canAdd: true),
                GroupSummary(
                    id: "00000000-0000-4000-8000-0000000000a2", name: "On-call",
                    members: [GroupMember(userId: 2, name: "Mo", isManager: true, isMe: false)],
                    isMember: false, canManage: true, canAdd: false),
            ]
            model.keepsDeleted = true
            model.recentlyDeleted = [
                DeletedLogin(
                    itemId: "00000000-0000-4000-8000-000000000005", name: "Old VPN",
                    username: "ops", folder: "Production", deletedBy: "Mo",
                    deletedAt: 1_795_400_000, keptUntil: 1_795_400_000 + 30 * 86_400),
                DeletedLogin(
                    itemId: "00000000-0000-4000-8000-000000000006", name: "Old Jenkins",
                    username: "admin", folder: "Staging", deletedBy: "Olivia",
                    deletedAt: 1_795_300_000, keptUntil: 1_795_300_000 + 30 * 86_400),
                DeletedLogin(
                    itemId: "00000000-0000-4000-8000-000000000007", name: "Expired trial",
                    username: "olivia@example.com", folder: nil, deletedBy: "Olivia",
                    deletedAt: 1_795_200_000, keptUntil: 1_795_200_000 + 30 * 86_400),
            ]
            model.health = PasswordHealth(
                logins: [
                    HealthLogin(
                        itemId: "00000000-0000-4000-8000-000000000001", name: "AWS root",
                        username: "root", folder: "Production", weak: false,
                        reusedWith: ["Bank"], reusedIds: ["00000000-0000-4000-8000-000000000003"],
                        oldSince: 1_740_000_000, ignored: []),
                    HealthLogin(
                        itemId: "00000000-0000-4000-8000-000000000003", name: "Bank",
                        username: "olivia", folder: nil, weak: true,
                        reusedWith: ["AWS root"], reusedIds: ["00000000-0000-4000-8000-000000000001"],
                        oldSince: nil, ignored: []),
                ],
                checked: 6, agesKnown: true, ignoredOnlyHere: false)
            // Pat, removed from the team, could see two of Olivia's logins.
            model.toChange = [
                ToChange(
                    itemId: "00000000-0000-4000-8000-000000000001", name: "AWS root",
                    folder: "Production", userId: 4, userName: "Pat", since: 1_795_500_000),
                ToChange(
                    itemId: "00000000-0000-4000-8000-000000000003", name: "Bank",
                    folder: nil, userId: 4, userName: "Pat", since: 1_795_500_000),
            ]
        }
        if manyFolders {
            // More folders than the sidebar shows at once, so it scrolls, as a big team's does.
            // Three levels deep, as a big team's are: each level opens after the one above
            // it when the sidebar appears.
            let clients = (1...30).map { String(format: "Agents / East / AGENT-%03d", $0) }
                + (31...60).map { String(format: "Agents / West / AGENT-%03d", $0) }
                + (1...10).map { String(format: "Clients / Europe / Client %02d", $0) }
                + (11...20).map { String(format: "Clients / Asia / Client %02d", $0) }
            model.folders += clients
            model.expandedFolders.formUnion([
                "Agents", "Agents / East", "Agents / West", "Clients", "Clients / Europe", "Clients / Asia",
            ])
            model.folders.sort { $0.localizedStandardCompare($1) == .orderedAscending }
            model.folderIDs = Dictionary(
                uniqueKeysWithValues: model.folders.enumerated().map { ($1, "demo-folder-\($0)") })
            for client in clients { model.folderRoles[client] = .manage }
            // A folder archived as a whole, so Archive opens to show it, as it does for a team
            // that's archived some: the sidebar then appears with its groups closed and opens
            // them a level at a time.
            model.showDemoAgency(true)
            let now = Int64(Date().timeIntervalSince1970)
            model.items = model.items.map { item in
                guard item.folder?.hasPrefix("Old Agency") == true else { return item }
                var item = item
                item.archivedAt = now
                item.archiveReason = "Contract ended"
                item.archivedWith = "Old Agency"
                return item
            }
            // A folder with more logins than its list shows at once.
            model.items += (0..<40).map { index in
                ItemSummary(
                    id: String(format: "00000000-0000-4000-8000-%012d", 9000 + index),
                    folder: "Agents / West / AGENT-053", name: "Agent login \(index)",
                    username: "agent\(index)@example.com", url: "https://agent\(index).example.com",
                    owner: nil, sharedWith: [], sharedWithGroups: [], sharedWithMe: false, role: .manage,
                    hasOneTimeCode: false, fields: [], description: "", passwordLabel: "", tileColor: "",
                    tileIcon: "", tileImageId: "", signIn: "", signInName: "", signInLogin: "",
                    archivedAt: nil, archiveReason: "", related: [])
            }
        }
        if big {
            // 5,000 logins, for `-measure`: a tenth on To Change, a tenth on Password Health.
            let folders = ["Production", "Production / Databases", "Staging", nil]
            model.items = (0..<5000).map { index in
                ItemSummary(
                    id: String(format: "00000000-0000-4000-8000-%012d", 1000 + index),
                    folder: folders[index % folders.count], name: "Login \(index)",
                    username: "user\(index)@example.com", url: "https://site\(index).example.com",
                    owner: nil, sharedWith: index % 7 == 0 ? ["Mo"] : [], sharedWithGroups: [],
                    sharedWithMe: false, role: .manage, hasOneTimeCode: index % 5 == 0, fields: [],
                    description: "", passwordLabel: "", tileColor: "", tileIcon: "", tileImageId: "",
                    signIn: "", signInName: "", signInLogin: "", archivedAt: nil, archiveReason: "", related: [])
            }
            model.toChange = model.items.enumerated().filter { $0.offset % 10 == 0 }.map {
                ToChange(
                    itemId: $0.element.id, name: $0.element.name, folder: $0.element.folder,
                    userId: 4, userName: "Pat", since: 1_795_500_000)
            }
            model.health = PasswordHealth(
                logins: model.items.enumerated().filter { $0.offset % 10 == 5 }.map {
                    HealthLogin(
                        itemId: $0.element.id, name: $0.element.name,
                        username: $0.element.username, folder: $0.element.folder, weak: true,
                        reusedWith: [], reusedIds: [], oldSince: nil, ignored: [])
                },
                checked: 5000, agesKnown: true, ignoredOnlyHere: false)
        }
        return model
    }

    /// With `-crowd`, everything is shared with more people than a sheet has room for.
    private static let demoCrowd: Sharing? = CommandLine.arguments.contains("-crowd")
        ? Sharing(
            people: ["Olivia", "Mo", "Ada", "Ben", "Cleo", "Dan", "Eve", "Finn", "Gus", "Hana", "Ivo", "Jo", "Kim", "Lou"]
                .enumerated().map { index, name in
                    Person(userId: Int64(index + 1), name: name, role: index == 0 ? .manage : .edit, isMe: index == 0)
                },
            groups: [GroupShare(
                groupId: "00000000-0000-4000-8000-0000000000a1", name: "Engineering", role: .edit, isMine: true)])
        : nil

    static func demoSharing(_ folder: String) -> Sharing {
        if let demoCrowd { return demoCrowd }
        // Databases is yours alone, so logins moving between it and No Folder move unasked.
        if folder == "Production / Databases" {
            return Sharing(people: [Person(userId: 1, name: "Olivia", role: .manage, isMe: true)], groups: [])
        }
        return folder == "Production"
            ? Sharing(
                people: [Person(userId: 1, name: "Olivia", role: .manage, isMe: true),
                         Person(userId: 2, name: "Mo", role: .edit, isMe: false)],
                groups: [GroupShare(
                    groupId: "00000000-0000-4000-8000-0000000000a1", name: "Engineering",
                    role: .edit, isMine: true)])
            : Sharing(
                people: [Person(userId: 2, name: "Mo", role: .manage, isMe: false),
                         Person(userId: 1, name: "Olivia", role: .view, isMe: true)],
                groups: [])
    }

    static func demoSharing(_ item: ItemSummary) -> Sharing {
        if let demoCrowd { return demoCrowd }
        return switch item.name {
        case "AWS root":
            Sharing(people: [Person(userId: 2, name: "Mo", role: .edit, isMe: false)], groups: [])
        case "Domain registrar":
            Sharing(
                people: [Person(userId: 2, name: "Mo", role: .manage, isMe: false),
                         Person(userId: 1, name: "Olivia", role: .edit, isMe: true)],
                groups: [])
        default:
            Sharing(
                people: [Person(userId: 1, name: "Olivia", role: .manage, isMe: true)],
                groups: [GroupShare(
                    groupId: "00000000-0000-4000-8000-0000000000a2", name: "On-call",
                    role: .view, isMine: false)])
        }
    }

    /// The file the demo's import shows the logins of; another asks for its passphrase.
    static let demoImportFile = URL(fileURLWithPath: "/Users/Shared/passbolt-export.kdbx")

    #if DEBUG
    /// A demo login's password, made up; with `-noPassword`, Bank has none, as a site that
    /// only sends codes, and its PIN is empty.
    static func demoPassword(of item: ItemSummary) -> String {
        item.name == "Bank" && demoLacksPassword ? "" : "correct-horse-battery"
    }
    private static let demoLacksPassword = CommandLine.arguments.contains("-noPassword")

    /// A demo login's custom field.
    static func demoFieldValue(_ name: String) -> String {
        switch name {
        case "Account ID": "1234-5678-9012"
        // One per line, as sites give them.
        case "2FA backup codes": "4821-0937\n7713-5520\n3096-1184\n6257-8841\n9902-4416\n1538-7709"
        case "PIN": demoLacksPassword ? "" : "4321"
        default: "GA-7Q2K-91XZ"
        }
    }
    #endif

    #if DEBUG
    /// What deleting a demo folder would do. Production has many folders inside, as an
    /// imported tree would, one of them Mo's.
    static func demoDeletion(of chosen: [String], folders: [String]) -> FolderDeletion {
        var inside = folders.filter { name in
            !chosen.contains(name) && chosen.contains { name.hasPrefix($0 + " / ") }
        }.map {
            FolderContents(name: $0, logins: 4, unreadable: 0, toChange: 0, manage: true)
        }
        if chosen.contains("Production") {
            let more: [(String, UInt64, Bool)] = [
                ("Payments", 12, true), ("Payments / Stripe", 3, true), ("Payments / Adyen", 2, true),
                ("Monitoring", 6, true), ("Monitoring / Grafana", 1, true), ("Kubernetes", 9, false),
                ("Kubernetes / Staging cluster with a long name", 5, true),
            ]
            inside += more.map {
                FolderContents(
                    name: "Production / \($0.0)", logins: $0.1, unreadable: 0, toChange: 0, manage: $0.2)
            }
            inside.sort { $0.name < $1.name }
        }
        let own = chosen.map {
            FolderContents(
                name: $0, logins: $0 == "Production" ? 3 : 2, unreadable: 0,
                toChange: $0 == "Production" ? 1 : 0, manage: true)
        }
        return FolderDeletion(folders: own, inside: inside)
    }
    #endif

    /// What importing a Passbolt export would do, for the demo.
    static let demoImportPreview = ImportPreview(
        folders: [
            ("Clients", true, 0), ("Clients / Acme", true, 5), ("Clients / Beta", true, 3),
            ("Clients / Gamma Industries with a long name", true, 2),
            ("Engineering", true, 0), ("Engineering / CI", true, 6), ("Engineering / Cloud", true, 9),
            ("Finance", true, 4), ("HR", true, 2), ("Marketing", true, 8),
            ("Marketing / Social", true, 4), ("Production", false, 31),
            ("Production / Databases", true, 12), ("Production / Payments", true, 6),
            ("Production / Payments / Adyen", true, 2), ("Production / Payments / Stripe", true, 3),
        ].map { ImportFolderSummary(name: $0.0, new: $0.1, logins: $0.2) },
        own: 5, duplicates: 2,
        viewOnly: [ImportFolderSummary(name: "Staging", new: false, logins: 4)],
        oneTimeCodes: 9, customFields: 14, fieldsIntoNotes: false)

    /// AWS root's history.
    /// AWS root as it was in each of the demo's versions.
    static func demoHistoryVersion(_ version: UInt64) -> HistoryVersion {
        HistoryVersion(
            name: "AWS root", username: "root@example.com", url: "https://aws.amazon.com",
            description: "Root of the company's AWS organization. Use only to fix IAM.",
            passwordLabel: "", password: "older-password-\(version)", signIn: "", signInName: "", archived: false,
            archiveReason: "",
            notes: version >= 4 ? "Rotate every quarter. The MFA device is in the office safe."
                : "Rotate every quarter.",
            hasOneTimeCode: version >= 2,
            fields: [
                LoginField(name: "Account ID", value: "1234-5678-9012", hidden: false),
                LoginField(name: "Root MFA serial", value: "arn:aws:iam::123456789012:mfa/root"),
            ])
    }

    static let demoHistory = [
        HistoryEntry(
            version: 5, author: "Olivia", savedAt: 1_795_600_000, current: true, readable: true,
            changes: ["password"]),
        HistoryEntry(
            version: 4, author: "Mo", savedAt: 1_795_300_000, current: false, readable: true,
            changes: ["notes"]),
        HistoryEntry(
            version: 3, author: "Olivia", savedAt: 1_794_900_000, current: false, readable: true,
            changes: []),
        HistoryEntry(
            version: 2, author: "Olivia", savedAt: nil, current: false, readable: true,
            changes: ["password", "one-time code"]),
        HistoryEntry(
            version: 1, author: "Olivia", savedAt: nil, current: false, readable: false,
            changes: []),
    ]

    /// Shows both notices at the bottom of the window, as after a failed sync and a copy.
    /// The welcome screen as while this Mac waits for its account from another device, or
    /// back to the vault.
    func showDemoJoining(_ joining: Bool = true) {
        phase = joining ? .welcome : .unlocked
        joiningCode = joining ? "e0df-9242-f81b-7272-aa2f" : nil
    }

    /// The demo team's server at an http:// address, as a Mac set up before 0.18.0 could
    /// have it, or back at its https:// one.
    func showDemoPlainHTTP(_ plain: Bool = true) {
        guard var identity else { return }
        identity.server = plain ? "http://keys.example.com:8080" : "https://keys.example.com"
        identity.privateConnection = !plain
        self.identity = identity
    }

    /// A change of the demo account's Recovery Kit while it waits: started on this Mac or
    /// another, the owner's or a member's; nil for none.
    func showDemoKitChange(here: Bool, owner: Bool) {
        let today = Calendar.current.date(bySettingHour: 14, minute: 2, second: 0, of: .now) ?? .now
        let started = Int64(today.timeIntervalSince1970)
        let until = started + (owner ? 72 : 7 * 24) * 3600
        kitChange = KitChange(
            here: here, deviceId: here ? "this" : devices.first { !$0.current }?.deviceId ?? "other",
            deviceName: "MacBook Pro", startedAt: started, until: until,
            lapsesAt: owner ? until + 7 * 24 * 3600 : until,
            fingerprint: "3f2a-9c41-07be-d58e-1a6c-44f0-92d7-e31b", owner: owner)
    }

    func hideDemoKitChange() {
        kitChange = nil
    }

    /// The change ended without being done, as the device it was started on went, or, the
    /// owner's, wasn't there to finish it.
    func showDemoKitChangeEnded(_ on: Bool = true, why: KitChangeEnd = .deviceGone) {
        kitChange = nil
        kitChangeEnded = on
            ? KitChangeEnded(deviceName: "MacBook Pro", here: false, owner: true, why: why) : nil
    }

    func showDemoKitChanged(_ on: Bool = true) {
        kitChanged = on
    }

    /// The team's owner changed their Recovery Kit, and invites stopped working.
    func showDemoOwnerChange(_ on: Bool = true) {
        ownerChangeNotice = on
            ? OwnerChangeNotice(at: Int64(Date.now.timeIntervalSince1970),
                fingerprint: "3f2a-9c41-07be-d58e-1a6c-44f0-92d7-e31b")
            : nil
        revokedInvites = on ? ["Riley"] : []
    }

    /// Mo is changing their Recovery Kit, waiting for the owner to approve it.
    func showDemoMemberKitChange(_ on: Bool = true) {
        users = users.map { user in
            guard user.userId == 2 else { return user }
            var user = user
            user.recovering = on
            user.kitChange = on
            return user
        }
    }

    /// Someone added a device to the demo account with its Recovery Kit, today at 14:02,
    /// or, with `false`, it's gone again.
    func showDemoKitDevice(_ added: Bool = true) {
        let id = "00000000-0000-4000-8000-0000000000d3"
        devices.removeAll { $0.deviceId == id }
        kitDevices = []
        guard added else { return }
        let today = Calendar.current.date(bySettingHour: 14, minute: 2, second: 0, of: .now) ?? .now
        let device = AccountDevice(
            deviceId: id, name: "MacBook Pro", addedAt: Int64(today.timeIntervalSince1970),
            current: false, addedWith: "kit", passwordOnly: false)
        devices.append(device)
        kitDevices = [device]
    }

    func showDemoWelcome(_ page: WelcomePage) {
        joiningCode = nil
        recoveryClaim = nil
        approvedKeys = nil
        message = nil
        welcomePage = page
        phase = .welcome
    }

    func showDemoWaitingForOwner() {
        showDemoWelcome(.recoverWithHelp)
        recoveryClaim = RecoveryClaimInfo(
            userId: 2, name: "Mo", fingerprint: "7e3a-91c4-0b2d-58f6-a1e9-c03b-6d8e-24f7")
    }

    func showDemoPhase(_ phase: Phase) {
        recoveryClaim = nil
        lockNote = nil
        self.phase = phase
    }

    /// Locks as Keystead does, for snapshots of coming back after unlocking; the demo's
    /// made-up logins, folders and people are put back by `showDemoUnlocked`.
    func showDemoLocked() {
        lock()
    }

    /// What `showDemoUnlocked` puts back.
    private func keepDemoData() {
        let (items, folders, folderRoles, folderIDs) = (items, folders, folderRoles, folderIDs)
        let (expanded, users, groups, toChange, health) = (expandedFolders, users, groups, toChange, health)
        let (deleted, invites, devices, identity) = (recentlyDeleted, invites, devices, identity)
        let softwareDevices = softwareDevices
        demoUnlock = { [self] in
            self.items = items
            self.folders = folders
            self.folderRoles = folderRoles
            self.folderIDs = folderIDs
            self.expandedFolders = expanded
            self.users = users
            self.groups = groups
            self.toChange = toChange
            self.health = health
            self.recentlyDeleted = deleted
            self.invites = invites
            self.devices = devices
            self.softwareDevices = softwareDevices
            self.identity = identity
        }
    }

    /// Unlocking the demo by hand, as a Mac unlocks: the working screen while Touch ID would
    /// ask, back where the window was, then a sync that finds nothing new.
    private func unlockDemo() async {
        phase = .working(Self.unlockingStatus)
        try? await Task.sleep(for: .seconds(0.8))
        showDemoUnlocked()
        try? await Task.sleep(for: .seconds(0.5))
        showDemoSynced()
    }

    /// What a sync just after unlocking does to the lists when nothing changed: the logins
    /// and folders read again, each list given what it already had.
    func showDemoSynced() {
        items = items.map { $0 }
        folders = folders.map { $0 }
        toChange = toChange.map { $0 }
    }

    /// Unlocks after `showDemoLocked`, back where the window was, as unlocking does.
    func showDemoUnlocked() {
        demoUnlock?()
        demoUnlock = nil
        bringBackPlace()
        phase = .unlocked
    }

    /// Locked to sign in again, with a server too old to renew sessions: the longest note.
    /// A message from before stays hidden behind it.
    func showDemoLockedToSignIn() {
        message = "Couldn't sync (couldn't reach the server). Showing the copy on this Mac."
        lockNote = Self.signInAgainNote(serverRenews: false)
        phase = .locked
    }

    func showDemoNotices() {
        message = "Couldn't sync (couldn't reach the server). Showing the copy on this Mac."
        copiedName = "AWS root"
        updates.showDemo()
    }
}
#endif

/// A recovery kit's contents: the secret's 24 words and what's needed to use them.
struct RecoveryKit {
    let words: [String]
    let name: String
    let server: String
    /// Of the keys these words give: a new kit's differs from the account's until its change
    /// is done.
    let fingerprint: String
    let ownerFingerprint: String

    init(secret: Data, identity: Identity) throws {
        words = try recoveryWords(accountSecret: secret).split(separator: " ").map(String.init)
        name = identity.name
        server = identity.server
        fingerprint = try accountFingerprint(accountSecret: secret)
        // The owner's own kit names the owner by the same keys.
        ownerFingerprint = identity.isOwner ? fingerprint : identity.ownerFingerprint
    }
}

extension ItemSummary: Identifiable {
    /// Where a login lives, in a few words: its folder, who shared it with you, or that it's
    /// yours alone.
    var place: String {
        if let folder { return folder }
        if let owner { return "From \(owner)" }
        if sharedWithMe { return "Shared with you" }
        if sharedWithAll.isEmpty { return "Only you" }
        return "Shared with \(ListFormatter.localizedString(byJoining: sharedWithAll))"
    }

    /// Everyone and every group it's shared with directly, people first.
    var sharedWithAll: [String] {
        sharedWith + sharedWithGroups
    }
}

extension GroupSummary: Identifiable {}

extension DeletedLogin: Identifiable {
    public var id: String { itemId }
}

extension GroupMember: Identifiable {
    public var id: Int64 { userId }
}

extension GroupShare: Identifiable {
    public var id: String { groupId }
}

extension User: Identifiable {
    public var id: Int64 { userId }
}

extension PendingInvitation: Identifiable {}

extension Person: Identifiable {
    public var id: Int64 { userId }
}

extension Role {
    /// How a role reads in a picker.
    var label: String {
        switch self {
        case .view: "Can view"
        case .edit: "Can edit"
        case .manage: "Can manage"
        }
    }

    static let all: [Role] = [.view, .edit, .manage]
}

struct AppError: LocalizedError {
    let errorDescription: String?

    init(_ message: String) {
        errorDescription = message
    }
}

/// A short, readable reason for an error.
/// The owner cancelled a recovery this Mac was waiting on, or it expired.
private struct RecoveryEnded: LocalizedError {
    var errorDescription: String? {
        "The owner cancelled this recovery, or it expired. Ask them to start again."
    }
}

/// Why something failed, to say on its own; `reason` is for the middle of a sentence.
func describe(_ error: Error) -> String {
    if case CoreError.NoAnswer(let message) = error { return sentence(message) }
    return reason(error)
}

/// Why something failed, to put in a sentence: "Couldn't sync (…)."
func reason(_ error: Error) -> String {
    if let error = error as? CoreError {
        switch error {
        case .InvalidInput(let message), .Failed(let message), .NoAnswer(let message),
            .WrongPassphrase(let message):
            return message
        }
    }
    if let error = error as? LAError, error.code == .userCancel || error.code == .appCancel {
        return "Cancelled."
    }
    return error.localizedDescription
}

/// "this Recovery Kit was replaced…" as a sentence of its own: "This Recovery Kit was
/// replaced….".
func sentence(_ reason: String) -> String {
    let sentence = reason.prefix(1).uppercased() + reason.dropFirst()
    return sentence.hasSuffix(".") ? sentence : sentence + "."
}

/// Hands a long job's progress from the core's thread to the main actor, in order, and
/// asks a job that can stop part way to stop.
final class ProgressRelay: JobProgress, @unchecked Sendable {
    private let report: @MainActor (Int, Int) -> Void
    private let lock = NSLock()
    private var stopped = false

    init(_ report: @escaping @MainActor (Int, Int) -> Void) {
        self.report = report
    }

    /// Stops the job at its next step, if it can stop part way.
    func stop() {
        lock.withLock { stopped = true }
    }

    func advanced(done: UInt64, total: UInt64) -> Bool {
        let report = self.report
        DispatchQueue.main.async {
            MainActor.assumeIsolated { report(Int(done), Int(total)) }
        }
        return lock.withLock { !stopped }
    }
}
