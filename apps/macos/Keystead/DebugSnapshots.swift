#if DEBUG
import AppKit
import SwiftUI
import UniformTypeIdentifiers

/// Debug builds only: with `-snapshot`, steps the main window through its sections and
/// selections, saves a picture of each (and of any sheet) and how its split view's columns
/// are laid out, then quits. Pair it with `-demo`. Everything goes to the app's temporary
/// folder, inside its sandbox container; the path is printed.
///
///   Keystead.app/Contents/MacOS/Keystead -demo -snapshot
enum DebugSnapshots {
    @MainActor
    static func runIfRequested(_ model: AppModel) async {
        if CommandLine.arguments.contains("-shuffleFolders") { return await shuffleFolders(model) }
        if CommandLine.arguments.contains("-sheets") { return await showSheets(model) }
        if CommandLine.arguments.contains("-panelHeights") { return await panelHeights(model) }
        guard CommandLine.arguments.contains("-snapshot") else { return }
        let directory = FileManager.default.temporaryDirectory.appending(path: "snapshots")
        try? FileManager.default.removeItem(at: directory)
        try? FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        var report = ""

        // Each step sets up the window, then it's captured. With a team, also select a
        // login and each kind of person, and show the notices.
        var steps: [(String, () -> Void)] = [
            ("1-all-logins", { model.section = .allLogins }),
            ("2-people", { model.section = .people }),
        ]
        if model.users.count <= 1 {
            steps += [
                ("2a-kit-after-setup", { model.sheet = .recoveryKit(afterSetup: true) }),
                ("2b-kit-closed", { model.sheet = nil }),
                // The owner's only device: the strongest warning.
                ("2c-sign-out", { model.sheet = .signOut }),
                ("2d-closed", { model.sheet = nil }),
                ("2e-no-groups", { model.section = .groups }),
                // Every sidebar row stays, empty or not.
                ("2f-nothing-shared", { model.section = .sharedWithMe }),
                ("2g-nothing-to-change", { model.section = .toChange }),
                ("2h-nothing-deleted", { model.section = .recentlyDeleted }),
                ("2i-no-folder", { model.section = .noFolder }),
            ]
        } else {
            steps += [
                ("3-person-waiting", { model.selectedUserID = 3 }),
                ("3b-person-mismatch", { model.selectedUserID = 5 }),
                // Riley was invited and hasn't joined; the same toolbar, greyed out.
                ("3a-invite-waiting", {
                    model.selectedUserID = nil
                    model.selectedInviteID = 7
                }),
                ("4-person-approved", {
                    model.section = .people
                    model.selectedUserID = 2
                }),
                // Pat was removed and could see two of Olivia's logins.
                ("4a-person-removed", { model.selectedUserID = 4 }),
                ("5-person-you", {
                    model.section = .people
                    model.selectedUserID = 1
                }),
                // Its foot: the devices, and the owner's say about PCs without a security chip.
                ("5-person-you-devices", { scrollDetailToEnd() }),
                ("5a-recovery-kit", { model.sheet = .recoveryKit(afterSetup: false) }),
                ("5b-kit-closed", { model.sheet = nil }),
                ("5c-sign-out", { model.sheet = .signOut }),
                ("5d-closed", { model.sheet = nil }),
                ("5e-add-device", { model.sheet = .addDevice }),
                ("5f-closed", { model.sheet = nil }),
                // Renaming a device: the sheet, then the list with its new name.
                ("5f1-rename-device", {
                    model.section = .people
                    model.selectedUserID = 1
                    model.sheet = .renameDevice(model.devices[0])
                }),
                ("5f2-device-renamed", {
                    model.sheet = nil
                    Task { try? await model.renameDevice(model.devices[0], to: "Studio MacBook Air") }
                }),
                ("5g-adding-this-mac", { model.showDemoJoining() }),
                ("5h-back", { model.showDemoJoining(false) }),
                ("5i-plain-http", { model.showDemoPlainHTTP() }),
                ("5j-https-again", { model.showDemoPlainHTTP(false) }),
                // A device added with the Recovery Kit: said on every page, and in the list.
                ("5k-kit-device", { model.showDemoKitDevice() }),
                ("5l-kit-device-listed", { model.selectedUserID = 1 }),
                ("5m-kit-device-gone", { model.showDemoKitDevice(false) }),
                // Changing the Recovery Kit: the sheet, then each notice it brings.
                ("5n-change-kit", { model.sheet = .changeKit }),
                ("5o-closed", { model.sheet = nil }),
                ("5p-kit-change-waiting", { model.showDemoKitChange(here: true, owner: false) }),
                ("5q-kit-change-elsewhere", { model.showDemoKitChange(here: false, owner: false) }),
                ("5r-owner-kit-change", { model.showDemoKitChange(here: true, owner: true) }),
                ("5r1-sign-out-ends-it", { model.sheet = .signOut }),
                ("5r2-closed", { model.sheet = nil }),
                ("5r3-kit-change-ended", { model.showDemoKitChangeEnded() }),
                ("5r4-kit-change-lapsed", { model.showDemoKitChangeEnded(why: .lapsed) }),
                ("5s-kit-changed", {
                    model.showDemoKitChangeEnded(false)
                    model.showDemoKitChanged()
                }),
                ("5t-owner-changed", {
                    model.showDemoKitChanged(false)
                    model.showDemoOwnerChange()
                }),
                ("5u-member-changing", {
                    model.showDemoOwnerChange(false)
                    model.showDemoMemberKitChange()
                    model.selectedUserID = 2
                }),
                ("5v-approve-new-kit", { model.sheet = .helpRecover(model.users[1]) }),
                ("5w-closed", {
                    model.sheet = nil
                    model.showDemoMemberKitChange(false)
                }),
                ("6-login", {
                    model.section = .allLogins
                    model.selectedItemID = model.items.first?.id
                }),
                // The demo's third login is Olivia's own; the fourth Mo shared with her.
                ("6a-own-login", { model.selectedItemID = model.items[2].id }),
                // Bank isn't in Production: nothing there yet, then AWS root; Staging has
                // neither; back in Production, AWS root comes back.
                ("6a01-production", { model.selectInSidebar([.folder("Production")]) }),
                ("6a02-aws-picked", { model.selectInList([model.items[0].id]) }),
                ("6a03-staging", { model.selectInSidebar([.folder("Staging")]) }),
                ("6a04-production-again", { model.selectInSidebar([.folder("Production")]) }),
                ("6a05-all-logins-keeps-it", { model.selectInSidebar([.allLogins]) }),
                ("6a06-bank-again", { model.selectedItemID = model.items[2].id }),
                ("6b-share-login", { model.sheet = .shareLogin(model.items[2]) }),
                ("6c-closed", { model.sheet = nil }),
                // Edited in place: Bank, then from its To Change warning, then AWS root,
                // which has one-time codes.
                ("6c1-edit-login", { model.startEditing(model.items[2]) }),
                ("6c1-edit-login-below", { scrollDetailToBottom() }),
                ("6c1-cancelled", { model.stopEditing() }),
                ("6c1a-change-password", { model.startEditing(model.items[2], password: true) }),
                ("6c2-closed", { model.stopEditing() }),
                ("6c2a-edit-with-code", { model.startEditing(model.items[0]) }),
                // Other Length… from Generate's menu, which a snapshot can't show open.
                ("6c2a01-other-length", {
                    NotificationCenter.default.post(name: GenerateButton.demoOtherLength, object: nil)
                }),
                ("6c2a02-closed", {
                    NotificationCenter.default.post(name: GenerateButton.demoOtherLength, object: false)
                }),
                ("6c2a1-notes-shown", { model.demoShowsNotes = true }),
                ("6c2a1b-notes-shown-below", { scrollDetailToBottom() }),
                ("6c2a1c-notes-hidden-below", {
                    model.demoShowsNotes = false
                    Task {
                        try? await Task.sleep(for: .seconds(0.5))
                        scrollDetailToBottom()
                    }
                }),
                ("6c2a1d-notes-shown-again", { model.demoShowsNotes = true }),
                // A change, then a click on another login: asked whether to save, over the
                // editor, with the clicked login selected behind; Cancel goes back.
                ("6c2a2-leave-asked", {
                    model.editingChanged = true
                    model.selectInList([model.items[2].id])
                }),
                ("6c2a3-leave-cancelled", { pressInSheet("Cancel") }),
                // The same from the sidebar: People shows behind the question.
                ("6c2a4-leave-sidebar", { model.selectInSidebar([.people]) }),
                ("6c2a5-sidebar-cancelled", { pressInSheet("Cancel") }),
                ("6c2a6-leave-dont-save", {
                    model.selectInList([model.items[2].id])
                    Task {
                        try? await Task.sleep(for: .seconds(0.8))
                        pressInSheet("Don't Save")
                    }
                }),
                // Asking for a sheet while editing with changes: asked first, then the sheet.
                ("6c2a6a-sheet-asked", {
                    model.startEditing(model.items[2])
                    Task {
                        try? await Task.sleep(for: .seconds(0.5))
                        model.editingChanged = true
                        model.sheet = .history(model.items[2])
                    }
                }),
                ("6c2a6b-sheet-after-dont-save", { pressInSheet("Don't Save") }),
                ("6c2a6c-closed", { model.sheet = nil }),
                ("6c2a7-viewing-notes", {
                    model.selectedItemID = model.items[0].id
                    model.demoShowsNotes = true
                }),
                ("6c2b-closed", {
                    model.demoShowsNotes = false
                    model.stopEditing()
                }),
                ("6c2c-history", { model.sheet = .history(model.items[0]) }),
                // Restoring version 4, as Restore in its question would: a spinner says it's
                // under way, and the sheet closes once it's saved.
                ("6c2c-history-restoring", {
                    model.demoRestoreDelay = .seconds(2.5)
                    model.demoRestoresPicked = true
                }),
                ("6c2c-history-restored", {
                    model.demoRestoreDelay = .zero
                    model.demoRestoresPicked = false
                }),
                ("6c2c0-import-passphrase", {
                    model.sheet = .importLogins(URL(fileURLWithPath: "/Users/Shared/Team export.kdbx"))
                }),
                ("6c2c0b-closed", { model.sheet = nil }),
                ("6c2c1-import", { model.sheet = .importLogins(AppModel.demoImportFile) }),
                // Importing them, part way: a bar, and Stop.
                ("6c2c1a-importing", { model.showDemoProgress(.init(done: 40, total: 102)) }),
                ("6c2c1a2-closed", {
                    model.sheet = nil
                    model.showDemoProgress(nil)
                }),
                ("6c2c1b-export", { model.sheet = .exportLogins }),
                ("6c2d-closed", { model.sheet = nil }),
                // AWS root: in a folder, and also shared with Mo.
                ("6c3-delete-login", { model.sheet = .deleteLogin(model.items[0]) }),
                ("6c4-closed", { model.sheet = nil }),
                // Bank: Olivia's own; Domain registrar: Mo's, shared with her.
                ("6c5-delete-own", { model.sheet = .deleteLogin(model.items[2]) }),
                ("6c6-closed", { model.sheet = nil }),
                ("6c7-delete-shared", { model.sheet = .deleteLogin(model.items[3]) }),
                ("6c7b-closed", { model.sheet = nil }),
                // Several at once: AWS root, Database (view only) and Bank.
                ("6c7c-several-selected", {
                    model.selectedItemIDs = Set(model.items.prefix(3).map(\.id))
                }),
                // Sharing them, with Mo, the first to pick: AWS root stays, as he has it
                // already, and Database, which Olivia can only view; then Bank shared.
                ("6c7c2-share-several", { model.sheet = .shareLogins(model.selectedItems) }),
                ("6c7c3-sharing-several", { model.showDemoProgress(.init(done: 1, total: 1)) }),
                ("6c7c4-share-closed", {
                    model.sheet = nil
                    model.showDemoProgress(nil)
                }),
                ("6c7d-delete-several", { model.sheet = .deleteLogins(model.selectedItems) }),
                // Deleting them, part way.
                ("6c7e-deleting-several", {
                    model.showDemoProgress(.init(done: 1, total: 2))
                }),
                ("6c8-closed", {
                    model.sheet = nil
                    model.showDemoProgress(nil)
                    model.selectedItemID = model.items[2].id
                }),
                // Roles: sharing AWS root (Olivia manages it), Production's members, a
                // login Olivia may only view, and Mo's login she may edit but not share.
                ("6c9-share-aws", { model.sheet = .shareLogin(model.items[0]) }),
                ("6c10-closed", { model.sheet = nil }),
                ("6c11-folder-access", { model.sheet = .manageFolder("Production") }),
                ("6c12-closed", { model.sheet = nil }),
                ("6c13-view-only-login", { model.selectedItemID = model.items[1].id }),
                ("6c14-access-shared", { model.sheet = .shareLogin(model.items[3]) }),
                ("6c15-closed", { model.sheet = nil }),
                // Added in place: at the top of the list, its page ready to fill in; from a
                // folder, in it; Cancel drops it and the login selected before comes back.
                ("6d-new-login", { model.startNewLogin(in: nil) }),
                ("6d1-new-login-in-production", { model.startNewLogin(in: "Production") }),
                ("6d2-new-login-cancelled", { model.stopEditing() }),
                // Duplicate: AWS root's copy, in Production with it, then straight after it
                // the view-only login's, which goes in no folder, starting afresh.
                ("6d3-duplicate", { model.duplicate(model.items[0]) }),
                ("6d4-duplicate-view-only", {
                    model.stopEditing()
                    model.duplicate(model.items[1])
                }),
                ("6d5-duplicate-cancelled", { model.stopEditing() }),
                ("6e-shared-with-me", {
                    model.section = .sharedWithMe
                    model.selectedItemID = model.items[3].id
                }),
                // Bank, Olivia's own, in no folder; Production collapsed.
                ("6e-a-no-folder", {
                    model.section = .noFolder
                    model.selectedItemID = model.items[2].id
                    model.setFolder("Production", expanded: false)
                }),
                ("6e-b-folder-open", { model.setFolder("Production", expanded: true) }),
                // Groups: Olivia manages Engineering and is in it; On-call she can manage as
                // the owner but isn't in. Bank is shared with On-call.
                // No group chosen yet: the group buttons stay, greyed out.
                ("6e0-groups-none-selected", {
                    model.section = .groups
                    model.selectedGroupID = nil
                }),
                ("6e1-groups", {
                    model.section = .groups
                    model.selectedGroupID = model.groups.first?.id
                }),
                ("6e2-group-not-in", { model.selectedGroupID = model.groups.last?.id }),
                ("6e3-new-group", { model.sheet = .newGroup }),
                ("6e4-closed", { model.sheet = nil }),
                ("6e5-share-with-group", { model.sheet = .shareWithGroup(model.groups[0]) }),
                ("6e6-closed", { model.sheet = nil }),
                ("6e7-bank-shared-with-group", {
                    model.section = .allLogins
                    model.selectedItemID = model.items[2].id
                    model.sheet = .shareLogin(model.items[2])
                }),
                ("6e8-closed", { model.sheet = nil }),
                ("6e10-recently-deleted", {
                    model.section = .recentlyDeleted
                    model.selectedDeletedID = model.recentlyDeleted.first?.id
                }),
                ("6e10b-recently-deleted-none-selected", { model.selectedDeletedID = nil }),
                // Several selected: Recover and Delete for them all.
                ("6e10b2-recently-deleted-several", {
                    model.selectedDeletedIDs = Set(model.recentlyDeleted.prefix(2).map(\.id))
                }),
                ("6e10b3-recovering", {
                    model.showDemoProgress(.init(done: 1, total: 2))
                    model.sheet = .recoveringDeleted
                }),
                ("6e10b4-closed", {
                    model.sheet = nil
                    model.showDemoProgress(nil)
                    model.selectedDeletedID = nil
                }),
                // Delete All, part way.
                ("6e10c-deleting-all", {
                    model.showDemoProgress(.init(done: 37, total: 200))
                    model.sheet = .purgingDeleted
                }),
                ("6e10d-closed", {
                    model.sheet = nil
                    model.showDemoProgress(nil)
                }),
                ("6e11-new-folder-inside", { model.sheet = .newFolder(inside: "Production") }),
                ("6e12-subfolder", {
                    model.sheet = nil
                    model.section = .folder("Production / Databases")
                }),
                ("6e12b-help-recover", {
                    if let user = model.users.first(where: { !$0.isOwner && $0.approved }) {
                        model.sheet = .helpRecover(user)
                    }
                }),
                ("6e12c-approve", {
                    if let user = model.users.first(where: { !$0.approved && !$0.removed }) {
                        model.sheet = .approve(user)
                    }
                }),
                ("6e12d-invite", { model.sheet = .invite }),
                ("6e12e-fingerprint", { model.sheet = .fingerprint }),
                ("6e12e2-joined", { model.sheet = .joined }),
                ("6e12f-remove-user", {
                    if let user = model.users.first(where: { !$0.isOwner && $0.approved && !$0.removed }) {
                        model.sheet = .removeUser(user)
                    }
                }),
                ("6e13-rename-folder", { model.sheet = .renameFolder("Production") }),
                ("6e14-delete-folder", { model.sheet = .deleteFolders(["Production"]) }),
                ("6e14a-closed", { model.sheet = nil }),
                ("6e14b-delete-folder-with-inside", {
                    model.demoDeletesInside = true
                    model.sheet = .deleteFolders(["Production"])
                }),
                // Deleting them, part way.
                ("6e14c-deleting-folders", {
                    model.showDemoProgress(.init(done: 18, total: 36))
                }),
                ("6e15-closed", {
                    model.sheet = nil
                    model.demoDeletesInside = false
                    model.showDemoProgress(nil)
                }),
                // Two folders selected together: their logins, and deleting both.
                ("6e15a-two-folders", {
                    model.selectInSidebar([.folder("Production / Databases"), .folder("Staging")])
                }),
                ("6e15b-delete-two-folders", {
                    model.sheet = .deleteFolders(model.selectedFolders)
                }),
                ("6e15b2-closed", { model.sheet = nil }),
                ("6e15c-delete-two-with-inside", {
                    model.sheet = .deleteFolders(["Production", "Staging"])
                }),
                ("6e15d-closed", {
                    model.sheet = nil
                    model.section = .allLogins
                }),
                // Clients only holds Clients / Acme, as older imports left: it opens all the
                // same, and New Login or New Folder Inside makes it a folder.
                ("6e15e-level", {
                    model.showDemoLevel(true)
                    model.section = .folder("Clients")
                }),
                ("6e15f-level-new-login", { model.startNewLogin(in: "Clients") }),
                ("6e15g-closed", { model.stopEditing() }),
                ("6e15h-level-new-folder", { model.sheet = .newFolder(inside: "Clients") }),
                ("6e15i-closed", {
                    model.sheet = nil
                    model.section = .allLogins
                    model.showDemoLevel(false)
                }),
                // More folders than fit: they scroll above the line over you, Sync and Lock,
                // never under them.
                ("6e15j-many-folders", { model.showDemoManyFolders(true) }),
                ("6e15k-few-folders-again", { model.showDemoManyFolders(false) }),
                ("6e9-to-change", {
                    model.section = .toChange
                    model.selectedItemID = model.items[0].id
                }),
                ("6e9a-to-change-none-selected", { model.selectedItemID = nil }),
                ("6e9b-password-health", {
                    model.section = .health
                    model.selectedItemID = model.items[0].id
                }),
                // AWS root's card links to Bank, which has the same password: following it
                // shows Bank, here in the same list.
                ("6e9b2-followed-to-bank", { model.showLogin(model.items[2].id) }),
                // Database isn't in Password Health, and nothing was selected there: opening it
                // leaves nothing selected.
                ("6e9c-database-selected", {
                    model.selectedItemID = nil
                    model.section = .allLogins
                    model.selectedItemID = model.items[1].id
                }),
                ("6e9d-health-without-database", { model.section = .health }),
                // Before anything is typed: Bank and AWS root copied lately, under Recent,
                // then the rest; Return would copy Bank's password again.
                ("6f0-quick-search-recent", {
                    model.showDemoRecent([model.items[2].id, model.items[0].id])
                    QuickSearch.shared?.show()
                }),
                ("6f0b-quick-search-recent-closed", {
                    QuickSearch.shared?.close()
                    model.showDemoRecent([])
                }),
                // Letters spread out, as MailMate's mailbox search takes them: "dmrg" finds
                // Domain registrar, the letters it matched in bold.
                ("6f1-quick-search-fuzzy", {
                    QuickSearch.shared?.close()
                    QuickSearch.shared?.show(query: "dmrg")
                }),
                ("6f-quick-search", { QuickSearch.shared?.show(query: "a") }),
                // The down arrow, as the keyboard sends it: the second match is picked.
                ("6f2-quick-search-down", { pressKey(keyCode: 125) }),
                // A login with a URL: the line under it says ⇧⌘Return copies it, which
                // copies Bank's and closes quick search, as the window then says.
                ("6f3-quick-search-url", {
                    QuickSearch.shared?.close()
                    QuickSearch.shared?.show(query: "bank")
                }),
                ("6f4-quick-search-url-copied", { pressKey(keyCode: 36, modifiers: [.command, .shift]) }),
                ("6g-quick-search-closed", { QuickSearch.shared?.close() }),
                // Locked, on a Mac that unlocks with a Keystead password: its field is in quick
                // search, as in the menu bar panel, Touch ID under it, rather than a dialog that
                // brings Keystead and its window to the front.
                // Locked, on a Mac that unlocks with Touch ID or the Mac's password: the menu bar
                // panel's button, which macOS asks over.
                ("6h0-quick-search-locked-mac-password", {
                    model.showDemoUnlockSetting(.macPassword)
                    model.showDemoLocked()
                    QuickSearch.shared?.show()
                }),
                ("6h-quick-search-locked", {
                    QuickSearch.shared?.close()
                    model.showDemoUnlockSetting(.keysteadPassword(touchID: true))
                    QuickSearch.shared?.show()
                }),
                // Return unlocks with what's typed, and quick search stays, with the logins.
                ("6h2-quick-search-unlocked-here", {
                    QuickSearch.shared?.typeDemoPassword("demo")
                    pressKey(keyCode: 36)
                }),
                ("6h3-quick-search-closed-again", {
                    QuickSearch.shared?.close()
                    model.showDemoUnlockSetting(.macPassword)
                }),
                ("7-notices", { model.showDemoNotices() }),
                ("w1-welcome", { model.showDemoWelcome(.start) }),
                // The pointer over a row in the middle, then the first.
                ("w1a-hover-middle", { model.demoHoveredChoice = "Set up a new team" }),
                ("w1b-hover-first", { model.demoHoveredChoice = "Join a team" }),
                ("w1c-no-hover", { model.demoHoveredChoice = nil }),
                ("w2-join", { model.welcomePage = .join }),
                // Then how this Mac unlocks, as every setup page asks next: the Mac password,
                // or a Keystead password.
                ("w2b-unlock", { model.welcomePage = .unlock(.join) }),
                ("w2c-unlock-keystead-password", { model.demoUnlocksWithPassword = true }),
                ("w2d-unlock-mac-password", { model.demoUnlocksWithPassword = false }),
                ("w3-set-up", { model.welcomePage = .setUp }),
                ("w4-add-this-mac", { model.welcomePage = .addThisMac }),
                ("w5-recover", { model.welcomePage = .recover }),

                ("w6-recover-with-help", { model.welcomePage = .recoverWithHelp }),
                ("w7-adding-this-mac", { model.showDemoJoining() }),
                ("w8-waiting-for-owner", { model.showDemoWaitingForOwner() }),
                ("w9-locked", { model.showDemoPhase(.locked) }),
                ("w9b-locked-to-sign-in", { model.showDemoLockedToSignIn() }),
                // Unlocking with a Keystead password: Touch ID too, then the password alone.
                ("w9c-locked-keystead-password", {
                    model.showDemoUnlockSetting(.keysteadPassword(touchID: true))
                    model.showDemoPhase(.locked)
                }),
                ("w9d-locked-password-only", {
                    model.showDemoUnlockSetting(.keysteadPassword(touchID: false))
                }),
                // The password being checked: a spinner where the arrow was.
                ("w9d2-checking-password", { model.showDemoCheckingPassword(true) }),
                ("w9d3-checked", { model.showDemoCheckingPassword(false) }),
                ("w9e-mac-password-again", { model.showDemoUnlockSetting(.macPassword) }),
                ("w10-working", { model.showDemoPhase(.working("Unlocking…")) }),
                ("w11-back", { model.showDemoPhase(.unlocked) }),
                // ⌘F in a folder, then what's typed searches All Logins; a row picked while
                // searching keeps the search there, even typed again, until it's cancelled.
                ("s1-production", {
                    model.selectInSidebar([.folder("Production")])
                    model.selectInList([model.items[0].id])
                }),
                ("s2-command-f", { ToolbarSearch.begin() }),
                ("s3-typed-all-logins", { typeInSearch("a") }),
                ("s4-typed-more", { typeInSearch("w") }),
                ("s5-production-picked", { clickInSidebar(.folder("Production"), model) }),
                ("s6-typed-again-stays", {
                    ToolbarSearch.begin()
                    searchEditor()?.deleteBackward(nil)
                    typeInSearch("s")
                }),
                ("s7-cancelled", { pressEscape() }),
                // Started in Production again: cancelled, back there with AWS root, though
                // Bank was picked from the results.
                ("s8-searched-again", {
                    ToolbarSearch.begin()
                    typeInSearch("a")
                }),
                ("s8a-bank-picked", { model.selectInList([model.items[2].id]) }),
                ("s9-cancelled-back", { pressEscape() }),
                // Typed, then cleared and clicked away from.
                ("s10-searched", {
                    ToolbarSearch.begin()
                    typeInSearch("a")
                }),
                ("s10a-cleared", { searchEditor()?.deleteBackward(nil) }),
                ("s10b-list-clicked", { _ = mainWindow()?.makeFirstResponder(middleTable(in: mainWindow())) }),
                ("s11-cancelled", {
                    ToolbarSearch.begin()
                    pressEscape()
                }),
                // Escape cancels a search with the focus in the list or the sidebar too, and
                // in People's list; not while a login is edited, whose Cancel it is.
                ("s12-searched", {
                    ToolbarSearch.begin()
                    typeInSearch("a")
                }),
                ("s12a-list-focused", { _ = mainWindow()?.makeFirstResponder(middleTable(in: mainWindow())) }),
                ("s12b-escape-in-list", { pressEscapeInApp() }),
                ("s13-searched", {
                    ToolbarSearch.begin()
                    typeInSearch("a")
                }),
                ("s13a-sidebar-focused", { _ = mainWindow()?.makeFirstResponder(sidebarTable()) }),
                ("s13b-escape-in-sidebar", { pressEscapeInApp() }),
                ("s14-people", { model.selectInSidebar([.people]) }),
                ("s14-people-searched", {
                    ToolbarSearch.begin()
                    typeInSearch("o")
                }),
                ("s14a-list-focused", { _ = mainWindow()?.makeFirstResponder(middleTable(in: mainWindow())) }),
                ("s14b-escape-in-list", { pressEscapeInApp() }),
                ("s15-editing", {
                    model.selectInSidebar([.allLogins])
                    model.selectInList([model.items[2].id])
                    model.startEditing(model.items[2])
                }),
                ("s15-editing-searched", {
                    ToolbarSearch.begin()
                    typeInSearch("b")
                }),
                ("s15a-list-focused", { _ = mainWindow()?.makeFirstResponder(middleTable(in: mainWindow())) }),
                ("s15b-escape-left-to-editor", { pressEscapeInApp() }),
                ("s15c-done", {
                    model.stopEditing()
                    ToolbarSearch.begin()
                    pressEscape()
                }),
                // In the list, as in quick search: Return copies AWS root's password, ⇧↩ its
                // username, ⌥↩ its one-time code, each saying so in place of the last; not
                // with the focus in the sidebar. Copies go to the snapshots' own clipboard.
                ("c1-aws-root", {
                    model.selectInSidebar([.allLogins])
                    model.selectInList([model.items[0].id])
                    _ = mainWindow()?.makeFirstResponder(middleTable(in: mainWindow()))
                }),
                ("c2-return", { pressReturn(in: middleTable(in: mainWindow())) }),
                ("c3-shift-return", { pressReturnThroughApp([.shift]) }),
                ("c4-option-return", { pressReturnThroughApp([.option]) }),
                ("c5-shift-return-in-sidebar", {
                    _ = mainWindow()?.makeFirstResponder(sidebarTable())
                    pressReturnThroughApp([.shift])
                }),
                // A username's notice goes after 5 seconds; it isn't cleared, so nothing to wait for.
                ("c6-username-again", {
                    _ = mainWindow()?.makeFirstResponder(middleTable(in: mainWindow()))
                    pressReturnThroughApp([.shift])
                }),
                ("c7-waiting", {}),
                ("c8-waiting", {}),
                ("c9-username-notice-gone", {}),
                // Logins dropped on folders in the sidebar, as AppKit hands a drag over. AWS
                // root from Production, which Mo and Engineering are in, onto Databases, which
                // only Olivia is: asked first, then moved; not onto the folder it's in. Bank,
                // in no folder, onto Databases: moved unasked, as nobody else gains it. AWS
                // root onto Production: asked, then Cancel. Both onto No Folder: unasked. The
                // view-only Staging takes none.
                ("d0-aws-root", {
                    model.selectInSidebar([.allLogins])
                    model.selectInList([model.items[0].id])
                }),
                ("d1-over-databases", { drag([model.items[0].id], over: .databases, model) }),
                ("d2-dropped-on-databases", { drag([model.items[0].id], over: .databases, model, drop: true) }),
                ("d3-moved", { pressInSheet("Move") }),
                ("d4-onto-its-own-folder", { drag([model.items[0].id], over: .databases, model, drop: true) }),
                // The server takes 2.5 seconds over each move here: in All Logins, Bank shows
                // in Databases at once, with a spinner until the server has it there.
                ("d5-bank-onto-databases", {
                    model.demoMoveDelay = .milliseconds(2500)
                    drag([model.items[2].id], over: .databases, model, drop: true)
                }),
                ("d5a-bank-moved", {}),
                ("d6-aws-root-onto-production", { drag([model.items[0].id], over: .production, model, drop: true) }),
                ("d7-cancelled", { pressInSheet("Cancel") }),
                // Shown in Databases, both leave its list at once.
                ("d8-databases", { model.selectInSidebar([.folder("Production / Databases")]) }),
                ("d9-both-onto-no-folder", {
                    drag([model.items[0].id, model.items[2].id], over: .noFolder, model, drop: true)
                }),
                ("d9a-both-moved", { model.demoMoveDelay = .zero }),
                // Opening Password Health while a check takes 2.5 seconds: AWS root, left
                // selected there, comes back at once, not Domain registrar (which isn't in it)
                // staying until the check ends.
                ("h0-health-aws-root", {
                    model.selectInSidebar([.health])
                    model.selectInList([model.items[0].id])
                }),
                ("h0a-all-logins", { model.selectInSidebar([.allLogins]) }),
                ("h0a2-domain-registrar", {
                    model.demoHealthDelay = .milliseconds(2500)
                    model.selectInList([model.items[3].id])
                }),
                ("h0b-health-while-checking", { model.selectInSidebar([.health]) }),
                ("h0c-checked", { model.demoHealthDelay = .zero }),
                // AWS root's password kept, off To Change: its card says only what Password
                // Health found, with Change Password alone.
                ("h1-aws-root-kept", {
                    model.selectInSidebar([.allLogins])
                    model.selectInList([model.items[0].id])
                    Task { try? await model.dismissToChange(of: model.items[0]) }
                }),
                // Domain registrar calls its password a passcode: its page, its Login menu item
                // and its editor's label menu say so.
                ("p1-passcode", {
                    model.selectInSidebar([.allLogins])
                    model.selectInList([model.items[3].id])
                }),
                ("p2-passcode-editing", { model.startEditing(model.items[3]) }),
                ("p3-passcode-closed", { model.stopEditing() }),
                // Bank's PIN-style password can only be weak: still on To Change, its card has
                // Keep It and Ignore under Change Password.
                ("i1-bank-in-health", {
                    model.selectInSidebar([.health])
                    model.selectInList([model.items[2].id])
                }),
                // Ignored: it leaves the list and the count for the folded Ignored heading,
                // and its page says what's ignored, with Stop Ignoring.
                ("i2-bank-ignored", { Task { try? await model.ignoreHealth(of: model.items[2]) } }),
                ("i3-ignored-unfolded", { model.showsIgnoredHealth = true }),
                // On a server before 0.24.0, the note says it's only on this Mac.
                ("i4-only-here", {
                    model.demoSettingsOnlyHere = true
                    Task {
                        try? await model.stopIgnoringHealth(of: model.items[2])
                        try? await model.ignoreHealth(of: model.items[2])
                    }
                }),
                // Back in the list, with its card.
                ("i5-stopped-ignoring", {
                    model.demoSettingsOnlyHere = false
                    model.showsIgnoredHealth = false
                    Task { try? await model.stopIgnoringHealth(of: model.items[2]) }
                }),
                // Last, as it adds a login: named, then Return saves it, shown and selected.
                ("x1-new-login-named", {
                    model.section = .allLogins
                    model.startNewLogin(in: nil)
                    Task {
                        try? await Task.sleep(for: .seconds(0.5))
                        typeInNameField("GitHub")
                    }
                }),
                ("x2-new-login-saved", { pressReturn() }),
                // Folders dragged in the sidebar, as AppKit hands a drag over. Databases, yours
                // alone, over the Folders heading, then dropped there: out to the top, unasked;
                // then back into Production. Production doesn't go into Databases, inside it.
                // Production, shared with Mo and Engineering, onto Staging, which you only
                // view: asked first, then Cancel; again, then Move, and Staging opens to show
                // it. Then out onto the heading, asked again.
                ("df0-all-logins", { model.selectInSidebar([.allLogins]) }),
                ("df1-databases-over-heading", { dragFolder("Production / Databases", over: .heading, model) }),
                ("df2-databases-out", { dragFolder("Production / Databases", over: .heading, model, drop: true) }),
                ("df3-databases-back", { dragFolder("Databases", over: .production, model, drop: true) }),
                ("df4-production-not-into-databases", {
                    dragFolder("Production", over: .databases, model, drop: true)
                }),
                ("df5-production-onto-staging", { dragFolder("Production", over: .folder("Staging"), model, drop: true) }),
                ("df6-cancelled", { pressInSheet("Cancel") }),
                ("df7-asked-again", { dragFolder("Production", over: .folder("Staging"), model, drop: true) }),
                ("df8-moved", { pressInSheet("Move") }),
                ("df9-out-again", { dragFolder("Staging / Production", over: .heading, model, drop: true) }),
                ("dfa-moved-out", { pressInSheet("Move") }),
                // Closed, Production opens under a drag held over it.
                ("dfb-production-closed", { model.setFolder("Production", expanded: false) }),
                ("dfc-held-over-production", { dragFolder("Staging", over: .production, model) }),
            ]
        }
        // Its own list: one literal with all of them is more than the type checker takes.
        let moveSteps: [(String, () -> Void)] = [
            // Move To, as MailMate files a message: the panel over the window lists where
            // Bank can go; "pd" picks Production / Databases by its words' first letters,
            // and Return moves it there, unasked, as nobody but Olivia has either. "nf"
            // brings it back to No Folder.
            ("m1-move-panel", {
                model.selectInSidebar([.allLogins])
                model.selectInList([model.items[2].id])
                model.askWhereToMove([model.items[2]])
            }),
            ("m2-move-typed", { MovePanel.current?.state.query = "pd" }),
            ("m3-moved", { MovePanel.current?.activate() }),
            ("m4-move-back", {
                model.askWhereToMove([model.items[2]])
                Task {
                    try? await Task.sleep(for: .seconds(0.5))
                    MovePanel.current?.state.query = "nf"
                }
            }),
            ("m5-moved-back", { MovePanel.current?.activate() }),
            // Several at once: AWS root and Bank, from the right-click menu's Move To.
            ("m6-move-several", {
                model.selectInList([model.items[0].id, model.items[2].id])
                model.askWhereToMove([model.items[0], model.items[2]])
            }),
            ("m7-closed", { MovePanel.current?.close() }),
        ]
        // A login's tile: editing Bank, its colour and icon picker open from the tile.
        let tileSteps: [(String, () -> Void)] = [
            ("t1-tile-picker", {
                model.selectInSidebar([.allLogins])
                model.selectInList([model.items[2].id])
                model.demoShowsTilePicker = true
                model.startEditing(model.items[2])
            }),
            // Use Website Icon: fetched (made up, in the demo), on the tile at once.
            ("t1b-website-icon", { model.demoUsesWebsiteIcon = true }),
            // A picture of your own, pasted on the square: on the tile at once.
            ("t1c-picture-pasted", { model.demoPastesPicture = true }),
            ("t2-tile-picker-closed", {
                model.stopEditing()
                model.demoShowsTilePicker = false
                model.demoUsesWebsiteIcon = false
                model.demoPastesPicture = false
            }),
            // Once saved, the list shows the website icon too, as the login's page does.
            ("t3-website-icon-in-list", { model.showDemoWebsiteIcon(true, on: model.items[2].id) }),
            ("t4-website-icon-gone", { model.showDemoWebsiteIcon(false, on: model.items[2].id) }),
        ]
        // Several logins' icons at once, from the Icon menu or the pane: AWS root's site has
        // no icon in the demo, so the note names it. Then reset, and the demo as it was.
        var itemsBefore: [ItemSummary] = []
        let iconSteps: [(String, () -> Void)] = [
            ("ic1-several-selected", {
                itemsBefore = model.items
                model.selectInSidebar([.allLogins])
                model.selectInList(Set(model.items.map(\.id)))
            }),
            ("ic2-getting-icons", {
                model.demoIconDelay = .milliseconds(800)
                model.useWebsiteIcons(model.items)
            }),
            ("ic3-got-icons", {}),
            ("ic4-resetting-icons", {
                model.dismissMessage()
                model.resetIcons(model.items)
            }),
            ("ic5-reset", {}),
            // A picture dragged over the pane, then one pasted on all those you can change,
            // from the snapshots' own clipboard.
            ("ic5b-drop-target", { model.demoShowsDropTarget = true }),
            ("ic5c-pasting-picture", {
                model.demoShowsDropTarget = false
                AppModel.pasteboard.clearContents()
                if let picture = NSImage(data: AppModel.demoPicture) {
                    AppModel.pasteboard.writeObjects([picture])
                }
                model.pasteImage(on: model.items)
            }),
            ("ic5d-picture-pasted", {}),
            ("ic6-as-before", {
                model.showDemoItems(itemsBefore)
                model.demoIconDelay = .milliseconds(300)
            }),
        ]
        // Your picture: its popover from the sidebar, a picture set there (made up, as Use
        // My Mac's Picture would), everyone's in People (Mo has one), and yours on the lock
        // screen. Then taken away again.
        let pictureSteps: [(String, () -> Void)] = [
            ("av1-picture-popover", {
                model.selectInSidebar([.allLogins])
                model.demoShowsPicturePopover = true
            }),
            ("av2-picture-set", { model.demoSetsPicture = true }),
            ("av3-people-pictures", {
                model.demoShowsPicturePopover = false
                model.demoSetsPicture = false
                model.selectInSidebar([.people])
            }),
            ("av4-locked-with-picture", {
                model.showDemoUnlockSetting(.macPassword)
                model.showDemoPhase(.locked)
            }),
            ("av5-back", {
                model.showDemoPhase(.unlocked)
                model.showDemoAvatar(nil)
                model.selectInSidebar([.allLogins])
            }),
        ]
        // Logins that sign in without a password: Design tool with Google, through the Ops
        // Google account login; Issue tracker, whose mailbox login isn't shared with Olivia;
        // the Google login, with what signs in with it; its link back to Design tool; Design
        // tool edited. Then the demo as it was.
        var itemsBeforeSignIn: [ItemSummary] = []
        func signInLogin(_ name: String) -> ItemSummary {
            AppModel.demoSignInLogins.first { $0.name == name }!
        }
        let signInSteps: [(String, () -> Void)] = [
            ("si1-sign-in-with-google", {
                itemsBeforeSignIn = model.items
                model.showDemoItems(model.items + AppModel.demoSignInLogins)
                model.selectInSidebar([.allLogins])
                model.selectInList([signInLogin("Design tool").id])
            }),
            ("si2-mailbox-not-shared", { model.selectInList([signInLogin("Issue tracker").id]) }),
            ("si3-used-to-sign-in-to", { model.selectInList([signInLogin("Ops Google account").id]) }),
            ("si4-followed-to-design-tool", { model.showLogin(signInLogin("Design tool").id) }),
            ("si5-editing-sign-in", { model.startEditing(signInLogin("Design tool")) }),
            // A code or link by email, its mailbox in the short pop-up; then Choose Another
            // Login…, searched.
            ("si5b-editing-code-or-link", {
                model.stopEditing()
                model.selectInList([signInLogin("Team chat").id])
                model.startEditing(signInLogin("Team chat"))
            }),
            ("si5c-choose-another-login", { model.demoShowsLoginChooser = true }),
            // No mailbox linked: its page without the row, then editing it, None beside its
            // arrows, as the other pop-ups show theirs.
            ("si5d-no-mailbox", {
                model.demoShowsLoginChooser = false
                model.stopEditing()
                var chat = signInLogin("Team chat")
                chat.signInLogin = ""
                model.showDemoItems(model.items.map { $0.id == chat.id ? chat : $0 })
            }),
            ("si5e-editing-no-mailbox", {
                if let chat = model.items.first(where: { $0.name == "Team chat" }) { model.startEditing(chat) }
            }),
            ("si6-as-before", {
                model.demoShowsLoginChooser = false
                model.stopEditing()
                model.showDemoItems(itemsBeforeSignIn)
            }),
        ]
        // The main window's search, as quick search finds logins: letters in order ("dreg"
        // for Domain registrar), words in any order across name and username, the best
        // first. Then cancelled.
        let searchSteps: [(String, () -> Void)] = [
            ("ms0-search-begun", {
                model.selectInSidebar([.allLogins])
                ToolbarSearch.begin()
            }),
            ("ms1-search-letters-in-order", { typeInSearch("dreg") }),
            ("ms2-search-words-any-order", { retypeSearch("olivia bank") }),
            ("ms3-search-best-first", { retypeSearch("data") }),
            ("ms4-cancelled", { pressEscape() }),
        ]
        // Custom fields: AWS root's Account ID shown on its page, copied without clearing, and
        // its lock open while editing, beside the hidden ones' locks.
        let fieldSteps: [(String, () -> Void)] = [
            ("cf1-field-shown", {
                model.selectInSidebar([.allLogins])
                model.selectInList([model.items[0].id])
            }),
            ("cf2-field-copied", { Task { await model.copyField("Account ID", of: model.items[0]) } }),
            ("cf3-editing-fields", { model.startEditing(model.items[0]) }),
            // Add Field clicked, as the pointer does: the new row's name takes the typing.
            ("cf3b-field-added", {
                if let window = mainWindow() {
                    FileHandle.standardError.write(Data("Add Field: \(clickAddField(in: window))\n".utf8))
                }
            }),
            // A field with a long name, shown and hidden: each value stays on the name's line.
            ("cf5-long-names", {
                model.stopEditing()
                var aws = model.items[0]
                aws.fields = ["Account ID", "Recovery phone number on file with AWS support", "Root MFA serial",
                              "Backup codes printed for the office safe in March"]
                aws.shownFields = [
                    LoginField(name: "Account ID", value: "1234-5678-9012", hidden: false),
                    LoginField(
                        name: "Recovery phone number on file with AWS support",
                        value: "+1 555 0134, ext. 2201 (the security team)", hidden: false),
                ]
                model.showDemoItems([aws] + model.items.dropFirst())
                model.selectInList([aws.id])
            }),
            ("cf6-long-names-editing", { model.startEditing(model.items[0]) }),
            // Moved: the first field down one with ⌥⌘↓ in its name, then the first dragged
            // by its handle to the last row, as the pointer does.
            ("cf7-moved-down-by-keys", {
                guard let window = mainWindow(), let first = fieldNames(in: window).first else { return }
                window.makeFirstResponder(first)
                postKey(125, NSDownArrowFunctionKey, modifiers: [.option, .command])
            }),
            // Dragged by its handle with the mouse: the first field lifted and held over the
            // third, the others slid out of its way; then let go at the end.
            // In front, as a person drags in the window they're using.
            ("cf7b-in-front", {
                NSApp.activate(ignoringOtherApps: true)
                mainWindow()?.makeKeyAndOrderFront(nil)
            }),
            ("cf8-lifted", {
                guard let window = mainWindow(), let first = fieldNames(in: window).first else { return }
                let name = first.convert(first.bounds, to: nil)
                let start = NSPoint(x: name.minX - 16, y: name.midY)
                FileHandle.standardError.write(Data("drag starts in front: \(window.isKeyWindow)\n".utf8))
                dragState = (window, start, start)
                postMouse(.leftMouseDown, at: start, in: window)
                moveMouse(by: -90, in: window)
            }),
            ("cf8b-dropped", {
                guard let window = mainWindow() else { return }
                moveMouse(by: -200, in: window)
                postMouse(.leftMouseUp, at: dragState?.at ?? .zero, in: window)
                dragState = nil
            }),
            ("cf4-as-before", { model.stopEditing() }),
        ]
        // Archive: empty at first; archiving AWS root asks why; then three archived logins,
        // Old CRM's page with why and Unarchive. Then the demo as it was.
        // Related logins: Bank goes with the VoIP line its codes are texted to; the VoIP line
        // lists Bank and AWS root, which link to it; editing Bank, its row and Add Related
        // Login…'s list, without the logins already related; then as before.
        var itemsBeforeRelated: [ItemSummary] = []
        var heightBeforeRelated: CGFloat = 0
        let relatedSteps: [(String, () -> Void)] = [
            ("rl1-bank-related", {
                // In front, so the toolbar draws Back and Forward greyed out or not as they are.
                NSApp.activate(ignoringOtherApps: true)
                mainWindow()?.makeKeyAndOrderFront(nil)
                itemsBeforeRelated = model.items
                // Taller, so the sections under the description show.
                if let window = mainWindow() {
                    heightBeforeRelated = window.frame.height
                    var frame = window.frame
                    frame.origin.y -= 440
                    frame.size.height += 440
                    window.setFrame(frame, display: true)
                }
                model.showDemoItems(AppModel.demoWithRelated(model.items))
                model.selectInSidebar([.allLogins])
                if let bank = model.items.first(where: { $0.name == "Bank" }) { model.selectInList([bank.id]) }
            }),
            ("rl2-voip-linked-from", { model.selectInList([AppModel.demoVoipLogin.id]) }),
            ("rl3-editing-bank", {
                if let bank = model.items.first(where: { $0.name == "Bank" }) {
                    model.selectInList([bank.id])
                    model.startEditing(bank)
                }
            }),
            ("rl4-choosing-related", { model.demoShowsRelatedChooser = true }),
            // Its search as quick search's: each word's letters in order, words in any order
            // across name and username, the best match picked as it's typed; with more logins
            // than it shows, the arrows keep the one picked in view; Return chooses.
            ("rl4d-chooser-letters-in-order", { typeInSheet("dreg") }),
            ("rl4e-chooser-two-words", {
                typeInSheet("")
                typeInSheet("registrar ops")
            }),
            ("rl4f-chooser-arrowed-down", {
                typeInSheet("")
                model.showDemoItems(model.items + AppModel.demoSignInLogins)
                model.showDemoAgency(true)
                for _ in 0..<10 { postKey(125, NSDownArrowFunctionKey) }
            }),
            ("rl4g-chooser-typed-then-return", {
                typeInSheet("aws")
                postKey(36, 0x0D)
            }),
            // As someone does it: AWS root saved related to Domain registrar, then its row
            // clicked: Domain registrar's page lists AWS root.
            ("rl4b-saved-and-followed", {
                // The row just added from the list has the keyboard, for its label.
                let typing = (mainWindow()?.firstResponder as? NSTextView)?.delegate as? NSTextField
                FileHandle.standardError.write(Data(
                    "after choosing: typing in \(typing?.placeholderString ?? "nothing") holding \"\(typing?.stringValue ?? "")\"\n".utf8))
                model.demoShowsRelatedChooser = false
                model.stopEditing()
                guard let aws = model.items.first(where: { $0.name == "AWS root" }),
                    let registrar = model.items.first(where: { $0.name == "Domain registrar" })
                else { return }
                let fields = LoginFields(
                    name: aws.name, username: aws.username, url: aws.url, password: "", notes: "",
                    oneTimeCode: "",
                    fields: aws.fields.map { name in
                        aws.shownFields.first { $0.name == name }
                            ?? LoginField(name: name, value: AppModel.demoFieldValue(name))
                    },
                    description: aws.description, passwordLabel: "",
                    tileColor: aws.tileColor, tileIcon: aws.tileIcon, tileImage: nil, signIn: "",
                    signInLogin: "",
                    related: aws.related + [RelatedLogin(login: registrar.id, label: "Billing")])
                Task { @MainActor in
                    _ = try? await model.update(aws, fields)
                    model.showLogin(registrar.id)
                }
            }),
            // From archived Old CRM, in Archive, to the VoIP line it links to: shown in its
            // folder, Production, not All Logins.
            ("rl4c-old-crm-in-archive", {
                model.selectInSidebar([.archive])
                model.selectInList([AppModel.demoArchivedLogins[1].id])
            }),
            ("rl4c2-followed-to-its-folder", { model.showLogin(AppModel.demoVoipLogin.id) }),
            // Back to Old CRM, in Archive where it was shown, then Forward to the VoIP line in
            // Production again.
            ("rl4h-back-to-old-crm", { model.goBack() }),
            ("rl4i-forward-to-voip", {
                FileHandle.standardError.write(Data(
                    "back went to \(model.selectedItem?.name ?? "none") in \(String(describing: model.section))\n".utf8))
                model.goForward()
            }),
            // The mouse's back button, then its forward one, as the arrows.
            ("rl4i2-mouse-back", {
                FileHandle.standardError.write(Data(
                    "forward went to \(model.selectedItem?.name ?? "none") in \(String(describing: model.section))\n".utf8))
                if let window = mainWindow() { postSideButton(3, in: window) }
            }),
            ("rl4i3-mouse-forward", {
                FileHandle.standardError.write(Data(
                    "mouse back went to \(model.selectedItem?.name ?? "none") in \(String(describing: model.section))\n".utf8))
                if let window = mainWindow() { postSideButton(4, in: window) }
            }),
            // With the sidebar hidden, Back and Forward stay, beside its button.
            ("rl4j-sidebar-hidden", {
                FileHandle.standardError.write(Data(
                    "mouse forward went to \(model.selectedItem?.name ?? "none") in \(String(describing: model.section))\n".utf8))
                showSidebar(false)
            }),
            ("rl5-as-before", {
                showSidebar(true)
                model.demoShowsRelatedChooser = false
                model.stopEditing()
                model.showDemoAgency(false)
                model.showDemoItems(itemsBeforeRelated)
                if let window = mainWindow(), heightBeforeRelated > 0 {
                    var frame = window.frame
                    frame.origin.y += frame.height - heightBeforeRelated
                    frame.size.height = heightBeforeRelated
                    window.setFrame(frame, display: true)
                }
            }),
        ]
        var itemsBeforeArchive: [ItemSummary] = []
        var widthBeforeArchive: CGFloat = 0
        let archiveSteps: [(String, () -> Void)] = [
            ("ar0-archive-empty", { model.selectInSidebar([.archive]) }),
            ("ar1-archive-asked", {
                model.selectInSidebar([.allLogins])
                model.selectInList([model.items[0].id])
                model.sheet = .archiveLogins([model.items[0]])
            }),
            ("ar2-archive-list", {
                model.sheet = nil
                itemsBeforeArchive = model.items
                model.showDemoItems(model.items + AppModel.demoArchivedLogins)
                model.selectInSidebar([.archive])
                model.selectInList([AppModel.demoArchivedLogins[1].id])
            }),
            // All of them archived: the pane has Unarchive instead of Archive.
            ("ar2b-several-archived", {
                model.selectInList(Set(AppModel.demoArchivedLogins.map(\.id)))
            }),
            ("ar3-all-logins-without-them", { model.selectInSidebar([.allLogins]) }),
            // In their folder, Production: folded under "2 Archived" at the end; opened, with
            // Old CRM's page.
            ("ar3c-folder-archived-folded", {
                model.selectInSidebar([.folder("Production")])
                model.selectInList([])
            }),
            ("ar3d-folder-archived-open", {
                model.showsArchivedInFolders = true
                model.selectInList([AppModel.demoArchivedLogins[1].id])
            }),
            // Several selected with the window as narrow as it goes: the pane's column of
            // buttons still fits.
            ("ar3b-several-narrow", {
                model.showsArchivedInFolders = false
                model.selectInSidebar([.allLogins])
                model.selectInList(Set(model.items.prefix(3).map(\.id)))
                if let window = mainWindow() {
                    widthBeforeArchive = window.frame.width
                    var frame = window.frame
                    // MainView's smallest width.
                    frame.size.width = 760
                    window.setFrame(frame, display: true)
                }
            }),
            ("ar4-as-before", {
                if let window = mainWindow(), widthBeforeArchive > 0 {
                    var frame = window.frame
                    frame.size.width = widthBeforeArchive
                    window.setFrame(frame, display: true)
                }
                model.showDemoItems(itemsBeforeArchive)
            }),
        ]
        // Old Agency, with Retainers inside it, archived as a whole: asked why, then under
        // Archive in the sidebar with its logins, Retainers' too; Archive lists only logins
        // archived on their own, here none, then some; unarchived, it's back under Folders.
        let archiveFolderSteps: [(String, () -> Void)] = [
            ("af1-archive-folder-asked", {
                model.showDemoAgency(true)
                model.selectInSidebar([.folder("Old Agency")])
                model.selectInList([])
                model.sheet = .archiveFolder("Old Agency")
            }),
            ("af2-folder-in-archive", {
                model.sheet = nil
                Task { try? await model.archiveFolder("Old Agency", reason: "Contract ended") }
            }),
            ("af2b-folder-inside-in-archive", {
                model.setFolder("Old Agency", expanded: true)
                model.selectInSidebar([.folder("Old Agency / Retainers")])
            }),
            ("af3-archive-only-folders", { model.selectInSidebar([.archive]) }),
            ("af3b-archive-lists-the-rest", {
                model.showDemoItems(model.items + AppModel.demoArchivedLogins)
            }),
            ("af4-folder-back", {
                let loose = Set(AppModel.demoArchivedLogins.map(\.id))
                model.showDemoItems(model.items.filter { !loose.contains($0.id) })
                model.selectInSidebar([.folder("Old Agency")])
                Task { await model.unarchiveFolder("Old Agency") }
            }),
            ("af5-as-before", {
                model.selectInSidebar([.allLogins])
                model.setFolder("Old Agency", expanded: false)
                model.showDemoAgency(false)
            }),
        ]
        if let at = steps.firstIndex(where: { $0.0 == "x1-new-login-named" }) {
            steps.insert(
                contentsOf: moveSteps + tileSteps + iconSteps + pictureSteps + signInSteps
                    + archiveSteps + archiveFolderSteps + relatedSteps + fieldSteps + searchSteps,
                at: at)
        }
        steps.append(("8-back-to-all-logins", { model.section = .allLogins }))
        // With `-demo big`, switching between long lists, to see where each is scrolled to.
        if model.items.count > 1000 {
            func login(_ row: Int, in section: AppModel.Section) -> ItemSummary.ID {
                model.items(matching: "", in: section)[row].id
            }
            steps = [
                ("b1-all-logins", { model.selectInSidebar([.allLogins]) }),
                ("b2-scrolled-down", { scrollMiddleList(toRow: 2000) }),
                ("b3-picked", { model.selectInList([login(2005, in: .allLogins)]) }),
                ("b4-production", { model.selectInSidebar([.folder("Production")]) }),
                ("b5-production-scrolled", { scrollMiddleList(toRow: 600) }),
                ("b6-production-picked", {
                    model.selectInList([login(605, in: .folder("Production"))])
                }),
                ("b7-all-logins-again", { model.selectInSidebar([.allLogins]) }),
                ("b8-staging", { model.selectInSidebar([.folder("Staging")]) }),
                ("b9-all-logins-again", { model.selectInSidebar([.allLogins]) }),
                ("b10-production-again", { model.selectInSidebar([.folder("Production")]) }),
                // Typing in the list, then ⌘3 or the like: the new list has the focus.
                ("b11-list-focused", { _ = mainWindow()?.makeFirstResponder(middleTable(in: mainWindow())) }),
                ("b12-staging-keeps-focus", { model.selectInSidebar([.folder("Staging")]) }),
                // Scrolled away from the login selected: back in the row, it's where it was.
                ("b13-all-logins", { model.selectInSidebar([.allLogins]) }),
                ("b14-scrolled-away", { scrollMiddleList(toRow: 100) }),
                ("b15-staging", { model.selectInSidebar([.folder("Staging")]) }),
                ("b16-all-logins-as-left", { model.selectInSidebar([.allLogins]) }),
                // The arrow keys go on from the login selected, out of view.
                ("b17-down-arrow", { pressDownArrow(in: middleTable(in: mainWindow())) }),
                // A search goes to All Logins, its results from the top or at the login
                // selected; cancelled, the whole list shows that login, and that's All
                // Logins' place from then on. First with nothing found, then with some.
                ("sb1-all-logins-scrolled", {
                    model.selectInSidebar([.allLogins])
                    scrollMiddleList(toRow: 2000)
                }),
                ("sb2-production", { model.selectInSidebar([.folder("Production")]) }),
                ("sb3-production-picked", {
                    model.selectInList([login(605, in: .folder("Production"))])
                }),
                ("sb4-nothing-found", {
                    ToolbarSearch.begin()
                    typeInSearch("q")
                }),
                // Back in Production, as left; All Logins' place is still row 2000.
                ("sb5-cancelled-back", { pressEscape() }),
                ("sb7-all-logins-again", { model.selectInSidebar([.allLogins]) }),
                ("sb8-some-found", {
                    ToolbarSearch.begin()
                    typeInSearch("242")
                }),
                ("sb9-cancelled", { pressEscape() }),
                // Locked and unlocked: back in Production, its login selected, its list where
                // it was scrolled to; All Logins as it was left; then the same under People.
                ("lk1-production-left", {
                    model.selectInSidebar([.folder("Production")])
                    scrollMiddleList(toRow: 300)
                    model.selectInList([login(310, in: .folder("Production"))])
                }),
                ("lk2-locked", { model.showDemoLocked() }),
                ("lk3-back-in-production", { model.showDemoUnlocked() }),
                ("lk4-all-logins-as-left", { model.selectInSidebar([.allLogins]) }),
                ("lk5-person-picked", {
                    model.selectInSidebar([.people])
                    model.selectedUserID = model.users.last?.id
                }),
                ("lk6-locked", { model.showDemoLocked() }),
                ("lk7-back-with-them", { model.showDemoUnlocked() }),
                // Following a link to a login in another folder switches to that folder and
                // selects the login at once: back in Production, the login it was on is still
                // selected there.
                ("fl1-production", { model.selectInSidebar([.folder("Production")]) }),
                ("fl2-production-picked", {
                    model.selectInList([login(310, in: .folder("Production"))])
                }),
                ("fl3-followed-to-staging", { model.showLogin(login(5, in: .folder("Staging"))) }),
                ("fl4-back-in-production", { model.selectInSidebar([.folder("Production")]) }),
            ]
        }
        // With `-demo folders`, a sidebar long enough to scroll: a folder far down picked,
        // Keystead locked and unlocked, then the sidebar scrolled through, checking no row is
        // left drawn over another (unlocking once left Groups over a folder further down).
        if model.folders.count > 40 {
            steps = [
                ("g1-top", { model.selectInSidebar([.allLogins]) }),
                ("g2-agent-53", {
                    scrollSidebar(to: 0.6)
                    model.selectInSidebar([.folder("Agents / West / AGENT-053")])
                }),
                ("g2b-agent-login-picked", {
                    scrollMiddleList(toRow: 15)
                    let logins = model.items(matching: "", in: .folder("Agents / West / AGENT-053"))
                    model.selectInList([logins[20].id])
                }),
                ("g3-locked", { model.showDemoLocked() }),
                // As unlocking by hand: the working screen, back where it was, then a sync.
                ("g4-unlocked", { Task { await model.unlock() } }),
                ("g5-settled", {}),
                ("g6-wheeled-down", { wheelSidebar(lines: -12, times: 6) }),
                ("g7-wheeled-further", { wheelSidebar(lines: -12, times: 6) }),
                ("g8-wheeled-bottom", { wheelSidebar(lines: -12, times: 12) }),
                ("g9-wheeled-up", { wheelSidebar(lines: 12, times: 8) }),
                ("ga-wheeled-top", { wheelSidebar(lines: 12, times: 20) }),
            ]
        }
        // With `-windowsOnly`, just Settings and the menu bar panel, for quick checks.
        if CommandLine.arguments.contains("-windowsOnly") {
            steps = []
        }
        // With `-only <prefix>`, just the steps whose names start with it, and nothing after.
        let only = CommandLine.arguments.firstIndex(of: "-only").flatMap {
            CommandLine.arguments.indices.contains($0 + 1) ? CommandLine.arguments[$0 + 1] : nil
        }
        if let only {
            steps = steps.filter { $0.0.hasPrefix(only) }
        }

        try? await Task.sleep(for: .seconds(2))
        for (name, setUp) in steps {
            setUp()
            try? await Task.sleep(for: .seconds(1.5))
            guard let window = mainWindow() else {
                report += "\(name): no main window\n"
                continue
            }
            report += "\(name): window \(Int(window.frame.width))x\(Int(window.frame.height))\n"
            report += "  focus: \(focus(in: window))\n"
            if let wrong = wrongIndents(model) { report += "  SIDEBAR INDENTS WRONG: \(wrong)\n" }
            if model.copiedName != nil {
                report += "  copied: the \(model.copiedWhat), \(model.copiedClears ? "cleared after 30 seconds" : "kept")\n"
            }
            if name.hasPrefix("h0") {
                let selected = model.selectedItemIDs.compactMap { id in model.items.first { $0.id == id }?.name }
                report += "  checking health: \(model.checkingHealth), selected: \(selected.sorted())\n"
            }
            if name.hasPrefix("i") {
                let ignored = model.health?.logins.filter { !$0.ignored.isEmpty }.map(\.name) ?? []
                report += "  health count \(model.healthCount), ignored \(ignored)"
                    + ", only here \(model.health?.ignoredOnlyHere ?? false)\n"
            }
            if name.hasPrefix("df") {
                report += "  folders \(model.folders), open \(model.expandedFolders.sorted())"
                    + ", asked: \(model.askedFolderMove.map { "\($0.title) \($0.consequence)" } ?? "nothing")"
                    + ", message: \(model.message ?? "none")\n"
            }
            if name.hasPrefix("d") {
                let place = { (id: String) in model.items.first { $0.id == id }.map { $0.folder ?? "no folder" } ?? "gone" }
                report += "  drop targets \(model.demoDropTargets), last drop taken \(model.demoDropTaken)"
                    + ", asked: \(model.askedMove.map { "\($0.logins.count) to \($0.folder ?? "no folder")" } ?? "nothing")"
                    + ", AWS root in \(place(model.items[0].id)), Bank in \(place(model.items[2].id))"
                    + ", moving \(model.movingIDs.count)\n"
            }
            report += "  showing: \(showing(model)), search typed: \(searchEditor()?.string.count ?? searchFieldLength())"
                + "\(model.editingItemID != nil ? ", editing a login" : "")\n"
            if model.items.count > 1000 {
                report += "  All Logins kept at row \(model.scrolledBySection[.allLogins].map { String($0.row) } ?? "none")\n"
            }
            if name.hasPrefix("lk") || name.hasPrefix("fl") {
                let logins = model.selectedItemIDs.compactMap { id in model.items.first { $0.id == id }?.name }
                let person = model.users.first { $0.id == model.selectedUserID }?.name
                report += "  phase: \(model.phase), folders: \(model.selectedFolders), logins: \(logins.sorted())"
                    + ", person: \(person ?? "none")\n"
            }
            if name.hasPrefix("g") {
                report += sidebarRows(in: window)
            }
            if name.hasPrefix("ms") {
                let typed = mainWindow().flatMap { ToolbarSearch.searchItem(in: $0)?.searchField.stringValue } ?? ""
                report += "  list for \"\(typed)\": \(model.items(matching: typed, in: model.section ?? .allLogins).map(\.name))\n"
            }
            if ["cf6", "cf7", "cf8"].contains(where: name.hasPrefix) {
                let focused = (window.firstResponder as? NSTextView).flatMap { $0.delegate as? NSTextField }
                report += "  fields top to bottom: \(fieldNames(in: window).map { ($0 == focused ? "*" : "") + $0.stringValue })\n"
            }
            if name.hasPrefix("cf3b") {
                let editor = window.firstResponder as? NSTextView
                let field = editor.flatMap { $0.isFieldEditor ? $0.delegate as? NSTextField : nil }
                let names = allViews(NSTextField.self, in: window.contentView)
                    .filter { $0.isEditable && $0.placeholderString == "Name" }
                    .sorted { $0.convert($0.bounds, to: nil).minY > $1.convert($1.bounds, to: nil).minY }
                let at = field.flatMap { names.firstIndex(of: $0) }
                report += "  typing goes to: \(at.map { "Name field \($0 + 1) of \(names.count), from the top" } ?? "no Name field")"
                    + ", its text \(field.map { $0.stringValue.isEmpty ? "empty" : "\($0.stringValue.count) characters" } ?? "-")\n"
            }
            if name.hasPrefix("cf") {
                let aws = model.items[0]
                report += "  AWS root: fields \(aws.fields), shown \(aws.shownFields.map { "\($0.name)=\($0.value)" })"
                    + ", search \"1234-5678\" finds \(model.items(matching: "1234-5678").map(\.name))\n"
            }
            if name.hasPrefix("rl4") || name.hasPrefix("si5c") {
                report += "  chooser: \(model.demoChooser), sheet \(window.attachedSheet == nil ? "closed" : "open")"
                if let sheet = window.attachedSheet, let table = firstView(NSTableView.self, in: sheet.contentView) {
                    let shown = table.rows(in: table.visibleRect)
                    report += ", row \(table.selectedRow) selected, rows \(shown.location)..<\(NSMaxRange(shown)) in view"
                }
                report += "\n"
            }
            report += listsKeepingSelection(in: window)
            report += middleListScroll(in: window)
            report += columns(in: window)
            save(window, to: directory.appending(path: "\(name).png"))
            if let sheet = window.attachedSheet {
                save(sheet, to: directory.appending(path: "\(name)-sheet.png"))
            }
            if let panel = NSApp.windows.first(where: { $0 is QuickSearchPanel && $0.isVisible }) {
                save(panel, to: directory.appending(path: "\(name)-quick-search.png"))
            }
            if let panel = NSApp.windows.first(where: { $0 is MovePanelWindow && $0.isVisible }) {
                save(panel, to: directory.appending(path: "\(name)-move.png"))
            }
            if let popover = NSApp.windows.first(where: {
                $0.isVisible && String(describing: type(of: $0)).contains("Popover")
            }) {
                save(popover, to: directory.appending(path: "\(name)-popover.png"))
            }
            if name.hasPrefix("m") {
                let place = { (id: String) in model.items.first { $0.id == id }.map { $0.folder ?? "no folder" } ?? "gone" }
                let matches = MovePanel.current?.state.matches.map(\.destination.name) ?? []
                report += "  move panel: \(model.moveAsked?.count ?? 0) logins, matches \(matches)"
                    + ", Bank in \(place(model.items[2].id)), asked: \(model.askedMove != nil)\n"
            }
            if name.hasPrefix("m") || name.hasPrefix("ic") {
                // The Login menu as it'd open now: each item, "(off)" where greyed out, and
                // a submenu's items in brackets.
                func described(_ menu: NSMenu) -> String {
                    // As macOS asks just before opening it.
                    menu.delegate?.menuNeedsUpdate?(menu)
                    menu.update()
                    return menu.items.filter { !$0.isSeparatorItem }.map { item in
                        item.title + (item.isEnabled ? "" : " (off)")
                            + (item.submenu.map { " [\(described($0))]" } ?? "")
                    }
                    .joined(separator: ", ")
                }
                if let menu = NSApp.mainMenu?.items.first(where: { $0.title == "Login" })?.submenu {
                    report += "  Login menu: \(described(menu))\n"
                }
            }
            if name.hasPrefix("ic") {
                let change = model.iconChange.map { "\($0.done) of \($0.total), waiting \($0.waiting.count)" }
                let tiles = model.items.map { "\($0.name): \($0.tileImageId.isEmpty ? $0.tileIcon : "website")" }
                report += "  icons: \(change ?? "none"); \(tiles.joined(separator: ", "))"
                    + "; message: \(model.message ?? "none")\n"
            }
        }
        if model.users.count > 1, only == nil {
            report += await captureSettings(model, to: directory)
            report += await capturePanel(model, to: directory)
            report += await probeSheets(model, to: directory)
        }
        if model.users.count > 1, only == nil, let kit = try? await model.recoveryKit() {
            // The printed page, as the print panel would get it.
            let renderer = ImageRenderer(content: RecoveryKitPage(kit: kit, printed: .now))
            renderer.scale = 1.5
            if let image = renderer.nsImage, let tiff = image.tiffRepresentation,
                let png = NSBitmapImageRep(data: tiff)?.representation(using: .png, properties: [:])
            {
                try? png.write(to: directory.appending(path: "9-printed-kit.png"))
            }
        }
        // Every symbol a login's tile can show has an SF Symbol here, and macOS has it.
        let unmapped = tileSymbols().filter { TileLook.symbolTable[$0] == nil }
        let missing = TileLook.symbolTable.filter { NSImage(systemSymbolName: $0.value, accessibilityDescription: nil) == nil }
        report += "tile symbols: \(tileSymbols().count), without an SF Symbol: \(unmapped), "
            + "SF Symbols macOS lacks: \(missing.keys.sorted())\n"
        report += "quick search shortcut registered: "
            + "\(QuickSearch.shared?.isShortcutRegistered ?? false)\n"
        try? report.write(to: directory.appending(path: "report.txt"), atomically: true, encoding: .utf8)
        print("Snapshots in \(directory.path)")
        NSApp.terminate(nil)
    }

