import AppKit
import SwiftUI

struct SettingsView: View {
    /// The sheets the Account tab opens, in the Settings window itself.
    enum AccountSheet: String, Identifiable {
        case recoveryKit, changeKit, newKit, signOut, keysteadPassword
        var id: String { rawValue }
    }

    enum Tab: String {
        case general, security, account, updates
    }

    /// Where the last tab chosen is kept, so Settings opens on it again.
    static let tabKey = "SettingsTab"

    let model: AppModel
    @AppStorage(DockIcon.preferenceKey) private var showInDock = true
    @AppStorage(AutoLock.minutesKey) private var autoLockMinutes = AutoLock.defaultMinutes
    @AppStorage(QuickSearchShortcut.preferenceKey)
    private var shortcut = QuickSearchShortcut.standard
    @AppStorage(SettingsView.tabKey) private var tab = Tab.general
    /// macOS refused the chosen shortcut, usually because another app has it.
    @State private var shortcutTaken = false
    @State private var sheet: AccountSheet?
    @State private var confirmingMacPassword = false
    @State private var unlockProblem: String?

    var body: some View {
        TabView(selection: $tab) {
            Form {
                Section {
                    Picker("Quick search shortcut", selection: $shortcut) {
                        ForEach(QuickSearchShortcut.allCases) { Text($0.label).tag($0) }
                    }
                } footer: {
                    SettingsFooter(
                        shortcutTaken
                            ? "Another app already uses that shortcut. Choose a different one."
                            : "Opens a search box over any app: type, then press Return to copy the "
                                + "password, Shift-Return for the username, or Option-Return for the "
                                + "one-time code.",
                        color: shortcutTaken ? .orange : nil)
                }
                Section {
                    Toggle("Show \(appName) in the Dock", isOn: $showInDock)
                } footer: {
                    SettingsFooter("When this is off, \(appName) lives only in the menu bar. Open its "
                        + "window from the menu bar icon.")
                }
            }
            .settingsTab()
            .tabItem { Label("General", systemImage: "gearshape") }
            .tag(Tab.general)

            Form {
                Section {
                    LabeledContent("Unlock with") {
                        Text(unlockLabel)
                    }
                    HStack {
                        Spacer()
                        if model.unlockSetting == .macPassword {
                            Button("Use a \(appName) Password…") { sheet = .keysteadPassword }
                        } else {
                            Button("Use Mac Password Instead…") { confirmingMacPassword = true }
                            Button("Change Password…") { sheet = .keysteadPassword }
                        }
                    }
                } footer: {
                    SettingsFooter(unlockProblem ?? unlockFooter, color: unlockProblem == nil ? nil : .orange)
                }
                .confirmationDialog(
                    "Unlock with your Mac password again?", isPresented: $confirmingMacPassword
                ) {
                    Button("Use Mac Password") {
                        Task {
                            do {
                                unlockProblem = nil
                                try await model.useMacPassword()
                            } catch {
                                unlockProblem = describe(error)
                            }
                        }
                    }
                } message: {
                    Text("Remote-access apps that can type your Mac password could unlock \(appName) "
                        + "with it again.")
                }
                Section {
                    Picker("Lock after not using \(appName) for", selection: $autoLockMinutes) {
                        ForEach(AutoLock.choices, id: \.self) { minutes in
                            Text(AutoLock.label(minutes))
                                .tag(minutes)
                        }
                    }
                } footer: {
                    SettingsFooter("Counted from your last click or key press in \(appName), whatever "
                        + "you do in other apps, so its keys don't stay in memory while you work "
                        + "elsewhere. It also locks as soon as the screen locks or the Mac sleeps, "
                        + "and then clears the clipboard if it still holds a password \(appName) "
                        + "copied. Only when the screen locks leaves it to the screen lock set in "
                        + "Lock Screen settings.")
                }
            }
            .settingsTab()
            .tabItem { Label("Security", systemImage: "lock") }
            .tag(Tab.security)

            AccountSettings(model: model, sheet: $sheet)
                .settingsTab()
                .tabItem { Label("Account", systemImage: "person.crop.circle") }
                .tag(Tab.account)

            UpdateSettings(updates: model.updates)
                .settingsTab()
                .tabItem { Label("Updates", systemImage: "arrow.down.circle") }
                .tag(Tab.updates)
        }
        .sheet(item: $sheet) { sheet in
            Group {
                switch sheet {
                case .recoveryKit:
                    RecoveryKitSheet(model: model, afterSetup: false)
                case .changeKit:
                    ChangeKitSheet(model: model)
                case .newKit:
                    RecoveryKitSheet(model: model, afterSetup: false, newKit: true)
                case .signOut:
                    SignOutSheet(model: model) { self.sheet = .recoveryKit }
                case .keysteadPassword:
                    KeysteadPasswordSheet(model: model)
                }
            }
            .windowFollowsHeight()
        }
        .onChange(of: shortcut) {
            shortcutTaken = QuickSearch.shared?.applyShortcut() == false
        }
        .onChange(of: showInDock) {
            DockIcon.applyPreference()
            // Changing the Dock setting deactivates the app; keep this window in front.
            NSApp.activate()
        }
        .onAppear { NSApp.activate() }
        #if DEBUG
        .onChange(of: model.demoSettingsSheet) { sheet = model.demoSettingsSheet }
        #endif
    }
}

