import AppKit
import SwiftUI

@main
struct KeysteadApp: App {
    @NSApplicationDelegateAdaptor(AppDelegate.self) private var appDelegate
    @State private var model: AppModel
    private let autoLock: AutoLock
    private let quickSearch: QuickSearch

    init() {
        let model = KeysteadApp.launchModel()
        _model = State(initialValue: model)
        autoLock = AutoLock(model: model)
        quickSearch = QuickSearch(model: model)
        #if DEBUG
        // Demo mode never asks GitHub.
        if !model.isDemo { model.updates.startAutomaticChecks() }
        #else
        model.updates.startAutomaticChecks()
        #endif
    }

    var body: some Scene {
        // The main window: setting up, browsing and adding logins, people and sharing.
        Window(appName, id: MainWindow.id) {
            MainView(model: model)
            #if DEBUG
                .task { await DebugSnapshots.runIfRequested(model) }
                .task { await DebugMeasure.runIfRequested(model) }
                .task { await DebugConnection.runIfRequested() }
            #endif
        }
        .defaultSize(width: 970, height: 580)
        .commands { AppCommands(model: model) }

        // Quick access from the menu bar: search and copy without opening the window.
        MenuBarExtra {
            PanelView(model: model)
        } label: {
            // Debug builds ("Keystead Dev") show a dot on the icon, so the two are easy to
            // tell apart when both are running. Both are template images, so macOS tints
            // them to match the menu bar.
            #if DEBUG
            Image("MenuBarIcon-Dev")
            #else
            Image("MenuBarIcon")
            #endif
        }
        .menuBarExtraStyle(.window)

        Settings {
            SettingsView(model: model)
        }
    }
}

extension KeysteadApp {
    /// The model to start with. Debug builds launched with `-demo` get made-up data.
    @MainActor
    static func launchModel() -> AppModel {
        #if DEBUG
        let arguments = CommandLine.arguments
        if let index = arguments.firstIndex(of: "-demo") {
            let variant = arguments.dropFirst(index + 1).first
            return AppModel.demo(alone: variant == "alone", big: variant == "big")
        }
        #endif
        return AppModel()
    }
}

enum MainWindow {
    static let id = "main"
}

/// "Keystead", or "Keystead Dev" for Debug builds.
let appName = Bundle.main.object(forInfoDictionaryKey: "CFBundleDisplayName") as? String ?? "Keystead"

final class AppDelegate: NSObject, NSApplicationDelegate {
    func applicationWillFinishLaunching(_ notification: Notification) {
        DockIcon.applyPreference()
    }

    /// Closing the window leaves Keystead running in the menu bar.
    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool {
        false
    }
}

/// Whether Keystead shows in the Dock and the app switcher. It does by default; people
/// who only want the menu bar icon can turn that off in Settings.
enum DockIcon {
    static let preferenceKey = "showInDock"

    static var isShown: Bool {
        UserDefaults.standard.object(forKey: preferenceKey) as? Bool ?? true
    }

    @MainActor
    static func applyPreference() {
        NSApp.setActivationPolicy(isShown ? .regular : .accessory)
    }
}

/// Menu commands for the main window.
private struct AppCommands: Commands {
    /// The sidebar's rows in its order, for ⌘1 to ⌘7.
    private static let sidebarRows: [(title: String, section: AppModel.Section)] = [
        ("All Logins", .allLogins),
        ("Shared with Me", .sharedWithMe),
        ("To Change", .toChange),
        ("Recently Deleted", .recentlyDeleted),
        ("Password Health", .health),
        ("People", .people),
        ("Groups", .groups),
    ]

    let model: AppModel

    var body: some Commands {
        CommandGroup(after: .appInfo) {
            Button("Check for Updates\u{2026}") { Task { await model.updates.checkFromMenu() } }
                .disabled(model.updates.isChecking)
        }
        CommandGroup(replacing: .newItem) {
            // In the list shown, as + adds it; in All Logins where it can't go there.
            Button("New Login") { model.startNewLoginHere() }
                .keyboardShortcut("n")
                .disabled(model.phase != .unlocked)
            Button("New Folder…") { model.sheet = .newFolder(inside: nil) }
                .keyboardShortcut("n", modifiers: [.command, .shift])
                .disabled(model.phase != .unlocked)
            Divider()
            Button("Import from Passbolt or KeePass…") {
                if let file = chooseFileToImport() { model.sheet = .importLogins(file) }
            }
                .disabled(model.phase != .unlocked)
            Button("Export Logins…") { model.sheet = .exportLogins }
                .disabled(model.phase != .unlocked)
        }
        // As in Reminders: the toolbar's search field, after Select All.
        CommandGroup(after: .pasteboard) {
            Divider()
            Button("Find") { ToolbarSearch.begin() }
                .keyboardShortcut("f")
                .disabled(model.phase != .unlocked || model.sheet != nil)
        }
        // The sidebar's rows, numbered in its order; folders, which come and go, aren't.
        CommandGroup(before: .sidebar) {
            ForEach(Array(Self.sidebarRows.enumerated()), id: \.offset) { index, row in
                // As a click on the row: a login being edited is left, asking first.
                Button(row.title) { model.selectInSidebar([row.section]) }
                    .keyboardShortcut(KeyEquivalent(Character(String(index + 1))))
                    .disabled(model.phase != .unlocked)
            }
            Divider()
        }
        CommandMenu("Login") {
            let item = model.selectedItem
            Button("Copy \(item?.passwordName ?? "Password")") {
                if let item { Task { await model.copyPassword(of: item) } }
            }
            .disabled(item == nil)
            Button("Copy Username") {
                if let item { model.copyUsername(of: item) }
            }
            .keyboardShortcut("c", modifiers: [.command, .shift])
            .disabled(item?.username.isEmpty ?? true)
            Button("Copy One-Time Code") {
                if let item { Task { await model.copyOneTimeCode(of: item) } }
            }
            .keyboardShortcut("c", modifiers: [.command, .option])
            .disabled(!(item?.hasOneTimeCode ?? false))
            Divider()
            Button("Edit") {
                if let item { model.startEditing(item) }
            }
            .keyboardShortcut("e")
            .disabled(item == nil || item?.role == .view || model.editingItemID != nil)
            Button(item?.role == .manage || item == nil ? "Share…" : "Access…") {
                if let item { model.sheet = .shareLogin(item) }
            }
            .disabled(item == nil)
            Button("History…") {
                if let item { model.sheet = .history(item) }
            }
            .keyboardShortcut("y")
            .disabled(item == nil || item?.role == .view)
            Button("Move To…") {
                if let item { model.sheet = .moveLogin(item) }
            }
            .disabled(item.map { !model.canMove($0) } ?? true)
            Divider()
            if model.selectedItems.count > 1 {
                let several = model.selectedItems
                Button(AppModel.deleteLoginsTitle(several)) {
                    model.sheet = .deleteLogins(several)
                }
                .disabled(several.allSatisfy { $0.role == .view })
            } else {
                Button("Delete…") {
                    if let item { model.sheet = .deleteLogin(item) }
                }
                .disabled(item == nil || item?.role == .view)
            }
        }
        CommandMenu("Vault") {
            Button("Sync") { Task { await model.refresh() } }
                .keyboardShortcut("r")
                .disabled(model.phase != .unlocked)
            Button("Lock") { model.lock() }
                .keyboardShortcut("l", modifiers: [.command, .shift])
                .disabled(model.phase != .unlocked)
            Divider()
            Button("Sign Out…") { model.sheet = .signOut }
                .disabled(model.phase != .unlocked)
        }
    }
}