    /// Debug builds only: with `-sheets [height]`, opens each sheet the main window has, with
    /// the window as low as it goes or that high, saves a picture of each, and says whether
    /// its buttons are in view: macOS cuts off what doesn't fit. Goes with `-demo big` before
    /// it and `-crowd` after, for sheets with much in them; `-hold <name>` before it opens just that
    /// sheet and leaves it open.
    @MainActor
    private static func showSheets(_ model: AppModel) async {
        let directory = FileManager.default.temporaryDirectory.appending(path: "snapshots")
        try? FileManager.default.removeItem(at: directory)
        try? FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        let arguments = CommandLine.arguments
        let asked = arguments.firstIndex(of: "-sheets").flatMap { arguments.dropFirst($0 + 1).first }.flatMap(Double.init)
        try? await Task.sleep(for: .seconds(2))
        guard let window = mainWindow() else { return NSApp.terminate(nil) }
        var frame = window.frame
        frame.size.height = max(asked ?? 0, window.minSize.height)
        window.setFrame(frame, display: true)
        try? await Task.sleep(for: .seconds(0.5))

        let many = Array(model.items.prefix(12))
        let member = model.users.first { $0.approved && !$0.isOwner && !$0.removed }
        let waiting = model.users.first { !$0.approved && !$0.removed }
        var sheets: [(String, AppModel.Sheet)] = [
            ("history", .history(model.items[0])),
            ("delete-login", .deleteLogin(model.items[0])),
            ("delete-logins", .deleteLogins(many)),
            ("archive-logins", .archiveLogins(many)),
            ("share-login", .shareLogin(model.items[2])),
            ("share-logins", .shareLogins(many)),
            ("new-folder", .newFolder(inside: "Production")),
            ("rename-folder", .renameFolder("Production")),
            ("archive-folder", .archiveFolder("Production")),
            ("delete-folder", .deleteFolders(["Production"])),
            ("delete-folders", .deleteFolders(["Production", "Staging"])),
            ("delete-many-folders", .deleteFolders(model.folders)),
            ("manage-folder", .manageFolder("Production")),
            ("share-folder", .share(folder: "Production", user: nil)),
            ("add-device", .addDevice),
            ("invite", .invite),
            ("new-group", .newGroup),
            ("import", .importLogins(AppModel.demoImportFile)),
            ("export", .exportLogins),
            ("kit", .recoveryKit(afterSetup: false)),
            ("change-kit", .changeKit),
            ("sign-out", .signOut),
        ]
        if let member { sheets += [("remove-user", .removeUser(member)), ("help-recover", .helpRecover(member))] }
        if let waiting { sheets.append(("approve", .approve(waiting))) }
        if let group = model.groups.first {
            sheets += [("share-with-group", .shareWithGroup(group)), ("add-to-group", .addToGroup(group))]
        }
        if let name = arguments.firstIndex(of: "-hold").flatMap({ arguments.dropFirst($0 + 1).first }) {
            model.sheet = sheets.first { $0.0 == name }?.1
            return
        }
        var report = "window \(Int(window.frame.height)) high\n"
        for (name, sheet) in sheets {
            // Deleting folders is shown with those inside them, part way: as tall as it gets.
            let deletes = name.hasPrefix("delete-") && name.contains("folder")
            model.demoDeletesInside = deletes
            model.sheet = sheet
            try? await Task.sleep(for: .seconds(1.2))
            if deletes || name == "import" || name == "share-logins" || name == "delete-logins" {
                model.showDemoProgress(.init(done: 18, total: 36))
                try? await Task.sleep(for: .seconds(0.6))
            }
            if let shown = window.attachedSheet, let content = shown.contentView {
                let lowest: CGFloat? = allViews(NSButton.self, in: content)
                    .filter { !$0.isHiddenOrHasHiddenAncestor && $0.enclosingScrollView == nil }
                    .map { $0.convert($0.bounds, to: nil).minY }.min()
                report += "\(name): \(Int(shown.frame.height)) high, "
                    + (lowest.map { $0 >= 12 ? "buttons \(Int($0)) from the bottom" : "BUTTONS CUT OFF, at \(Int($0))" }
                        ?? "no buttons found") + "\n"
                save(shown, to: directory.appending(path: "\(name).png"))
            } else {
                report += "\(name): not shown\n"
            }
            model.showDemoProgress(nil)
            model.sheet = nil
            try? await Task.sleep(for: .seconds(0.6))
        }
        try? report.write(to: directory.appending(path: "report.txt"), atomically: true, encoding: .utf8)
        print(report)
        NSApp.terminate(nil)
    }