extension SettingsView {
    private var unlockLabel: String {
        switch model.unlockSetting {
        case .macPassword: "Touch ID or your Mac password"
        case .keysteadPassword(touchID: true): "Touch ID or your \(appName) password"
        case .keysteadPassword(touchID: false): "Your \(appName) password"
        }
    }

    private var unlockFooter: String {
        switch model.unlockSetting {
        case .macPassword:
            "Over a remote connection, the remote-access app can type your Mac password for "
                + "you, so anyone in control of the computer you connect from could unlock "
                + "\(appName). A \(appName) password only you know unlocks it instead."
        case .keysteadPassword(let touchID):
            "Your Mac password doesn't unlock \(appName), or export, show your Recovery Kit or "
                + "sign out: "
                + (touchID
                    ? "Touch ID does at the Mac, and the \(appName) password over a remote "
                        + "connection."
                    : "the \(appName) password does. Set up Touch ID, then change the password, "
                        + "to use Touch ID too.")
                + (model.signInAsksForMacPassword
                    ? " For now macOS still asks for the Mac password when \(appName) signs in "
                        + "to your team's server, which opens nothing on its own. The next time "
                        + "\(appName) is unlocked, it gives this Mac a sign-in key that stops "
                        + "that, once your server is on 0.22.0 or later."
                    : "")
        }
    }
}

extension View {
    /// A Settings tab: a grouped form as tall as what's in it, with the window gliding to
    /// fit each tab as AppKit's preference windows do.
    fileprivate func settingsTab() -> some View {
        formStyle(.grouped)
            .scrollDisabled(true)
            .frame(width: 500)
            .windowFollowsHeight()
    }
}

/// Which version this is, whether a newer one is out, and checking on its own: the app's
/// own Software Update.
private struct UpdateSettings: View {
    let updates: Updates

    var body: some View {
        Form {
            Section {
                LabeledContent {
                    if updates.isChecking {
                        ProgressView()
                            .controlSize(.small)
                    } else if updates.available != nil {
                        Button("Install\u{2026}") { updates.checkForUpdates() }
                            .help("See what changed, then download and install it; \(appName) relaunches")
                    } else {
                        Button("Check Now") { updates.checkForUpdates() }
                            .disabled(!updates.canCheck)
                    }
                } label: {
                    status
                }
                Toggle("Check for updates automatically", isOn: Binding(
                    get: { updates.checksAutomatically }, set: { updates.setChecksAutomatically($0) }))
                Toggle("Download and install updates automatically", isOn: Binding(
                    get: { updates.installsAutomatically }, set: { updates.setInstallsAutomatically($0) }))
                    .disabled(!updates.checksAutomatically)
            } header: {
                PageHeader(title: appName, subtitle: "Version \(Updates.current)") {
                    Image(nsImage: NSApp.applicationIconImage)
                        .resizable()
                        .frame(width: 52, height: 52)
                        .padding(-4)
                }
            } footer: {
                SettingsFooter("Once a day, \(appName) asks GitHub whether a newer release is out, "
                    + "sending only its version. An update is installed only if it's signed with "
                    + "\(appName)'s release key and by the same developer as this copy. Installed "
                    + "automatically, it's downloaded in the background and installed when "
                    + "\(appName) quits.")
            }
        }
    }

