import AppKit
import SwiftUI

@main
struct KeysteadApp: App {
    @NSApplicationDelegateAdaptor(AppDelegate.self) private var appDelegate
    @State private var model: AppModel
    private let autoLock: AutoLock
    private let quickSearch: QuickSearch
    private let kitAlerts: KitAlerts

    init() {
        let model = KeysteadApp.launchModel()
        _model = State(initialValue: model)
        autoLock = AutoLock(model: model)
        quickSearch = QuickSearch(model: model)
        kitAlerts = KitAlerts(model: model)
        kitAlerts.start()
        #if DEBUG
        if KitAlerts.testRequested { kitAlerts.postTest() }
        #endif
        #if DEBUG
        // Demo mode never asks GitHub; a test server, named with -updateFeed, it may.
        if !model.isDemo || CommandLine.arguments.contains("-updateFeed") { model.updates.start() }
        #else
        model.updates.start()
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
            return AppModel.demo(alone: variant == "alone", big: variant == "big", manyFolders: variant == "folders")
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
    /// The sidebar's rows in its order, for ⌘1 to ⌘8.
    private static let sidebarRows: [(title: String, section: AppModel.Section)] = [
        ("All Logins", .allLogins),
        ("Shared with Me", .sharedWithMe),
        ("To Change", .toChange),
        ("Recently Deleted", .recentlyDeleted),
        ("Archive", .archive),
        ("Password Health", .health),
        ("People", .people),
        ("Groups", .groups),
    ]

    let model: AppModel

    var body: some Commands {
        CommandGroup(after: .appInfo) {
            Button("Check for Updates\u{2026}") { model.updates.checkForUpdates() }
                .disabled(!model.updates.canCheck)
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
            // Named for what it brings in, as Export Logins… and Passwords' Import Passwords…
            // are; the Open panel says which files it takes.
            Button("Import Logins…") {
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
        // Back and Forward through the logins shown, as System Settings' View menu has them;
        // then the sidebar's rows, numbered in its order; folders, which come and go, aren't.
        CommandGroup(before: .sidebar) {
            Button("Back") { model.goBack() }
                .keyboardShortcut("[")
                .disabled(!model.canGoBack)
            Button("Forward") { model.goForward() }
                .keyboardShortcut("]")
                .disabled(!model.canGoForward)
            Divider()
            ForEach(Array(Self.sidebarRows.enumerated()), id: \.offset) { index, row in
                // As a click on the row: a login being edited is left, asking first.
                Button(row.title) { model.selectInSidebar([row.section]) }
                    .keyboardShortcut(KeyEquivalent(Character(String(index + 1))))
                    .disabled(model.phase != .unlocked)
            }
            Divider()
        }
        CommandMenu("Login") {
            // The same items as a login's right-click menu (see LoginMenuItems).
            LoginMenuItems(
                model: model, logins: model.selectedItem.map { [$0] } ?? model.selectedItems,
                inMenuBar: true)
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