    /// Opens Settings from the app menu, as a person would, and saves each tab.
    @MainActor
    private static func captureSettings(_ model: AppModel, to directory: URL) async -> String {
        guard let menu = NSApp.mainMenu?.items.first?.submenu,
            let index = menu.items.firstIndex(where: { $0.keyEquivalent == "," })
        else { return "settings: no Settings menu item\n" }
        let tabs: [SettingsView.Tab] = [.general, .security, .account, .updates]
        let titles = ["General", "Security", "Account", "Updates"]
        let earlier = UserDefaults.standard.string(forKey: SettingsView.tabKey)
        func settingsWindow() -> NSWindow? {
            NSApp.windows.first { $0.isVisible && titles.contains($0.title) }
        }
        var report = ""
        // Each tab's first showing, clicked as a person would: SwiftUI makes a tab's views
        // only then, and the window should glide to it all the same.
        UserDefaults.standard.set(SettingsView.Tab.general.rawValue, forKey: SettingsView.tabKey)
        menu.performActionForItem(at: index)
        try? await Task.sleep(for: .seconds(1.5))
        if let window = settingsWindow() {
            for title in ["Account", "Updates", "Security"] {
                report += "first " + (await probeResize(window, clicking: title))
            }
        }
        for tab in tabs {
            UserDefaults.standard.set(tab.rawValue, forKey: SettingsView.tabKey)
            if settingsWindow() == nil { menu.performActionForItem(at: index) }
            try? await Task.sleep(for: .seconds(1.5))
            guard let window = settingsWindow() else {
                report += "settings-\(tab.rawValue): no window\n"
                continue
            }
            report += "settings-\(tab.rawValue): window \(Int(window.frame.width))x\(Int(window.frame.height))\n"
            save(window, to: directory.appending(path: "s-settings-\(tab.rawValue).png"))
        }
        // Security with a Keystead password, and the sheet that sets or changes it.
        model.showDemoUnlockSetting(.keysteadPassword(touchID: true))
        UserDefaults.standard.set(SettingsView.Tab.security.rawValue, forKey: SettingsView.tabKey)
        if settingsWindow() == nil { menu.performActionForItem(at: index) }
        try? await Task.sleep(for: .seconds(1.5))
        if let window = settingsWindow() {
            save(window, to: directory.appending(path: "s-settings-security-password.png"))
            model.demoSettingsSheet = .keysteadPassword
            try? await Task.sleep(for: .seconds(1.5))
            if let sheet = window.attachedSheet {
                save(sheet, to: directory.appending(path: "s-settings-security-password-sheet.png"))
            }
            model.demoSettingsSheet = nil
            window.attachedSheet.map { window.endSheet($0) }
            try? await Task.sleep(for: .seconds(0.5))
        }
        model.showDemoUnlockSetting(.macPassword)
        // The Updates tab, still showing, in each state a check can leave it in.
        let hadUpdate = model.updates.available != nil
        let states: [(String, Updates.DemoState)] = [
            ("up-to-date", .upToDate), ("checking", .checking), ("failed", .failed),
            ("unchecked", .unchecked), ("available", .available),
        ]
        for (name, state) in states {
            model.updates.showDemo(state)
            try? await Task.sleep(for: .seconds(0.6))
            guard let window = settingsWindow() else { continue }
            report += "settings-updates-\(name): window \(Int(window.frame.width))x\(Int(window.frame.height))\n"
            save(window, to: directory.appending(path: "s-settings-updates-\(name).png"))
        }
        model.updates.showDemo(hadUpdate ? .available : .upToDate)
        if let window = settingsWindow() {
            report += "settings window: \(type(of: window)), controller "
                + "\(window.contentViewController.map { String(describing: type(of: $0)) } ?? "none"), "
                + "resizable \(window.styleMask.contains(.resizable)), "
                + "content min \(window.contentMinSize), max \(window.contentMaxSize)\n"
            // Tall to short and back, clicked as a person would.
            report += await probeResize(window, clicking: "General")
            report += await probeResize(window, clicking: "Account")
            report += await probeResize(window, clicking: "Updates")
        }
        settingsWindow()?.close()
        UserDefaults.standard.set(earlier, forKey: SettingsView.tabKey)
        return report
    }