    /// What the last check found, as System Settings' Software Update says it.
    @ViewBuilder
    private var status: some View {
        if updates.isChecking {
            Text("Checking for updates\u{2026}")
            Text("Asking GitHub for the latest release.")
        } else if let update = updates.available {
            Text("\(appName) \(update) is available")
            Text("Install\u{2026} shows what changed.")
        } else if let failure = updates.failure {
            Text("Couldn't check for updates")
            Text(failure)
                .foregroundStyle(.orange)
        } else if let lastChecked = updates.lastChecked {
            Text("\(appName) is up to date")
            // Kept current while the tab is open.
            TimelineView(.periodic(from: .now, by: 30)) { context in
                Text(context.date.timeIntervalSince(lastChecked) < 60
                    ? "Checked just now."
                    : "Checked \(lastChecked, format: .relative(presentation: .named)).")
            }
        } else {
            Text("Not checked yet")
        }
    }
}

/// A note under a Settings section, reading from the left.
private struct SettingsFooter: View {
    let text: String
    var color: Color?

    init(_ text: String, color: Color? = nil) {
        self.text = text
        self.color = color
    }

    var body: some View {
        Text(text)
            .font(.caption)
            .foregroundStyle(color.map { AnyShapeStyle($0) } ?? AnyShapeStyle(.secondary))
            .frame(maxWidth: .infinity, alignment: .leading)
            .multilineTextAlignment(.leading)
            .fixedSize(horizontal: false, vertical: true)
    }
}

private struct AccountSettings: View {
    let model: AppModel
    @Binding var sheet: SettingsView.AccountSheet?

    var body: some View {
        Form {
            if let identity = model.identity {
                Section {
                    LabeledContent("Server", value: identity.server)
                    if !identity.privateConnection {
                        Label("Not private: anyone on your network can read and change what "
                            + "\(appName) sends to an http:// address.",
                              systemImage: "lock.open.fill")
                            .foregroundStyle(.orange)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    LabeledContent("Fingerprint") {
                        Text(identity.fingerprint)
                            .font(.system(.body, design: .monospaced))
                            .textSelection(.enabled)
                    }
                } header: {
                    PageHeader(
                        title: identity.name,
                        subtitle: "\(identity.isOwner ? "Owner" : "Member") of \(host(identity.server))"
                    ) {
                        MyPicture(model: model, size: 44)
                    }
                } footer: {
                    SettingsFooter("Your fingerprint proves your keys are yours. Read it out when "
                        + "someone checks it, in person or on a call.")
                }
                Section {
                    ActionRow(title: "Recovery Kit", button: "Show\u{2026}") { sheet = .recoveryKit }
                    if let change = model.kitChange, change.here {
                        ActionRow(title: "New Recovery Kit", button: "Show\u{2026}") { sheet = .newKit }
                    } else if model.kitChange == nil {
                        ActionRow(title: "Change Recovery Kit", button: "Change\u{2026}") { sheet = .changeKit }
                    }
                    ActionRow(title: "Sign out of this Mac", button: "Sign Out\u{2026}") { sheet = .signOut }
                } footer: {
                    SettingsFooter("Your Recovery Kit brings your account back on a new Mac if this "
                        + "one is lost. If someone may have seen it, change it: the old one stops "
                        + "working. Signing out makes this Mac forget your account.")
                }
            } else {
                Text(model.phase == .welcome
                    ? "\(appName) isn't set up on this Mac yet."
                    : "Unlock \(appName) to see your account.")
                    .foregroundStyle(.secondary)
            }
        }
    }
}