    /// Opens sheets that load something after appearing, and records each one's height
    /// every few milliseconds for 1.5 seconds from when it's attached: heights between the
    /// first and last mean it grew smoothly; a single step means it jumped. Add
    /// `-slowDemo` to see them load as from a slow server.
    @MainActor
    private static func probeSheets(_ model: AppModel, to directory: URL) async -> String {
        model.section = .allLogins
        let sheets: [(String, AppModel.Sheet?)] = [
            ("share", .shareLogin(model.items[0])),
            ("folder access", .manageFolder("Production")),
            ("history", .history(model.items[0])),
            ("add device", .addDevice),
            ("import", .importLogins(AppModel.demoImportFile)),
            ("help recover", model.users.first { !$0.isOwner && $0.approved }.map { .helpRecover($0) }),
        ]
        var report = ""
        for (name, sheet) in sheets {
            guard let sheet, let window = mainWindow() else { continue }
            model.sheet = sheet
            let start = ContinuousClock.now
            var attached: NSWindow?
            while attached == nil && ContinuousClock.now - start < .seconds(2) {
                attached = window.attachedSheet
                try? await Task.sleep(for: .milliseconds(2))
            }
            guard let attached else {
                report += "sheet \(name): never attached\n"
                continue
            }
            var heights: [Int] = []
            var tops: Set<Int> = []
            var topsInOrder: [Int] = []
            let shown = ContinuousClock.now
            while ContinuousClock.now - shown < .milliseconds(1500) {
                let height = Int(attached.frame.height)
                if heights.last != height { heights.append(height) }
                tops.insert(Int(attached.frame.maxY))
                if topsInOrder.last != Int(attached.frame.maxY) { topsInOrder.append(Int(attached.frame.maxY)) }
                try? await Task.sleep(for: .milliseconds(4))
            }
            report += "sheet \(name): heights \(heights.map(String.init).joined(separator: " → ")), "
                + "top edge \(tops.count == 1 ? "fixed" : "moved \(topsInOrder.map(String.init).joined(separator: " → "))"), "
                + "resizable \(attached.styleMask.contains(.resizable))\n"
            save(attached, to: directory.appending(path: "q-\(name.replacingOccurrences(of: " ", with: "-")).png"))
            model.sheet = nil
            try? await Task.sleep(for: .seconds(0.6))
        }
        return report
    }

    /// Clicks a Settings tab's toolbar item and records the window's height every few
    /// milliseconds for 0.6 seconds: heights between the first and last mean it animated.
    @MainActor
    private static func probeResize(_ window: NSWindow, clicking label: String) async -> String {
        guard let item = window.toolbar?.items.first(where: { $0.label == label }),
            let action = item.action
        else { return "settings resize to \(label): no toolbar item\n" }
        let start = ContinuousClock.now
        NSApp.sendAction(action, to: item.target, from: item)
        let clickTook = ContinuousClock.now - start
        var heights: [Int] = []
        var tops: Set<Int> = []
        while ContinuousClock.now - start < .milliseconds(600) {
            let height = Int(window.frame.height)
            if heights.last != height { heights.append(height) }
            tops.insert(Int(window.frame.maxY))
            try? await Task.sleep(for: .milliseconds(5))
        }
        let after = "top edge \(tops.count == 1 ? "fixed" : "moved \(tops.sorted())"), "
            + "resizable \(window.styleMask.contains(.resizable))"
        let milliseconds = clickTook.components.seconds * 1000
            + clickTook.components.attoseconds / 1_000_000_000_000_000
        return "settings resize to \(label): click took \(milliseconds) ms, "
            + "heights \(heights.map(String.init).joined(separator: " → ")), \(after)\n"
    }

    /// `-demo [big] -panelHeights [-open]`: locks and unlocks while the menu bar panel closes
    /// and opens again at different moments (with `-open`, while it stays open too), and
    /// prints whether it ends up as tall as it's opened unlocked. Then it quits.
    @MainActor
    private static func panelHeights(_ model: AppModel) async {
        func button(in view: NSView?) -> NSStatusBarButton? {
            view as? NSStatusBarButton ?? view?.subviews.lazy.compactMap { button(in: $0) }.first
        }
        try? await Task.sleep(for: .seconds(2))
        let before = Set(NSApp.windows.filter(\.isVisible).map(ObjectIdentifier.init))
        guard let icon = NSApp.windows.lazy.compactMap({ button(in: $0.contentView) }).first else { exit(1) }
        icon.performClick(nil)
        try? await Task.sleep(for: .seconds(1.5))
        guard let panel = NSApp.windows.first(where: {
            $0.isVisible && !before.contains(ObjectIdentifier($0)) && !($0 is QuickSearchPanel)
        }) else { print("the panel didn't open"); exit(1) }
        let height = { Int(panel.frame.height.rounded()) }
        let right = height()
        // Each line as it's known, into a file too.
        setvbuf(stdout, nil, _IOLBF, 0)
        print("screen \(Int(NSScreen.main?.visibleFrame.height ?? 0)), opened unlocked: \(right)")
        var short = 0, tries = 0
        func pause(_ ms: Int) async { if ms > 0 { try? await Task.sleep(for: .milliseconds(ms)) } }
        func settle() async -> [Int] {
            var heights = [height()], still = 0
            while still < 40 {
                still += 1
                if heights.last != height() { heights.append(height()); still = 0 }
                try? await Task.sleep(for: .milliseconds(8))
            }
            return heights
        }
        func check(_ name: String, _ steps: () async -> Void) async {
            if !panel.isVisible { icon.performClick(nil); await pause(500) }
            await steps()
            if !panel.isVisible { icon.performClick(nil) }
            let heights = await settle()
            tries += 1
            if height() != right { short += 1 }
            print("\(height() == right ? "ok   " : "WRONG") \(name): \(heights.map(String.init).joined(separator: " "))"
                + (panel.isVisible ? "" : ", closed"))
        }
        let toggle = { icon.performClick(nil) }
        let working = { model.showDemoPhase(.working(AppModel.unlockingStatus)) }
        if CommandLine.arguments.contains("-open") {
            for wait in [0, 16, 40, 85, 130, 210, 260, 600] {
                await check("open, unlocking \(wait) ms") {
                    model.showDemoLocked(); await pause(600); working(); await pause(wait); model.showDemoUnlocked()
                }
            }
        }
        for wait in [0, 30, 120] {
            await check("closed while locked, unlocked, opened after \(wait) ms") {
                model.showDemoLocked(); await pause(500); toggle(); await pause(400)
                working(); await pause(200); model.showDemoUnlocked(); await pause(wait)
            }
            await check("closed while unlocking, unlocked, opened after \(wait) ms") {
                model.showDemoLocked(); await pause(500); working(); await pause(300); toggle(); await pause(300)
                model.showDemoUnlocked(); await pause(wait)
            }
            await check("closed unlocked, locked, opened, unlocked after \(wait) ms") {
                toggle(); await pause(400); model.showDemoLocked(); await pause(300); toggle(); await pause(wait)
                working(); await pause(120); model.showDemoUnlocked()
            }
            // Opened locked, it's as tall as when it's locked while open.
            await check("closed unlocked, locked, opened \(wait) ms after") {
                model.showDemoLocked(); await pause(500); let locked = height(); model.showDemoUnlocked(); await pause(500)
                toggle(); await pause(400); model.showDemoLocked(); await pause(wait); toggle(); await pause(400)
                if height() != locked { short += 1; print("WRONG locked height \(height()), not \(locked)") }
                model.showDemoUnlocked()
            }
            await check("closed while unlocking, opened, unlocked after \(wait) ms") {
                model.showDemoLocked(); await pause(500); working(); await pause(100); toggle(); await pause(300)
                toggle(); await pause(wait); model.showDemoUnlocked()
            }
            await check("logins arrive \(wait) ms after unlocking") {
                let items = model.items
                model.showDemoLocked(); await pause(500); working(); await pause(100)
                model.showDemoUnlocked(); model.showDemoItems([]); await pause(wait); model.showDemoItems(items)
            }
        }
        print("\(short) of \(tries) ended at another height")
        exit(0)
    }

    /// The menu bar panel, opened by clicking the status item: unlocked, then locked, and
    /// how its height follows a search that leaves one login of four.
    @MainActor
    private static func capturePanel(_ model: AppModel, to directory: URL) async -> String {
        func find<View: NSView>(_ type: View.Type, in view: NSView?) -> View? {
            guard let view else { return nil }
            if let match = view as? View { return match }
            for subview in view.subviews {
                if let match = find(type, in: subview) { return match }
            }
            return nil
        }
        // A username and a password copied first, as before most openings: Recent shows.
        model.copyUsername(of: model.items[0])
        await model.copyPassword(of: model.items[2])
        let before = Set(NSApp.windows.filter(\.isVisible).map(ObjectIdentifier.init))
        guard let button = NSApp.windows.lazy.compactMap({ find(NSStatusBarButton.self, in: $0.contentView) }).first
        else { return "panel: no status item\n" }
        button.performClick(nil)
        var opened: NSWindow?
        let clicked = ContinuousClock.now
        while opened == nil && ContinuousClock.now - clicked < .seconds(3) {
            try? await Task.sleep(for: .milliseconds(50))
            opened = NSApp.windows.first {
                $0.isVisible && !before.contains(ObjectIdentifier($0)) && !($0 is QuickSearchPanel)
            }
        }
        try? await Task.sleep(for: .seconds(0.5))
        guard let panel = opened else {
            let windows = NSApp.windows.map {
                "\(type(of: $0)) visible \($0.isVisible) \(Int($0.frame.width))x\(Int($0.frame.height))"
            }
            return "panel: didn't open; windows: \(windows.joined(separator: "; "))\n"
        }
        var report = "panel: \(type(of: panel))\n"
        for (name, phase) in [("p1-panel", AppModel.Phase.unlocked), ("p2-panel-locked", .locked)] {
            model.showDemoPhase(phase)
            try? await Task.sleep(for: .seconds(1))
            report += "\(name): window \(Int(panel.frame.width))x\(Int(panel.frame.height))\n"
            save(panel, to: directory.appending(path: "\(name).png"))
        }
        model.showDemoPhase(.unlocked)
        try? await Task.sleep(for: .seconds(1))
        report += "p3-panel-unlocked-again: window \(Int(panel.frame.width))x\(Int(panel.frame.height)), "
            + "visible \(panel.isVisible)\n"
        save(panel, to: directory.appending(path: "p3-panel-unlocked-again.png"))
        for search in ["aws", ""] {
            let start = ContinuousClock.now
            model.search = search
            var heights: [Int] = []
            var tops: Set<Int> = []
            while ContinuousClock.now - start < .milliseconds(600) {
                let height = Int(panel.frame.height)
                if heights.last != height { heights.append(height) }
                tops.insert(Int(panel.frame.maxY))
                try? await Task.sleep(for: .milliseconds(4))
            }
            report += "panel search \"\(search)\": heights \(heights.map(String.init).joined(separator: " → ")), "
                + "top edge \(tops.count == 1 ? "fixed" : "moved"), visible \(panel.isVisible)\n"
        }
        // Found by more than the name: "amazonroot" runs on from AWS root's website into its
        // name, and "backup" is in a field's name; each says where under the name, first.
        for (name, search) in [("p3b-panel-runs-on", "amazonroot"), ("p3c-panel-field-name", "backup")] {
            model.search = search
            try? await Task.sleep(for: .seconds(1))
            report += "\(name): \(model.pickerResults(search).map(\.name))\n"
            save(panel, to: directory.appending(path: "\(name).png"))
        }
        model.search = ""
        try? await Task.sleep(for: .seconds(0.5))
        // Recent, once a username and a password were copied, the password's row saying
        // so with the seconds until it clears; then ↓ picks the next login, with its buttons
        // (a row the pointer rests on takes the pick only once it moves, as in a menu); then
        // locked on a Mac with a Keystead password: its field, not Touch ID alone.
        model.copyUsername(of: model.items[0])
        await model.copyPassword(of: model.items[2])
        try? await Task.sleep(for: .seconds(1))
        report += "p4-panel-recent: recent \(model.recentItemIDs.count), copied \(model.copiedWhat), "
            + "window \(Int(panel.frame.width))x\(Int(panel.frame.height)), visible \(panel.isVisible)\n"
        save(panel, to: directory.appending(path: "p4-panel-recent.png"))
        // The arrows as typed into its search field, with Recent above the rest: which login
        // each picks, and where the list is scrolled. Opened afresh from its icon first, as
        // you open it, after closing it if it's open.
        if panel.isVisible {
            button.performClick(nil)
            try? await Task.sleep(for: .seconds(1))
        }
        // From another app, as it's opened from the menu bar while you work elsewhere.
        NSApp.deactivate()
        try? await Task.sleep(for: .seconds(1))
        let activeBefore = NSApp.isActive
        button.performClick(nil)
        var responders: [String] = []
        for _ in 0..<6 {
            try? await Task.sleep(for: .milliseconds(200))
            responders.append(panel.firstResponder.map { String(describing: type(of: $0)) } ?? "none")
        }
        report += "p4k-panel-keys: opened afresh (app active before \(activeBefore), after \(NSApp.isActive)), "
            + "visible \(panel.isVisible), first responder every 0.2 s: "
            + "\(responders.joined(separator: ", "))\n"
        // One login in Recent, as on the Mac where the highlight stayed behind.
        model.showDemoRecent([model.items[2].id])
        try? await Task.sleep(for: .milliseconds(500))
        let pointer = NSEvent.mouseLocation
        report += "p4k-panel-keys: key window \(panel.isKeyWindow), first responder "
            + "\(panel.firstResponder.map { String(describing: type(of: $0)) } ?? "none"), pointer over panel "
            + "\(panel.frame.contains(pointer)), rows \(model.recentItems.count) recent + \(model.filteredItems.count)\n"
        report += "  start: \(model.demoPanelPicked ?? "none")\n"
        let arrows: [(String, UInt16, Int)] = Array(repeating: ("↓", 125, NSDownArrowFunctionKey), count: 8)
            + Array(repeating: ("↑", 126, NSUpArrowFunctionKey), count: 9)
        for (index, (name, code, key)) in arrows.enumerated() {
            let characters = String(UnicodeScalar(UInt32(key)).map(Character.init) ?? " ")
            if let event = NSEvent.keyEvent(
                with: .keyDown, location: .zero, modifierFlags: [.numericPad, .function],
                timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: panel.windowNumber, context: nil,
                characters: characters, charactersIgnoringModifiers: characters, isARepeat: false, keyCode: code) {
                // Through the app's own queue, as typing arrives: key equivalents and key
                // watchers first, then the panel.
                NSApp.postEvent(event, atStart: false)
            }
            try? await Task.sleep(for: .milliseconds(400))
            report += "  \(name) \(index + 1): \(model.demoPanelPicked ?? "none")"
                + (panel.isVisible ? "\n" : ", but the panel closed\n")
            if [0, 1, 2, 7, 12, 16].contains(index) {
                save(panel, to: directory.appending(path: "p4k-panel-keys-\(index + 1).png"))
            }
        }
        // Scrolled down, closed and opened again: it starts afresh, the first login picked
        // and the list at its top, so the login picked is in view.
        if !panel.isVisible {
            NSApp.activate()
            button.performClick(nil)
            try? await Task.sleep(for: .seconds(1))
        }
        for _ in 0..<8 {
            if let event = NSEvent.keyEvent(
                with: .keyDown, location: .zero, modifierFlags: [.numericPad, .function],
                timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: panel.windowNumber, context: nil,
                characters: String(Character(UnicodeScalar(UInt32(NSDownArrowFunctionKey))!)),
                charactersIgnoringModifiers: String(Character(UnicodeScalar(UInt32(NSDownArrowFunctionKey))!)),
                isARepeat: false, keyCode: 125) {
                NSApp.postEvent(event, atStart: false)
            }
            try? await Task.sleep(for: .milliseconds(150))
        }
        try? await Task.sleep(for: .milliseconds(400))
        func scrolled() -> String {
            guard let scroll = find(NSScrollView.self, in: panel.contentView) else { return "no scroll view" }
            return "\(Int(scroll.contentView.bounds.origin.y))"
        }
        report += "p4o-panel-reopened: before closing, scrolled to \(scrolled()), picked \(model.demoPanelPicked ?? "none")"
        button.performClick(nil)
        try? await Task.sleep(for: .seconds(1))
        button.performClick(nil)
        try? await Task.sleep(for: .seconds(1))
        report += "; opened again: visible \(panel.isVisible), scrolled to \(scrolled()), picked "
            + "\(model.demoPanelPicked ?? "none")\n"
        save(panel, to: directory.appending(path: "p4o-panel-reopened.png"))
        model.demoPanelMoves += 1
        try? await Task.sleep(for: .seconds(1))
        save(panel, to: directory.appending(path: "p5-panel-picked.png"))
        // Logins that sign in without a password, with a badge on their tiles: Team chat's and
        // Design tool's usernames just copied, then Team chat picked, its buttons and the
        // keys copying its username. Then the demo's logins as they were.
        let itemsBefore = model.items
        model.showDemoItems(model.items + AppModel.demoSignInLogins)
        for name in ["Team chat", "Design tool"] {
            if let login = model.items.first(where: { $0.name == name }) { model.copyUsername(of: login) }
        }
        model.search = "x"
        try? await Task.sleep(for: .milliseconds(300))
        model.search = ""
        try? await Task.sleep(for: .seconds(0.5))
        model.demoPanelMoves += 1
        try? await Task.sleep(for: .seconds(1))
        report += "p5b-panel-sign-in: window \(Int(panel.frame.width))x\(Int(panel.frame.height)), "
            + "visible \(panel.isVisible)\n"
        save(panel, to: directory.appending(path: "p5b-panel-sign-in.png"))
        model.showDemoItems(itemsBefore)
        model.showDemoUnlockSetting(.keysteadPassword(touchID: true))
        model.showDemoPhase(.locked)
        try? await Task.sleep(for: .seconds(1))
        report += "p6-panel-locked-password: window \(Int(panel.frame.width))x\(Int(panel.frame.height))\n"
        save(panel, to: directory.appending(path: "p6-panel-locked-password.png"))
        model.showDemoUnlockSetting(.macPassword)
        model.showDemoPhase(.unlocked)
        try? await Task.sleep(for: .seconds(0.5))
        // Return copies and closes the panel, as quick search does; opened again from the
        // menu bar icon, it starts afresh, with nothing typed. Opened again first if it
        // closed itself, as it does when another app takes the focus during the run.
        if !panel.isVisible {
            button.performClick(nil)
            let opening = ContinuousClock.now
            while !panel.isVisible && ContinuousClock.now - opening < .seconds(3) {
                try? await Task.sleep(for: .milliseconds(50))
            }
        }
        model.search = "bank"
        panel.makeKey()
        try? await Task.sleep(for: .seconds(0.5))
        report += "p7-panel-before-return: visible \(panel.isVisible), key \(panel.isKeyWindow), "
            + "search \"\(model.search)\"\n"
        if let event = NSEvent.keyEvent(
            with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0,
            windowNumber: panel.windowNumber, context: nil, characters: "\r",
            charactersIgnoringModifiers: "\r", isARepeat: false, keyCode: 36)
        {
            NSApp.sendEvent(event)
        }
        try? await Task.sleep(for: .seconds(1))
        report += "p7-panel-copy-closes: visible \(panel.isVisible), copied \(model.copiedName ?? "nothing") "
            + "\(model.copiedWhat), icon highlighted \(button.isHighlighted)\n"
        // ⌘Return copies the field AWS root came up by, "2FA backup codes", and closes it too.
        button.performClick(nil)
        let opening = ContinuousClock.now
        while !panel.isVisible && ContinuousClock.now - opening < .seconds(3) {
            try? await Task.sleep(for: .milliseconds(50))
        }
        model.search = "backup"
        panel.makeKey()
        try? await Task.sleep(for: .seconds(0.5))
        if let event = NSEvent.keyEvent(
            with: .keyDown, location: .zero, modifierFlags: .command, timestamp: 0,
            windowNumber: panel.windowNumber, context: nil, characters: "\r",
            charactersIgnoringModifiers: "\r", isARepeat: false, keyCode: 36)
        {
            NSApp.sendEvent(event)
        }
        try? await Task.sleep(for: .seconds(1))
        report += "p7b-panel-command-return: visible \(panel.isVisible), copied \(model.copiedName ?? "nothing") "
            + "\(model.copiedWhat)\n"
        // ⇧⌘Return copies Bank's URL, and closes it too.
        button.performClick(nil)
        let openingForURL = ContinuousClock.now
        while !panel.isVisible && ContinuousClock.now - openingForURL < .seconds(3) {
            try? await Task.sleep(for: .milliseconds(50))
        }
        model.search = "bank"
        panel.makeKey()
        try? await Task.sleep(for: .seconds(0.5))
        if let event = NSEvent.keyEvent(
            with: .keyDown, location: .zero, modifierFlags: [.command, .shift], timestamp: 0,
            windowNumber: panel.windowNumber, context: nil, characters: "\r",
            charactersIgnoringModifiers: "\r", isARepeat: false, keyCode: 36)
        {
            NSApp.sendEvent(event)
        }
        try? await Task.sleep(for: .seconds(1))
        report += "p7c-panel-shift-command-return: visible \(panel.isVisible), copied \(model.copiedName ?? "nothing") "
            + "\(model.copiedWhat), clipboard \(AppModel.pasteboard.string(forType: .string) ?? "")\n"
        button.performClick(nil)
        let reopened = ContinuousClock.now
        var reopenHeights: [Int] = []
        while ContinuousClock.now - reopened < .milliseconds(1500) {
            let height = Int(panel.frame.height)
            if panel.isVisible, reopenHeights.last != height { reopenHeights.append(height) }
            try? await Task.sleep(for: .milliseconds(10))
        }
        report += "p8-panel-reopened: visible \(panel.isVisible), search \"\(model.search)\", "
            + "icon highlighted \(button.isHighlighted), heights "
            + "\(reopenHeights.map(String.init).joined(separator: " → ")), "
            + "content \(Int(panel.contentLayoutRect.height)), top edge \(Int(panel.frame.maxY))\n"
        save(panel, to: directory.appending(path: "p8-panel-reopened.png"))
        // Open Keystead brings the main window in front and closes the panel, as a menu
        // closes once an item that opens a window is chosen.
        model.demoPanelOpens += 1
        try? await Task.sleep(for: .seconds(1))
        report += "p9-panel-open-main-window: panel visible \(panel.isVisible), main window "
            + "\(mainWindow().map { $0.isVisible ? "visible" : "hidden" } ?? "missing")\n"
        panel.orderOut(nil)
        return report
    }

    /// Clicks Add Field in the login editor, as the pointer does. SwiftUI draws the button,
    /// so there's no NSButton to find: it's a row below the last custom field's name, flush
    /// right in the editor, as measured on the window's pictures. Returns where it clicked.
    @MainActor
    private static func clickAddField(in window: NSWindow) -> String {
        let names = allViews(NSTextField.self, in: window.contentView)
            .filter { $0.isEditable && $0.placeholderString == "Name" }
            .sorted { $0.convert($0.bounds, to: nil).minY > $1.convert($1.bounds, to: nil).minY }
        guard let last = names.last, names.count > 1,
            let scroll = sequence(first: last as NSView, next: \.superview).first(where: { $0 is NSScrollView })
        else { return "no custom field" }
        let field = last.convert(last.bounds, to: nil)
        let pane = scroll.convert(scroll.bounds, to: nil)
        let point = NSPoint(x: pane.maxX - 67, y: field.midY - 40)
        for type in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
            if let event = NSEvent.mouseEvent(
                with: type, location: point, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1)
            {
                NSApp.postEvent(event, atStart: false)
            }
        }
        return "clicked at \(Int(point.x)),\(Int(point.y))"
    }

    /// A mouse drag in progress across steps: its window, where it started and where it is.
    @MainActor private static var dragState: (window: NSWindow, from: NSPoint, at: NSPoint)?

    /// Posts a mouse event at a point in a window, as the mouse sends it.
    @MainActor
    private static func postMouse(_ type: NSEvent.EventType, at point: NSPoint, in window: NSWindow) {
        if let event = NSEvent.mouseEvent(
            with: type, location: point, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
            windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1)
        {
            NSApp.postEvent(event, atStart: false)
        }
    }

    /// A mouse's side button let go over the middle of the window: 3 its back button, 4 its
    /// forward one.
    private static func postSideButton(_ button: Int, in window: NSWindow) {
        let middle = NSPoint(x: window.frame.width / 2, y: window.frame.height / 2)
        guard let made = NSEvent.mouseEvent(
            with: .otherMouseUp, location: middle, modifierFlags: [],
            timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
            context: nil, eventNumber: 0, clickCount: 1, pressure: 0),
            let cgEvent = made.cgEvent
        else { return }
        cgEvent.setIntegerValueField(.mouseEventButtonNumber, value: Int64(button))
        guard let event = NSEvent(cgEvent: cgEvent) else { return }
        FileHandle.standardError.write(Data(
            "side button \(event.buttonNumber), in the window: \(event.windowNumber == window.windowNumber)\n".utf8))
        NSApp.postEvent(event, atStart: false)
    }

    /// Moves a pressed mouse this far up the window (down, below zero), in small steps.
    @MainActor
    private static func moveMouse(by distance: CGFloat, in window: NSWindow) {
        guard let state = dragState else { return }
        for step in 1...20 {
            let point = NSPoint(x: state.at.x, y: state.at.y + distance * CGFloat(step) / 20)
            postMouse(.leftMouseDragged, at: point, in: window)
        }
        dragState?.at = NSPoint(x: state.at.x, y: state.at.y + distance)
    }

    /// The login editor's custom fields' name boxes, top to bottom (not the login's own name).
    @MainActor
    private static func fieldNames(in window: NSWindow) -> [NSTextField] {
        let names = allViews(NSTextField.self, in: window.contentView)
            .filter { $0.isEditable && $0.placeholderString == "Name" }
            .sorted { $0.convert($0.bounds, to: nil).minY > $1.convert($1.bounds, to: nil).minY }
        return Array(names.dropFirst())
    }

    /// Every view of a kind in a view and those inside it.
    @MainActor
    private static func allViews<View: NSView>(_ type: View.Type, in view: NSView?) -> [View] {
        guard let view else { return [] }
        return ((view as? View).map { [$0] } ?? []) + view.subviews.flatMap { allViews(type, in: $0) }
    }

    /// The first view of a kind in a view and those inside it.
    @MainActor
    private static func firstView<View: NSView>(_ type: View.Type, in view: NSView?) -> View? {
        guard let view else { return nil }
        if let match = view as? View { return match }
        for subview in view.subviews {
            if let match = firstView(type, in: subview) { return match }
        }
        return nil
    }

    /// Types into the field with the keyboard in the main window's sheet, as a person would;
    /// "" empties it.
    @MainActor
    private static func typeInSheet(_ text: String) {
        guard let editor = mainWindow()?.attachedSheet?.firstResponder as? NSTextView else { return }
        if text.isEmpty {
            editor.selectAll(nil)
            editor.deleteBackward(nil)
        } else {
            editor.insertText(text, replacementRange: NSRange(location: NSNotFound, length: 0))
        }
    }

    /// Queues a key press for the main window's sheet, or else the key window, as the keyboard
    /// sends one: key equivalents and key watchers first, then the window.
    @MainActor
    private static func postKey(_ keyCode: UInt16, _ character: Int, modifiers: NSEvent.ModifierFlags = []) {
        let characters = UnicodeScalar(UInt32(character)).map { String(Character($0)) } ?? ""
        let arrow = (123...126).contains(keyCode)
        guard let window = mainWindow()?.attachedSheet ?? NSApp.keyWindow ?? mainWindow(),
            let event = NSEvent.keyEvent(
                with: .keyDown, location: .zero, modifierFlags: (arrow ? NSEvent.ModifierFlags([.numericPad, .function]) : []).union(modifiers),
                timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
                context: nil, characters: characters, charactersIgnoringModifiers: characters,
                isARepeat: false, keyCode: keyCode)
        else { return }
        NSApp.postEvent(event, atStart: false)
    }

    /// Sends a key press to the key window through the app, as the keyboard would.
    @MainActor
    private static func pressKey(keyCode: UInt16, modifiers: NSEvent.ModifierFlags = []) {
        guard let window = NSApp.keyWindow,
            let event = NSEvent.keyEvent(
                with: .keyDown, location: .zero, modifierFlags: modifiers, timestamp: 0,
                windowNumber: window.windowNumber, context: nil, characters: "",
                charactersIgnoringModifiers: "", isARepeat: false, keyCode: keyCode)
        else { return }
        NSApp.sendEvent(event)
    }

    @MainActor
    /// Which field has the keyboard focus, by its placeholder, never its text.
    private static func focus(in window: NSWindow) -> String {
        var responder = window.firstResponder
        if let editor = responder as? NSTextView, editor.isFieldEditor,
            let field = editor.delegate as? NSTextField
        {
            responder = field
        }
        if let field = responder as? NSTextField {
            // The toolbar's search field has its placeholder as attributed text.
            let prompt = field.placeholderString.flatMap { $0.isEmpty ? nil : $0 }
                ?? field.placeholderAttributedString?.string ?? ""
            return "field \"\(prompt)\""
        }
        return responder.map { String(describing: type(of: $0)) } ?? "none"
    }

    /// Shows or hides the main window's sidebar, as its button does, if it isn't already.
    private static func showSidebar(_ shown: Bool) {
        func splitView(in view: NSView?) -> NSSplitView? {
            guard let view else { return nil }
            if let split = view as? NSSplitView { return split }
            return view.subviews.lazy.compactMap { splitView(in: $0) }.first
        }
        guard let window = mainWindow(), let split = splitView(in: window.contentView),
              let sidebar = split.arrangedSubviews.first
        else { return }
        if split.isSubviewCollapsed(sidebar) == shown {
            _ = window.firstResponder?.tryToPerform(#selector(NSSplitViewController.toggleSidebar(_:)), with: nil)
        }
    }

    private static func mainWindow() -> NSWindow? {
        NSApp.windows.filter { $0.isVisible && $0.frame.width > 400 }.max { $0.frame.width < $1.frame.width }
    }

    /// Each split view's panes: width, and whether collapsed.
    @MainActor
    private static func columns(in window: NSWindow) -> String {
        var lines = ""
        func visit(_ view: NSView) {
            if let split = view as? NSSplitView {
                let panes = split.arrangedSubviews.map { pane in
                    "\(Int(pane.frame.width))\(split.isSubviewCollapsed(pane) ? " (collapsed)" : "")"
                }
                lines += "  split view panes: \(panes.joined(separator: ", "))\n"
            }
            view.subviews.forEach(visit)
        }
        if let frame = window.contentView?.superview { visit(frame) }
        return lines
    }

    @MainActor
    /// Scrolls the login pane to its end, for what's below the window's height.
    private static func scrollDetailToBottom() {
        func scrollViews(in view: NSView) -> [NSScrollView] {
            ((view as? NSScrollView).map { [$0] } ?? []) + view.subviews.flatMap(scrollViews)
        }
        guard let content = mainWindow()?.contentView,
              let pane = scrollViews(in: content).max(by: { $0.convert($0.bounds, to: nil).minX < $1.convert($1.bounds, to: nil).minX }),
              let document = pane.documentView
        else { return }
        let end = max(0, document.frame.height - pane.contentView.bounds.height)
        pane.contentView.scroll(to: NSPoint(x: 0, y: document.isFlipped ? end : 0))
        pane.reflectScrolledClipView(pane.contentView)
    }

    /// Whether the middle column's list keeps its selection on a click on blank space.
    private static func listsKeepingSelection(in window: NSWindow) -> String {
        func tables(in view: NSView) -> [NSTableView] {
            ((view as? NSTableView).map { [$0] } ?? []) + view.subviews.flatMap(tables)
        }
        let middle = (window.contentView.map(tables) ?? []).filter { $0.convert($0.bounds, to: nil).minX > 100 }
        guard !middle.isEmpty else { return "" }
        return "  blank click keeps selection: \(middle.map { !$0.allowsEmptySelection })\n"
    }

    /// The middle column's table, beside the sidebar's.
    private static func middleTable(in window: NSWindow?) -> NSTableView? {
        func tables(in view: NSView) -> [NSTableView] {
            ((view as? NSTableView).map { [$0] } ?? []) + view.subviews.flatMap(tables)
        }
        return (window?.contentView.map(tables) ?? []).first { $0.convert($0.bounds, to: nil).minX > 100 }
    }

    /// The rows the middle list shows below the toolbar, and where its selection is.
    private static func middleListScroll(in window: NSWindow) -> String {
        guard let table = middleTable(in: window), let scroll = table.enclosingScrollView else { return "" }
        let clip = scroll.contentView.bounds
        let insets = scroll.contentInsets
        let shown = NSRect(
            x: 0, y: clip.minY + insets.top, width: clip.width,
            height: clip.height - insets.top - insets.bottom)
        let rows = table.rows(in: shown)
        let selected = table.selectedRowIndexes.map { row in
            "\(row)\(rows.contains(row) ? "" : " (out of view)")"
        }
        return "  middle list: rows \(rows.location)–\(NSMaxRange(rows) - 1) of \(table.numberOfRows)"
            + " shown, top at \(Int(clip.minY + insets.top)), selected \(selected)"
            + "\(window.firstResponder === table ? ", has the focus" : "")\n"
    }

    /// Types into the login page's name field, as a person would.
    private static func typeInNameField(_ text: String) {
        guard let window = mainWindow(), let content = window.contentView else { return }
        func fields(in view: NSView) -> [NSTextField] {
            ((view as? NSTextField).map { [$0] } ?? []) + view.subviews.flatMap(fields)
        }
        // The one in the title's large type.
        guard let field = fields(in: content).first(where: { $0.isEditable && ($0.font?.pointSize ?? 0) > 16 })
        else { return }
        window.makeFirstResponder(field)
        (field.currentEditor() as? NSTextView)?.insertText(text, replacementRange: NSRange(location: NSNotFound, length: 0))
    }

    /// Which sidebar row is shown, by kind; never a folder's name.
    @MainActor
    private static func showing(_ model: AppModel) -> String {
        switch model.section {
        case .allLogins?: "All Logins"
        case .folder?: "a folder"
        case nil: "nothing"
        case let other?: String(describing: other).components(separatedBy: "(").first ?? ""
        }
    }

    /// The toolbar search field's editor, while it's being typed in.
    @MainActor
    private static func searchEditor() -> NSTextView? {
        guard let window = mainWindow(), let field = ToolbarSearch.searchItem(in: window)?.searchField
        else { return nil }
        return field.currentEditor() as? NSTextView
    }

    /// How many characters the toolbar search field has, when it isn't being typed in.
    @MainActor
    private static func searchFieldLength() -> Int {
        mainWindow().flatMap { ToolbarSearch.searchItem(in: $0)?.searchField.stringValue.count } ?? -1
    }

    /// Types into the toolbar search field, which has the focus, as a person would.
    @MainActor
    private static func typeInSearch(_ text: String) {
        searchEditor()?.insertText(text, replacementRange: NSRange(location: NSNotFound, length: 0))
    }

    /// Replaces what's typed in the toolbar's search field, as a person would.
    @MainActor
    private static func retypeSearch(_ text: String) {
        searchEditor()?.selectAll(nil)
        searchEditor()?.deleteBackward(nil)
        typeInSearch(text)
    }

    /// Clicks a sidebar row: the sidebar takes the focus and the row is selected.
    @MainActor
    private static func clickInSidebar(_ section: AppModel.Section, _ model: AppModel) {
        func tables(in view: NSView) -> [NSTableView] {
            ((view as? NSTableView).map { [$0] } ?? []) + view.subviews.flatMap(tables)
        }
        guard let window = mainWindow(), let content = window.contentView,
              let sidebar = tables(in: content).first(where: { $0.convert($0.bounds, to: nil).minX < 100 })
        else { return }
        window.makeFirstResponder(sidebar)
        model.selectInSidebar([section])
    }

    /// With `-shuffleFolders [seed]`, opens, closes and moves folders, scrolls the sidebar and
    /// locks and unlocks at random, for about a minute, and prints each time a row is left
    /// drawn at another depth's indent (`wrongIndents`), with what was done just before.
    @MainActor
    private static func shuffleFolders(_ model: AppModel) async {
        struct Dice: RandomNumberGenerator {
            var state: UInt64
            mutating func next() -> UInt64 {
                state &+= 0x9E37_79B9_7F4A_7C15
                var z = state
                z = (z ^ (z >> 30)) &* 0xBF58_476D_1CE4_E5B9
                z = (z ^ (z >> 27)) &* 0x94D0_49BB_1331_11EB
                return z ^ (z >> 31)
            }
        }
        let arguments = CommandLine.arguments
        let seed = arguments.firstIndex(of: "-shuffleFolders").flatMap { arguments.dropFirst($0 + 1).first }.flatMap(UInt64.init) ?? 1
        var dice = Dice(state: seed)
        func say(_ line: String) { print(line); fflush(stdout) }
        try? await Task.sleep(for: .seconds(2))
        say("start: \(wrongIndents(model) ?? "right"), window \(mainWindow() != nil)")
        if arguments.contains("-smallTree") {
            model.showDemoFolders([
                "Work", "Work / Clients", "Work / Clients / Acme", "Work / Clients / Birch", "Work / Ops",
                "Home", "Home / Bank", "Lab", "Lab / Servers", "Lab / Servers / Edge", "Zed",
            ])
            if let window = mainWindow(), let screen = window.screen {
                window.setFrame(screen.visibleFrame.insetBy(dx: 4, dy: 4), display: true)
            }
            try? await Task.sleep(for: .seconds(1))
            say("small tree: \(wrongIndents(model) ?? "right")")
        }
        var found = 0, unopened = 0, pictures = 0
        func act() async -> String {
            let parents = Set(model.folders.flatMap { name -> [String] in
                let parts = name.components(separatedBy: FolderNode.separator)
                return (1..<max(parts.count, 1)).map { parts.prefix($0).joined(separator: FolderNode.separator) }
            }).sorted()
            switch Int.random(in: 0..<14, using: &dice) {
            case 0..<3:
                guard let folder = parents.randomElement(using: &dice) else { return "nothing" }
                let open = !model.expandedFolders.contains(folder)
                model.setFolder(folder, expanded: open)
                return "\(open ? "opened" : "closed") \(folder)"
            case 3..<7:
                // As a click on its triangle does, now and then with ⌥.
                guard let folder = parents.randomElement(using: &dice) else { return "nothing" }
                let open = !model.expandedFolders.contains(folder), all = Int.random(in: 0..<4, using: &dice) == 0
                withAnimation(.folders) { model.open(folder, open, all: all) }
                return "clicked \(folder) \(open ? "open" : "closed")\(all ? " with all inside" : "")"
            case 7..<11:
                let into = Int.random(in: 0..<3, using: &dice) == 0 ? nil : model.folders.randomElement(using: &dice)
                guard let folder = model.folders.filter({ model.canMove(folder: $0, into: into) }).randomElement(using: &dice)
                else { return "nothing" }
                model.demoMoveGap = .milliseconds([0, 20, 150][Int.random(in: 0..<3, using: &dice)])
                await model.move(folder: folder, into: into)
                return "moved \(folder) into \(into ?? "the top")"
            case 11:
                wheelSidebar(lines: Bool.random(using: &dice) ? 9 : -9, times: 3)
                return "scrolled"
            case 12:
                guard let folder = model.folders.randomElement(using: &dice) else { return "nothing" }
                model.selectInSidebar([.folder(folder)])
                return "selected \(folder)"
            default:
                model.showDemoLocked()
                try? await Task.sleep(for: .seconds(0.5))
                model.showDemoUnlocked()
                return "locked and unlocked"
            }
        }
        let end = Date().addingTimeInterval(55)
        var step = 0
        while Date() < end, found < 5 {
            step += 1
            // Now and then several at once, their slides overlapping.
            var did = [await act()]
            if step % 3 == 0 {
                for _ in 0..<2 {
                    try? await Task.sleep(for: .seconds(0.12))
                    did.append(await act())
                }
            }
            try? await Task.sleep(for: .seconds(0.6))
            guard let wrong = wrongIndents(model) else { continue }
            if wrong.contains(" rows, not ") {
                unopened += 1
                if unopened <= 3 {
                    say("step \(step), \(did.joined(separator: ", ")): \(wrong)\n   open: \(model.expandedFolders.sorted())")
                    if let window = mainWindow() {
                        save(window, to: FileManager.default.temporaryDirectory.appending(path: "unopened-\(seed)-\(unopened).png"))
                    }
                }
                if !wrong.contains(";") { continue }
            }
            found += 1
            try? await Task.sleep(for: .seconds(1))
            say("step \(step), \(did.joined(separator: ", ")): \(wrong)\n   a second later: \(wrongIndents(model) ?? "right again")")
            if pictures < 3, let window = mainWindow() {
                pictures += 1
                save(window, to: FileManager.default.temporaryDirectory.appending(path: "wrong-indent-\(seed)-\(pictures).png"))
            }
        }
        say("\(step) steps, \(unopened) with folders not opened")
        say("done, seed \(seed): \(found) times wrong")
        exit(0)
    }

    /// What's wrong with the sidebar's rows, or nil: a row drawn further in or out than its
    /// depth says, or left behind; or its rows not being the folders the app has open.
    @MainActor
    static func wrongIndents(_ model: AppModel) -> String? {
        guard let outline = sidebarTable() as? NSOutlineView else { return nil }
        var rows: [(name: String, depth: Int)] = ["All Logins", "Shared with Me", "To Change", "Recently Deleted", "Archive"]
            .map { ($0, 0) }
        func walk(_ nodes: [FolderNode], _ depth: Int) {
            for node in nodes {
                rows.append((node.name, depth))
                if !node.children.isEmpty, model.expandedFolders.contains(node.id) { walk(node.children, depth + 1) }
            }
        }
        if model.showsArchivedFolders {
            walk(model.archivedFolderRoots.map { FolderNode.subtree($0, in: model.folders) }, 1)
        }
        rows += [("Password Health", 0), ("Folders", 0)]
        walk(FolderNode.tree(model.foldersInUse), 0)
        rows += [("No Folder", 0), ("New Folder", 0), ("Team", -1), ("People", 0), ("Groups", 0)]
        var wrong: [String] = []
        if rows.count != outline.numberOfRows {
            wrong.append("\(outline.numberOfRows) rows, not \(rows.count)")
        }
        let base = outline.frameOfCell(atColumn: 0, row: 0).minX
        for row in 0..<outline.numberOfRows {
            guard let cell = outline.view(atColumn: 0, row: row, makeIfNecessary: false) else { continue }
            let drawn = cell.convert(cell.bounds, to: outline).minX
            let laidOut = outline.frameOfCell(atColumn: 0, row: row).minX
            // Not a section's heading, which AppKit places its own way.
            if outline.rowView(atRow: row, makeIfNecessary: false)?.isGroupRowStyle == true { continue }
            let name = rows.count == outline.numberOfRows ? rows[row].name : "row \(row)"
            if abs(drawn - laidOut) > 0.5 { wrong.append("\(name) drawn at \(drawn), laid out at \(laidOut)") }
            if abs(laidOut - base) > 0.5 { wrong.append("\(name) laid out at \(laidOut), not \(base)") }
        }
        // Views left behind, for no row.
        let strays = outline.subviews.compactMap { $0 as? NSTableRowView }.filter { outline.row(for: $0) < 0 && !$0.isHidden }
        if !strays.isEmpty { wrong.append("\(strays.count) row views left behind") }
        // Where each row's icon is drawn, from a picture: stepped in by its depth.
        if rows.count == outline.numberOfRows, let frame = outline.window?.contentView?.superview,
           let picture = frame.bitmapImageRepForCachingDisplay(in: frame.bounds) {
            frame.cacheDisplay(in: frame.bounds, to: picture)
            let scale = CGFloat(picture.pixelsWide) / frame.bounds.width
            var offsets: [(name: String, offset: Int)] = []
            for row in 0..<outline.numberOfRows
            where outline.rowView(atRow: row, makeIfNecessary: false)?.isGroupRowStyle == false && outline.rect(ofRow: row).height < 30 {
                let rect = outline.convert(outline.rect(ofRow: row), to: frame)
                guard outline.visibleRect.contains(outline.rect(ofRow: row).insetBy(dx: 0, dy: 1)) else { continue }
                let left = outline.convert(CGPoint(x: outline.frameOfCell(atColumn: 0, row: row).minX, y: 0), to: frame).x
                let top = frame.isFlipped ? rect.minY : frame.bounds.height - rect.maxY
                // Past the triangle, which has 9 points before the icon to itself.
                let depth = CGFloat(rows[row].depth) * 13 + 9
                let paper = picture.colorAt(x: Int((left + depth + 0.5) * scale), y: Int((top + 3) * scale))?.redComponent ?? 1
                let ink = (0..<Int(34 * scale)).first { column in
                    (Int((top + 6) * scale)..<Int((top + rect.height - 6) * scale)).contains { y in
                        abs((picture.colorAt(x: Int((left + depth) * scale) + column, y: y)?.redComponent ?? paper) - paper) > 0.12
                    }
                }
                offsets.append((rows.count == outline.numberOfRows ? rows[row].name : "row \(row)", ink ?? -1))
            }
            let usual: Int = Dictionary(grouping: offsets.map(\.offset), by: { $0 })
                .max(by: { $0.value.count < $1.value.count })?.key ?? 0
            wrong += offsets.filter {
                // Not New Folder's plus, narrower than the rest.
                $0.name != "New Folder" && ($0.offset < usual - Int(2 * scale) || $0.offset > usual + Int(5 * scale))
            }.map { "\($0.name)'s icon drawn \(CGFloat($0.offset - usual) / scale) further in" }
        }
        return wrong.isEmpty ? nil : wrong.prefix(8).joined(separator: "; ")
    }

    /// The sidebar's table.
    @MainActor
    private static func sidebarTable() -> NSTableView? {
        func tables(in view: NSView) -> [NSTableView] {
            ((view as? NSTableView).map { [$0] } ?? []) + view.subviews.flatMap(tables)
        }
        return (mainWindow()?.contentView.map(tables) ?? []).first { $0.convert($0.bounds, to: nil).minX < 100 }
    }

    /// Presses Return in a table, as a person would with it focused: its primary action.
    @MainActor
    private static func pressReturn(in table: NSTableView?) {
        guard let table, let window = table.window,
              let event = NSEvent.keyEvent(
                with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0,
                windowNumber: window.windowNumber, context: nil, characters: "\r",
                charactersIgnoringModifiers: "\r", isARepeat: false, keyCode: 36)
        else { return }
        table.keyDown(with: event)
    }

    /// Presses Return with modifiers through the app, as the keyboard would.
    @MainActor
    private static func pressReturnThroughApp(_ modifiers: NSEvent.ModifierFlags) {
        guard let window = mainWindow(),
              let event = NSEvent.keyEvent(
                with: .keyDown, location: .zero, modifierFlags: modifiers, timestamp: 0,
                windowNumber: window.windowNumber, context: nil, characters: "\r",
                charactersIgnoringModifiers: "\r", isARepeat: false, keyCode: 36)
        else { return }
        NSApp.sendEvent(event)
    }

    /// The sidebar rows that take dropped logins, top to bottom in the demo.
    /// A sidebar row that takes drops: the Folders heading, a folder's row, or No Folder.
    enum DropRow {
        case heading, folder(String), noFolder
        static let production = DropRow.folder("Production")
        static let databases = DropRow.folder("Production / Databases")
    }

    /// Drags logins over a sidebar row that takes them, as AppKit hands a drag to it, and lets
    /// go if `drop`.
    @MainActor
    private static func drag(
        _ ids: [String], over row: DropRow, _ model: AppModel, drop: Bool = false
    ) {
        let dragged = model.startDragging(logins: ids)
        fakeDrag((try? JSONEncoder().encode(dragged)) ?? Data(), as: .keysteadLogins, over: row, model, drop: drop)
    }

    /// Drags a folder over a sidebar row, as AppKit hands a drag to it, and lets go if `drop`.
    @MainActor
    private static func dragFolder(
        _ folder: String, over row: DropRow, _ model: AppModel, drop: Bool = false
    ) {
        let dragged = model.startDragging(folder: folder)
        fakeDrag((try? JSONEncoder().encode(dragged)) ?? Data(), as: .keysteadFolder, over: row, model, drop: drop)
    }

    @MainActor
    private static func fakeDrag(
        _ data: Data, as kind: UTType, over row: DropRow, _ model: AppModel, drop: Bool
    ) {
        func targets(in view: NSView) -> [NSView] {
            let registered = view.registeredDraggedTypes
            let takes = (registered.contains(.init("public.data"))
                || registered.contains(.init(UTType.keysteadLogins.identifier))
                || registered.contains(.init(UTType.keysteadFolder.identifier)))
                && String(describing: type(of: view)).contains("DraggingDestination")
            return (takes ? [view] : []) + view.subviews.flatMap(targets)
        }
        // The rows that take drops, top to bottom: the heading, the folders shown, No Folder.
        var rows: [String] = ["heading"]
        func walk(_ nodes: [FolderNode]) {
            for node in nodes {
                rows.append(node.id)
                if !node.children.isEmpty && model.expandedFolders.contains(node.id) { walk(node.children) }
            }
        }
        walk(FolderNode.tree(model.foldersInUse))
        rows.append("no folder")
        let wanted: String = switch row {
        case .heading: "heading"
        case .folder(let name): name
        case .noFolder: "no folder"
        }
        guard let window = mainWindow(), let frame = window.contentView?.superview else { return }
        let found = targets(in: frame)
            .filter { $0.convert($0.bounds, to: nil).minX < 200 }
            .sorted { $0.convert($0.bounds, to: nil).minY > $1.convert($1.bounds, to: nil).minY }
        model.demoDropTargets = found.count
        guard let index = rows.firstIndex(of: wanted), index < found.count else { return }
        let target = found[index]
        let rect = target.convert(target.bounds, to: nil)
        // Near its right end, where only a whole-row target takes it.
        let info = FakeDrag(data: data, as: kind, at: NSPoint(x: rect.maxX - 4, y: rect.midY), in: window)
        guard let destination = target as NSDraggingDestination? else { return }
        _ = destination.draggingEntered?(info)
        _ = destination.draggingUpdated?(info)
        model.demoDropTaken = false
        if drop {
            if destination.prepareForDragOperation?(info) ?? true {
                model.demoDropTaken = destination.performDragOperation?(info) ?? false
            }
            destination.concludeDragOperation?(info)
        }
    }

    /// A drag from the list or the sidebar, as AppKit describes one to where it's dropped.
    private final class FakeDrag: NSObject, NSDraggingInfo {
        let draggingPasteboard: NSPasteboard
        let draggingLocation: NSPoint
        let draggingDestinationWindow: NSWindow?

        init(data: Data, as type: UTType, at point: NSPoint, in window: NSWindow) {
            draggingPasteboard = NSPasteboard(name: .init("io.github.elquimista.Keystead.snapshot-drag"))
            draggingPasteboard.clearContents()
            draggingPasteboard.setData(data, forType: .init(type.identifier))
            draggingLocation = point
            draggingDestinationWindow = window
        }

        var draggingSourceOperationMask: NSDragOperation { [.copy, .move, .generic] }
        var draggedImageLocation: NSPoint { draggingLocation }
        var draggedImage: NSImage? { nil }
        var draggingSource: Any? { nil }
        var draggingSequenceNumber: Int { 4242 }
        func slideDraggedImage(to screenPoint: NSPoint) {}
        var draggingFormation: NSDraggingFormation = .default
        var animatesToDestination = false
        var numberOfValidItemsForDrop = 1
        func enumerateDraggingItems(
            options enumOpts: NSDraggingItemEnumerationOptions = [], for view: NSView?,
            classes classArray: [AnyClass], searchOptions: [NSPasteboard.ReadingOptionKey: Any] = [:],
            using block: (NSDraggingItem, Int, UnsafeMutablePointer<ObjCBool>) -> Void
        ) {}
        var springLoadingHighlight: NSSpringLoadingHighlight { .none }
        func resetSpringLoading() {}
    }

    /// Presses Escape through the app, as the keyboard would: what watches the keys sees it.
    @MainActor
    private static func pressEscapeInApp() {
        guard let window = mainWindow(),
              let event = NSEvent.keyEvent(
                with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0,
                windowNumber: window.windowNumber, context: nil, characters: "\u{1b}",
                charactersIgnoringModifiers: "\u{1b}", isARepeat: false, keyCode: 53)
        else { return }
        NSApp.sendEvent(event)
    }

    /// Presses Escape in the main window, to whatever has the focus.
    @MainActor
    private static func pressEscape() {
        guard let window = mainWindow(),
              let event = NSEvent.keyEvent(
                with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0,
                windowNumber: window.windowNumber, context: nil, characters: "\u{1b}",
                charactersIgnoringModifiers: "\u{1b}", isARepeat: false, keyCode: 53)
        else { return }
        window.sendEvent(event)
    }

    /// Presses Return in the main window, for its default button.
    private static func pressReturn() {
        guard let window = mainWindow(),
              let event = NSEvent.keyEvent(
                with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0,
                windowNumber: window.windowNumber, context: nil, characters: "\r",
                charactersIgnoringModifiers: "\r", isARepeat: false, keyCode: 36)
        else { return }
        _ = window.performKeyEquivalent(with: event)
    }

    /// Presses ↓ in a table, as a person would with it focused.
    private static func pressDownArrow(in table: NSTableView?) {
        guard let table, let window = table.window,
            let event = NSEvent.keyEvent(
                with: .keyDown, location: .zero, modifierFlags: [.numericPad, .function],
                timestamp: 0, windowNumber: window.windowNumber, context: nil,
                characters: String(UnicodeScalar(NSDownArrowFunctionKey)!),
                charactersIgnoringModifiers: String(UnicodeScalar(NSDownArrowFunctionKey)!),
                isARepeat: false, keyCode: 125)
        else { return }
        table.keyDown(with: event)
    }

    /// The sidebar's outline: the leftmost list in the window.
    private static func sidebarOutline(in window: NSWindow?) -> NSOutlineView? {
        func outlines(in view: NSView) -> [NSOutlineView] {
            ((view as? NSOutlineView).map { [$0] } ?? []) + view.subviews.flatMap(outlines)
        }
        return (window?.contentView.map(outlines) ?? [])
            .min { $0.convert($0.bounds, to: nil).minX < $1.convert($1.bounds, to: nil).minX }
    }

    /// Scrolls the sidebar a fraction of the way down: 0 the top, 1 the bottom.
    private static func scrollSidebar(to fraction: CGFloat) {
        guard let outline = sidebarOutline(in: mainWindow()), let scroll = outline.enclosingScrollView
        else { return }
        let insets = scroll.contentInsets
        let top = -insets.top
        let bottom = max(top, outline.frame.height - scroll.contentView.bounds.height + insets.bottom)
        scroll.contentView.scroll(to: NSPoint(x: 0, y: top + (bottom - top) * fraction))
        scroll.reflectScrolledClipView(scroll.contentView)
    }

    /// Scrolls the sidebar with the mouse wheel, as a person would, `times` notches of
    /// `lines` each: negative goes down.
    private static func wheelSidebar(lines: Int32, times: Int) {
        guard let outline = sidebarOutline(in: mainWindow()) else { return }
        for _ in 0..<times {
            guard let cgEvent = CGEvent(
                scrollWheelEvent2Source: nil, units: .line, wheelCount: 1, wheel1: lines, wheel2: 0, wheel3: 0),
                let event = NSEvent(cgEvent: cgEvent)
            else { return }
            outline.scrollWheel(with: event)
        }
    }

    /// The sidebar's rows and the views drawing them: any row view not where its row is, or
    /// overlapping another, is a row left drawn where it no longer belongs.
    private static func sidebarRows(in window: NSWindow) -> String {
        guard let outline = sidebarOutline(in: window) else { return "  sidebar: no outline\n" }
        let rowViews = outline.subviews.compactMap { $0 as? NSTableRowView }.filter { !$0.isHidden && $0.alphaValue > 0 }
        var problems: [String] = []
        for view in rowViews {
            let row = outline.row(for: view)
            let expected = row >= 0 ? outline.rect(ofRow: row) : .null
            if row < 0 || abs(expected.minY - view.frame.minY) > 0.5 {
                problems.append("row view for row \(row) at y \(Int(view.frame.minY)), its row at \(row >= 0 ? String(Int(expected.minY)) : "none")")
            }
        }
        for (index, a) in rowViews.enumerated() {
            for b in rowViews[(index + 1)...] where a.frame.intersection(b.frame).height > 1 {
                problems.append("rows \(outline.row(for: a)) and \(outline.row(for: b)) overlap at y \(Int(a.frame.minY)) and \(Int(b.frame.minY))")
            }
        }
        let others = outline.subviews.filter { !($0 is NSTableRowView) && !$0.isHidden }
        for view in others {
            problems.append("other view \(type(of: view)) at y \(Int(view.frame.minY)), height \(Int(view.frame.height))")
        }
        let clip = outline.enclosingScrollView?.contentView.bounds ?? .zero
        return "  sidebar: \(outline.numberOfRows) rows, \(rowViews.count) row views, top at \(Int(clip.minY))"
            + (problems.isEmpty ? ", all in place\n" : "\n" + problems.map { "    \($0)\n" }.joined())
    }

    /// Scrolls the detail column's form to its foot.
    @MainActor
    private static func scrollDetailToEnd() {
        func all(in view: NSView) -> [NSScrollView] {
            ((view as? NSScrollView).map { [$0] } ?? []) + view.subviews.flatMap(all)
        }
        guard let content = mainWindow()?.contentView,
              let scroll = all(in: content).max(by: {
                  $0.convert($0.bounds, to: nil).minX < $1.convert($1.bounds, to: nil).minX
              }), let document = scroll.documentView
        else { return }
        document.scroll(NSPoint(x: 0, y: document.isFlipped ? document.bounds.maxY : 0))
    }

    /// Scrolls the middle list so `row` is its first below the toolbar, as a person might.
    private static func scrollMiddleList(toRow row: Int) {
        guard let table = middleTable(in: mainWindow()), let scroll = table.enclosingScrollView else { return }
        let y = table.rect(ofRow: row).minY - scroll.contentInsets.top
        scroll.contentView.scroll(to: NSPoint(x: 0, y: y))
        scroll.reflectScrolledClipView(scroll.contentView)
    }

    /// Presses a button of the main window's sheet or alert by its title, as a click would.
    private static func pressInSheet(_ title: String) {
        func buttons(in view: NSView) -> [NSButton] {
            (view as? NSButton).map { [$0] } ?? view.subviews.flatMap(buttons)
        }
        // The sheet on top: one a sheet put up asks over it.
        var sheet = mainWindow()?.attachedSheet
        while let over = sheet?.attachedSheet { sheet = over }
        guard let content = sheet?.contentView else { return }
        buttons(in: content).first { $0.title == title }?.performClick(nil)
    }

    private static func save(_ window: NSWindow, to url: URL) {
        // The frame view includes the title bar and toolbar; a borderless panel has only its
        // content view.
        guard let view = window.contentView?.superview ?? window.contentView,
            let bitmap = view.bitmapImageRepForCachingDisplay(in: view.bounds)
        else { return }
        view.cacheDisplay(in: view.bounds, to: bitmap)
        try? bitmap.representation(using: .png, properties: [:])?.write(to: url)
    }
}
#endif
