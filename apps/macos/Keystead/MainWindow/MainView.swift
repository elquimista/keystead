import AppKit
import SwiftUI

/// The main window. What it shows follows the app's phase.
struct MainView: View {
    @Bindable var model: AppModel

    var body: some View {
        Group {
            switch model.phase {
            case .welcome:
                WelcomeView(model: model)
            case .working(let what):
                VStack(spacing: 18) {
                    Image(nsImage: NSApp.applicationIconImage)
                        .resizable()
                        .frame(width: 64, height: 64)
                    ProgressView(what)
                        .controlSize(.small)
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            case .locked:
                LockedView(model: model)
            case .unlocked:
                VaultView(model: model)
            }
        }
        .frame(minWidth: 760, minHeight: 480)
        // Locked, and while unlocking, on the lock screen's own backdrop.
        .modifier(LockBackdrop(on: showsLockBackdrop))
        .sheet(item: $model.sheet) { sheet in
            SheetContent(sheet: sheet, model: model)
                // Each sheet glides to its new height as it loads or moves to its next step.
                .windowFollowsHeight()
        }
    }
}

extension MainView {
    private var showsLockBackdrop: Bool {
        switch model.phase {
        case .locked: true
        case .working(let what): what == AppModel.unlockingStatus
        default: false
        }
    }
}

/// First launch: a choice of how to start, then the form for it.
struct WelcomeView: View {
    @Bindable var model: AppModel
    @State private var invite = ""
    @State private var setupLine = ""
    @State private var ownerFingerprint = ""
    @State private var recoveryWords = Array(repeating: "", count: 24)
    /// The recovery words are masked while typed, unless the user chooses to see them.
    @State private var showsWords = false
    @State private var server = ""
    /// The page whose first field has the focus: each takes it when its page opens.
    @FocusState private var firstField: AppModel.WelcomePage?
    /// The welcome choice under the pointer, highlighted.
    @State private var hoveredChoice: String?
    @State private var setupCode = ""
    @State private var name = ""
    @State private var recoveryLine = ""
    /// How this Mac will unlock, chosen on every page that sets it up, as Settings › Security
    /// offers later: Touch ID or the Mac password, or a Keystead password.
    @State private var unlocksWithPassword = false
    @State private var newPassword = ""
    @State private var newPasswordAgain = ""
    @FocusState private var passwordFocused: Bool
    private static let minimumPassword = 8

    var body: some View {
        ScrollViewReader { proxy in
            ScrollView {
                VStack(spacing: 28) {
                    hero
                    content
                        .frame(maxWidth: model.welcomePage == .recover ? 560 : 500)
                    if let message = model.message {
                        Label(message, systemImage: "exclamationmark.triangle.fill")
                            .foregroundStyle(.red)
                            .frame(maxWidth: 500, alignment: .leading)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    if model.welcomePage == .start {
                        Text("\(appName) keeps this Mac's keys in its Secure Enclave. You'll confirm "
                            + "with Touch ID or your Mac password, or a \(appName) password you choose.")
                            .font(.caption)
                            .foregroundStyle(.secondary)
                            .multilineTextAlignment(.center)
                            .frame(maxWidth: 420)
                    }
                }
                .padding(.horizontal, 40)
                .padding(.vertical, 44)
                .frame(maxWidth: .infinity)
                .id("page")
            }
            // What went wrong shows under the buttons, past the bottom of a long page, such as
            // the recovery words' in a small window: down to it, or the button that was
            // clicked would seem to do nothing.
            .onChange(of: model.message) { _, message in
                guard message != nil else { return }
                Task { withAnimation { proxy.scrollTo("page", anchor: .bottom) } }
            }
        }
        .animation(.snappy(duration: 0.22), value: model.welcomePage)
        // A mouse's back and forward buttons, as Back and Forward.
        .background(MouseBackForward(model: model))
        .onChange(of: model.goesOnFromForm) {
            if isReady(model.welcomePage) { goOn(from: model.welcomePage) }
        }
        // The words don't stay in their boxes once their page is left; they wait while you
        // choose how to unlock.
        .onChange(of: model.welcomePage) { _, page in
            guard page != .recover, page != .unlock(.recover) else { return }
            recoveryWords = Array(repeating: "", count: 24)
            showsWords = false
        }
        #if DEBUG
        .onChange(of: model.demoUnlocksWithPassword) { _, shown in
            if let shown { unlocksWithPassword = shown }
        }
        #endif
    }

    private var hero: some View {
        VStack(spacing: 8) {
            Image(nsImage: NSApp.applicationIconImage)
                .resizable()
                .frame(width: model.welcomePage == .start ? 96 : 64, height: model.welcomePage == .start ? 96 : 64)
            Text(model.welcomePage == .start ? "Welcome to \(appName)" : title(of: model.welcomePage))
                .font(model.welcomePage == .start ? .largeTitle.weight(.semibold) : .title.weight(.semibold))
            if model.welcomePage == .start {
                Text("Your team's passwords, shared safely.")
                    .foregroundStyle(.secondary)
            }
        }
    }

    @ViewBuilder
    private var content: some View {
        if let code = model.joiningCode {
            waitingForOtherDevice(code: code)
        } else if let claim = model.recoveryClaim {
            waitingForOwner(claim: claim)
        } else if model.recoveryNeedsFinishing {
            finishRecovering
        } else {
            switch model.welcomePage {
            case .start: choices
            case .join: joinForm
            case .setUp: setUpForm
            case .addThisMac: addThisMacForm
            case .recover: recoverForm
            case .recoverWithHelp: recoverWithHelpForm
            case .unlock(let form): unlockPage(for: form)
            }
        }
    }

    private func title(of page: AppModel.WelcomePage) -> String {
        switch page {
        case .start: "Welcome to \(appName)"
        case .join: "Join Your Team"
        case .setUp: "Set Up a New Team"
        case .addThisMac: "Add This Mac"
        case .recover: "Recover Your Account"
        case .recoverWithHelp: "Recover with Your Owner's Help"
        case .unlock: "Choose How to Unlock \(appName)"
        }
    }

    // MARK: Choices

    private var choices: some View {
        let rows: [(icon: String, tint: Color, title: String, subtitle: String, page: AppModel.WelcomePage)] = [
            ("person.badge.plus", .blue, "Join a team", "With the invite your team's owner sent you.", .join),
            ("server.rack", .indigo, "Set up a new team",
             "For whoever runs your team's server. You become its owner.", .setUp),
            ("laptopcomputer.and.arrow.down", .teal, "Add this Mac",
             "Already use \(appName) on another device? Bring your account here.", .addThisMac),
            ("lifepreserver", .orange, "Recover your account",
             "With your Recovery Kit, or your team owner's help.", .recover),
        ]
        return Card(padded: false) {
            ForEach(rows.indices, id: \.self) { index in
                let row = rows[index]
                if index > 0 {
                    // Hidden beside the row under the pointer, as a list hides the separators
                    // beside its selection; still there, so nothing moves.
                    Divider()
                        .padding(.leading, 64)
                        .opacity(hovered == row.title || hovered == rows[index - 1].title ? 0 : 1)
                }
                ChoiceRow(
                    icon: row.icon, tint: row.tint, title: row.title, subtitle: row.subtitle,
                    hovered: hovered == row.title,
                    onHover: { inside in
                        if inside {
                            hoveredChoice = row.title
                        } else if hoveredChoice == row.title {
                            hoveredChoice = nil
                        }
                    }
                ) { model.welcomePage = row.page }
            }
        }
    }

    /// The choice under the pointer.
    private var hovered: String? {
        #if DEBUG
        if let shown = model.demoHoveredChoice { return shown }
        #endif
        return hoveredChoice
    }

    // MARK: Forms

    /// The Keystead password chosen to unlock this Mac; nil for Touch ID or the Mac password.
    private var chosenPassword: String? { unlocksWithPassword ? newPassword : nil }

    /// Touch ID or the Mac password, or a Keystead password long enough and typed twice alike.
    private var unlockReady: Bool {
        !unlocksWithPassword
            || (newPassword.count >= Self.minimumPassword && newPassword == newPasswordAgain)
    }

    /// The step after every form that sets this Mac up, as Setup Assistant asks one thing
    /// at a time: how this Mac will unlock. Its button then sets it up as the form says.
    private func unlockPage(for form: AppModel.WelcomePage) -> some View {
        FormPage(model: model) {
            unlockChoice
        } actions: {
            Button(finishTitle(form)) { finish(form) }
                .disabled(!unlockReady)
        }
    }

    private func finishTitle(_ form: AppModel.WelcomePage) -> String {
        switch form {
        case .join: "Join"
        case .setUp: "Set Up"
        case .recover: "Recover"
        case .start, .addThisMac, .recoverWithHelp, .unlock: "Continue"
        }
    }

    /// Sets this Mac up as `form` says, unlocking as chosen.
    private func finish(_ form: AppModel.WelcomePage) {
        let password = chosenPassword
        switch form {
        case .join:
            Task { await model.join(invite: invite, password: password) }
        case .setUp:
            Task { await model.setUp(server: server, setupCode: setupCode, name: name, password: password) }
        case .addThisMac:
            model.startAddingThisMac(line: setupLine, password: password)
        case .recover:
            Task {
                await model.recover(
                    server: server, ownerFingerprint: ownerFingerprint,
                    words: recoveryWords.joined(separator: " "), password: password)
            }
        case .recoverWithHelp:
            model.startRecoveringWithHelp(line: recoveryLine, password: password)
        case .start, .unlock:
            break
        }
    }

    /// How this Mac will unlock. A Keystead password means the Mac password, which
    /// remote-access apps can type for you, opens nothing, not even while setting up.
    @ViewBuilder
    private var unlockChoice: some View {
        let touchID = DeviceAuthentication.touchIDAvailable
        Card {
            Picker("Unlock with", selection: $unlocksWithPassword) {
                Text(touchID ? "Touch ID or your Mac password" : "Your Mac password").tag(false)
                Text(touchID ? "Touch ID or a \(appName) password" : "A \(appName) password").tag(true)
            }
            .pickerStyle(.radioGroup)
            .labelsHidden()
            .onChange(of: unlocksWithPassword) { _, chosen in
                // Typing comes next: once the field is there.
                if chosen { DispatchQueue.main.async { passwordFocused = true } }
            }
            if unlocksWithPassword {
                Divider()
                FieldRow("Password") {
                    SecureField(
                        "Password", text: $newPassword,
                        prompt: Text("At least \(Self.minimumPassword) characters"))
                        .focused($passwordFocused)
                }
                Divider()
                FieldRow("Again") {
                    SecureField("Again", text: $newPasswordAgain, prompt: Text("The same password"))
                }
            }
        }
        if unlocksWithPassword && !newPasswordAgain.isEmpty && newPassword != newPasswordAgain {
            Text("The passwords don't match.")
                .font(.caption)
                .foregroundStyle(.orange)
                .padding(.horizontal, 4)
        } else if unlocksWithPassword {
            Footnote(touchID
                ? "Your Mac password won't unlock \(appName): Touch ID does at the Mac, and this "
                    + "password over a remote connection. Forgot it? Touch ID still unlocks "
                    + "\(appName), and your Recovery Kit brings your account back."
                : "Your Mac password won't unlock \(appName): only this password will. Forgot "
                    + "it? Your Recovery Kit brings your account back.")
        } else {
            Footnote("Over a remote connection, the remote-access app can type your Mac password "
                + "for you. A \(appName) password only you know unlocks \(appName) instead; you "
                + "can also choose one later in Settings.")
        }
    }

    /// A page's first field, which takes the focus when the page opens, as the first field of
    /// a window does when it opens: the pages change within one window, which keeps its focus.
    /// On the next turn of the run loop, once the field is in the window.
    private func first(_ field: some View, of page: AppModel.WelcomePage) -> some View {
        field
            .focused($firstField, equals: page)
            .onAppear { DispatchQueue.main.async { firstField = page } }
    }

    private func continueButton(_ form: AppModel.WelcomePage) -> some View {
        Button("Continue") { goOn(from: form) }
            .disabled(!isReady(form))
    }

    /// Whether a form has all it needs to go on.
    private func isReady(_ form: AppModel.WelcomePage) -> Bool {
        switch form {
        case .join: !invite.trimmed.isEmpty
        case .setUp: serverUsable && !setupCode.trimmed.isEmpty && !name.trimmed.isEmpty
        case .addThisMac: !setupLine.trimmed.isEmpty
        case .recover:
            serverUsable && !recoveryWords.contains { $0.trimmed.isEmpty } && !model.checkingKit
        case .recoverWithHelp: !recoveryLine.trimmed.isEmpty
        case .start, .unlock: false
        }
    }

    /// From a form on to choosing how to unlock; a Recovery Kit is checked first.
    private func goOn(from form: AppModel.WelcomePage) {
        if form == .recover {
            Task { await checkKit() }
        } else {
            model.welcomePage = .unlock(form)
        }
    }

    private var joinForm: some View {
        FormPage(model: model) {
            Card {
                first(LineField(text: $invite, prompt: "keystead join https://… --owner …"), of: .join)
            }
            Footnote("Paste the whole invite, as your team's owner sent it.")
        } actions: {
            continueButton(.join)
        }
    }

    private var setUpForm: some View {
        FormPage(model: model) {
            Card {
                FieldRow("Server address") {
                    first(
                        TextField("Server address", text: $server, prompt: Text("https://keys.example.com")),
                        of: .setUp)
                }
                Divider()
                FieldRow("Setup code") {
                    TextField("Setup code", text: $setupCode, prompt: Text("From the server's log"))
                }
                Divider()
                FieldRow("Your name") {
                    TextField("Your name", text: $name, prompt: Text("As your team will see it"))
                }
            }
            if let serverProblem {
                Footnote(serverProblem)
                    .foregroundStyle(.orange)
            }
            Footnote("The server prints its setup code once, the first time it starts; with "
                + "Docker, `docker compose logs server` shows it. You'll invite people, approve "
                + "them and make groups.")
        } actions: {
            continueButton(.setUp)
        }
    }

    /// Adds this Mac to an account another device already has: paste the line it shows.
    private var addThisMacForm: some View {
        FormPage(model: model) {
            Card {
                first(
                    LineField(text: $setupLine, prompt: "keystead add-device https://… --owner …"),
                    of: .addThisMac)
            }
            Footnote("On your other device, open your own page under People and choose Add a "
                + "Device, then paste the line it shows here.")
            Button("No other device? Recover with your Recovery Kit.") {
                model.welcomePage = .recover
            }
            .buttonStyle(.link)
            .font(.callout)
        } actions: {
            continueButton(.addThisMac)
        }
    }

    private var recoverForm: some View {
        FormPage(model: model) {
            Card {
                FieldRow("Server address") {
                    first(
                        TextField("Server address", text: $server, prompt: Text("https://keys.example.com")),
                        of: .recover)
                }
                Divider()
                FieldRow("Owner's fingerprint") {
                    TextField("Owner's fingerprint", text: $ownerFingerprint, prompt: Text("1a2b-3c4d-5e6f-7a8b-9c0d-1e2f-3a4b-5c6d"))
                        .font(.system(.body, design: .monospaced))
                        .autocorrectionDisabled()
                }
            }
            if let serverProblem {
                Footnote(serverProblem)
                    .foregroundStyle(.orange)
            }
            Footnote("The owner's fingerprint is on your Recovery Kit. Leave it empty if you're "
                + "your team's owner.")
            HStack {
                Text("The 24 words")
                    .font(.headline)
                Spacer()
                Button {
                    showsWords.toggle()
                } label: {
                    Label(showsWords ? "Hide" : "Show", systemImage: showsWords ? "eye.slash" : "eye")
                }
                .buttonStyle(.borderless)
                .help(showsWords ? "Hide the words" : "Show the words")
            }
            .padding(.top, 6)
            Card {
                RecoveryWordsInput(words: $recoveryWords, hidden: !showsWords)
            }
            Footnote("In order, as numbered on your Recovery Kit. Paste all 24 into the first box, "
                + "or type them: a space moves on to the next box.")
            Button("No Recovery Kit? Recover with your team owner's help.") {
                model.welcomePage = .recoverWithHelp
            }
            .buttonStyle(.link)
            .font(.callout)
        } actions: {
            if model.checkingKit {
                ProgressView().controlSize(.small)
            }
            continueButton(.recover)
        }
    }

    /// On to choosing how to unlock, once the server has said it takes this kit.
    private func checkKit() async {
        let page = model.welcomePagesShown
        let good = await model.checkRecoveryKit(
            server: server, ownerFingerprint: ownerFingerprint,
            words: recoveryWords.joined(separator: " "))
        // Unless they went back meanwhile, even if they've come to the page again.
        if good, model.welcomePagesShown == page {
            model.welcomePage = .unlock(.recover)
        }
    }

    /// Recovering when every device and the Recovery Kit are gone: with a line from the owner.
    private var recoverWithHelpForm: some View {
        FormPage(model: model) {
            Card {
                first(
                    LineField(text: $recoveryLine, prompt: "keystead recover-with-help https://… --owner …"),
                    of: .recoverWithHelp)
            }
            Footnote("Lost every device and your Recovery Kit? Ask your team's owner to help you "
                + "recover, then paste the line they send you. You'll get new keys: what's "
                + "shared with you comes back, and your own logins and folders too if you let "
                + "the owner keep them in escrow.")
        } actions: {
            continueButton(.recoverWithHelp)
        }
    }

    // MARK: Waiting

    /// The code to type on the other device, while this Mac waits for its account.
    private func waitingForOtherDevice(code: String) -> some View {
        WaitingCard(
            lead: "On your other device, type this code:", code: code,
            note: "It checks that your account goes to this Mac and nowhere else. Once you've "
                + "typed it there, this Mac adds itself.",
            status: "Waiting for your other device…",
            copy: model.copyJoiningCode
        ) {
            model.cancelAddingThisMac()
        }
    }

    /// The new fingerprint to read to the owner, while this Mac waits for their approval.
    private func waitingForOwner(claim: RecoveryClaimInfo) -> some View {
        WaitingCard(
            lead: "Read this fingerprint to your team's owner, in person or on a call:",
            code: claim.fingerprint,
            note: "It proves these new keys for \(claim.name) are really yours. Once the owner "
                + "approves them, this Mac signs in, and your old devices stop working.",
            status: model.recoveryUnreachable
                ? "Can't reach the server; still trying…" : "Waiting for the owner…"
        ) {
            model.cancelRecoveringWithHelp()
        }
    }

    /// The owner approved this Mac's new keys, but finishing didn't work out the first time.
    private var finishRecovering: some View {
        Card {
            VStack(spacing: 14) {
                Image(systemName: "checkmark.seal.fill")
                    .font(.system(size: 34))
                    .foregroundStyle(.green)
                Text("The owner approved your new keys.")
                    .font(.headline)
                Text("Finish with Touch ID to sign in on this Mac. If you start over, the owner "
                    + "has to send you a new line.")
                    .foregroundStyle(.secondary)
                    .multilineTextAlignment(.center)
                    .fixedSize(horizontal: false, vertical: true)
                HStack {
                    Button("Start Over") { model.forgetApprovedRecovery() }
                    Button("Finish Recovering") {
                        Task { await model.finishRecoveringWithHelp() }
                    }
                    .keyboardShortcut(.defaultAction)
                    .buttonStyle(.borderedProminent)
                }
                .controlSize(.large)
            }
            .padding(.vertical, 8)
            .frame(maxWidth: .infinity)
        }
    }

    /// Why the address typed in can't be used, as the core checks it: https://, or
    /// http:// for a server on this Mac. Nothing until something is typed.
    private var serverProblem: String? {
        guard !server.trimmed.isEmpty, let problem = serverAddressProblem(server: server) else {
            return nil
        }
        return problem.prefix(1).uppercased() + problem.dropFirst() + "."
    }

    private var serverUsable: Bool { !server.trimmed.isEmpty && serverProblem == nil }
}

/// One way to start: an icon, what it is, and a line about it.
private struct ChoiceRow: View {
    let icon: String
    let tint: Color
    let title: String
    let subtitle: String
    let hovered: Bool
    let onHover: (Bool) -> Void
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            HStack(spacing: 14) {
                Image(systemName: icon)
                    .font(.system(size: 17, weight: .semibold))
                    .foregroundStyle(.white)
                    .frame(width: 34, height: 34)
                    .background(tint.gradient, in: RoundedRectangle(cornerRadius: 8, style: .continuous))
                VStack(alignment: .leading, spacing: 2) {
                    Text(title)
                        .font(.headline)
                    Text(subtitle)
                        .font(.callout)
                        .foregroundStyle(.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                }
                Spacer(minLength: 8)
                Image(systemName: "chevron.right")
                    .font(.callout.weight(.semibold))
                    .foregroundStyle(.tertiary)
            }
            .padding(.horizontal, 16)
            .padding(.vertical, 12)
            .contentShape(Rectangle())
            // Inset in the card with corners of its own, as a sidebar or menu highlights a
            // row: never touching the card's edges, at whatever row.
            .background {
                if hovered {
                    RoundedRectangle(cornerRadius: 6, style: .continuous)
                        .fill(Color.primary.opacity(0.06))
                        .padding(4)
                }
            }
        }
        .buttonStyle(.plain)
        .onHover(perform: onHover)
    }
}

/// A welcome page's form: a way back to the choices, the content, and its main button on
/// the right.
private struct FormPage<Content: View, Actions: View>: View {
    let model: AppModel
    @ViewBuilder let content: Content
    @ViewBuilder let actions: Actions

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            content
            HStack {
                Button {
                    model.goBack()
                } label: {
                    Label("Back", systemImage: "chevron.left")
                }
                .keyboardShortcut(.cancelAction)
                Spacer()
                actions
                    .keyboardShortcut(.defaultAction)
                    .buttonStyle(.borderedProminent)
            }
            .controlSize(.large)
            .padding(.top, 12)
        }
    }
}

/// Rows on a rounded card, as a grouped form shows them, for pages that scroll as a whole.
struct Card<Content: View>: View {
    var padded = true
    @ViewBuilder let content: Content

    var body: some View {
        VStack(alignment: .leading, spacing: padded ? 10 : 0) {
            content
        }
        .padding(padded ? 14 : 0)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(.quaternary.opacity(0.4), in: RoundedRectangle(cornerRadius: 10, style: .continuous))
        .overlay {
            RoundedRectangle(cornerRadius: 10, style: .continuous)
                .strokeBorder(.separator.opacity(0.6), lineWidth: 0.5)
        }
        .clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous))
    }
}

/// A labelled field on a card: the label on the left, the field filling the right.
private struct FieldRow<Field: View>: View {
    let label: String
    @ViewBuilder let field: Field

    init(_ label: String, @ViewBuilder field: () -> Field) {
        self.label = label
        self.field = field()
    }

    var body: some View {
        LabeledContent(label) {
            field
                .textFieldStyle(.plain)
                .multilineTextAlignment(.trailing)
                .labelsHidden()
        }
    }
}

/// A line to paste, like an invite: monospaced, a few lines tall.
private struct LineField: View {
    @Binding var text: String
    let prompt: String

    var body: some View {
        TextField("", text: $text, prompt: Text(prompt), axis: .vertical)
            .textFieldStyle(.plain)
            .font(.system(.body, design: .monospaced))
            // Growing with what's pasted; the page scrolls.
            .lineLimit(3...)
    }
}

/// A note under a card, as a grouped form's footer.
struct Footnote: View {
    let text: String

    init(_ text: String) {
        self.text = text
    }

    var body: some View {
        Text(.init(text))
            .font(.caption)
            .foregroundStyle(.secondary)
            .fixedSize(horizontal: false, vertical: true)
            .padding(.horizontal, 4)
    }
}

/// While this Mac waits on someone: what to tell them, big and monospaced, and a way out.
private struct WaitingCard: View {
    let lead: String
    let code: String
    let note: String
    let status: String
    /// Copies the code, for one to type on another device; none for a fingerprint to read out.
    var copy: (() -> Void)? = nil
    let cancel: () -> Void
    @State private var copied = false

    var body: some View {
        Card {
            VStack(spacing: 16) {
                Text(lead)
                    .multilineTextAlignment(.center)
                HStack(spacing: 10) {
                    Text(code)
                        .font(.system(.title, design: .monospaced).weight(.semibold))
                        .textSelection(.enabled)
                        .padding(.horizontal, 18)
                        .padding(.vertical, 10)
                        .background(.background, in: RoundedRectangle(cornerRadius: 8, style: .continuous))
                    if let copy {
                        // A standard text button, as for a line to paste; "Copied" for two
                        // seconds, as wide as "Copy", so the code doesn't move.
                        Button {
                            copy()
                            copied = true
                        } label: {
                            ZStack {
                                Text("Copied").hidden()
                                Text(copied ? "Copied" : "Copy")
                            }
                        }
                        .help("Copy the code, to paste on your other device")
                    }
                }
                Text(note)
                    .font(.callout)
                    .foregroundStyle(.secondary)
                    .multilineTextAlignment(.center)
                    .fixedSize(horizontal: false, vertical: true)
                HStack(spacing: 8) {
                    ProgressView()
                        .controlSize(.small)
                    Text(status)
                        .foregroundStyle(.secondary)
                }
                Button("Cancel", action: cancel)
                    .keyboardShortcut(.cancelAction)
            }
            .padding(.vertical, 8)
            .frame(maxWidth: .infinity)
        }
        .task(id: copied) {
            guard copied else { return }
            try? await Task.sleep(for: .seconds(2))
            if !Task.isCancelled { copied = false }
        }
    }
}

/// The lock screen, as the Mac's login window is: you, your name and the way in, on what's
/// behind the window, blurred (as Control Center shows it) across the whole window, title
/// bar included. Which app and server it's for sit at the bottom.
struct LockedView: View {
    let model: AppModel
    /// The Keystead password, when this Mac unlocks with one; it empties on each try.
    @State private var password = ""
    /// Goes up each time the password field should take the focus.
    @State private var focusRequests = 0
    /// Whose account this Mac keeps, read without unlocking; nil until read, or without one.
    @State private var account: LockedAccount?

    var body: some View {
        VStack(spacing: 12) {
            if let account {
                Avatar(name: account.name, size: 96, image: account.avatar.flatMap(NSImage.init(data:)))
                    .shadow(color: .black.opacity(0.25), radius: 8, y: 3)
                Text(account.name)
                    .font(.title.weight(.semibold))
            } else {
                Image(nsImage: NSApp.applicationIconImage)
                    .resizable()
                    .frame(width: 96, height: 96)
                Text("\(appName) Is Locked")
                    .font(.title.weight(.semibold))
            }
            // Why it locked itself, when it did.
            if let note = model.lockNote {
                Text(note)
                    .foregroundStyle(.secondary)
                    .multilineTextAlignment(.center)
                    .frame(maxWidth: 380)
                    .fixedSize(horizontal: false, vertical: true)
            }
            Group {
                if case .keysteadPassword(let touchID) = model.unlockSetting {
                    // Over a remote connection, the password, never the Mac's: remote apps
                    // can type that for you. One field with its arrow, as the login window
                    // has it: Return or the arrow unlocks, and a wrong password shakes it.
                    VStack(spacing: 10) {
                        PasswordField(
                            password: $password, checking: model.checkingPassword,
                            focusRequests: focusRequests, submit: unlockWithPassword
                        )
                        .modifier(Shake(times: CGFloat(model.wrongPasswords)))
                        .animation(.linear(duration: 0.4), value: model.wrongPasswords)
                        .onAppear { focusRequests += 1 }
                        if touchID {
                            Button {
                                Task { await model.unlock(askForPassword: false) }
                            } label: {
                                Label("Use Touch ID", systemImage: "touchid")
                            }
                            .buttonStyle(.link)
                        }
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
            .padding(.top, 8)
            // Not when it locked itself: the message is then what that stopped, like a sync.
            if model.lockNote == nil, let message = model.message {
                Text(message)
                    .foregroundStyle(.secondary)
                    .multilineTextAlignment(.center)
                    .frame(maxWidth: 380)
                    .padding(.top, 4)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .overlay(alignment: .bottom) {
            HStack(spacing: 6) {
                Image(nsImage: NSApp.applicationIconImage)
                    .resizable()
                    .frame(width: 20, height: 20)
                Text(account.map { "\(appName) \u{00B7} \(Self.host(of: $0.server))" } ?? appName)
            }
            .font(.callout)
            .foregroundStyle(.secondary)
            .padding(.bottom, 22)
        }
        .task { account = await model.lockedAccount() }
    }

    /// A server's address as people read it: its host, as keys.example.com.
    private static func host(of server: String) -> String {
        URL(string: server)?.host() ?? server
    }

    private func unlockWithPassword() {
        guard !password.isEmpty, !model.checkingPassword else { return }
        let typed = password
        password = ""
        Task {
            await model.unlock(password: typed)
            focusRequests += 1
        }
    }
}

/// The lock screen's password field, as the login window has it: one large field with its
/// arrow at its end, which a spinner takes the place of while the password is checked. The
/// standard large field, its text stopping short of the arrow.
struct PasswordField: View {
    @Binding var password: String
    let checking: Bool
    let focusRequests: Int
    let submit: () -> Void

    var body: some View {
        ArrowSecureField(
            label: "\(appName) password", prompt: "Enter \(appName) Password", text: $password,
            focusRequests: focusRequests, submit: submit
        )
        .controlSize(.large)
        .disabled(checking)
        .frame(width: 280)
        .overlay(alignment: .trailing) {
            Group {
                if checking {
                    ProgressView()
                        .controlSize(.small)
                } else {
                    Button(action: submit) {
                        Image(systemName: "arrow.right.circle.fill")
                            .font(.system(size: 18))
                    }
                    .buttonStyle(.borderless)
                    .foregroundStyle(password.isEmpty ? .tertiary : .secondary)
                    .disabled(password.isEmpty)
                    .help("Unlock")
                    .accessibilityLabel("Unlock")
                }
            }
            .frame(width: 22, height: 22)
            .padding(.trailing, 4)
        }
    }
}

/// AppKit's secure field with room kept at its end for the arrow drawn over it, so a long
/// password stops short of it, typed or not. SwiftUI has no way to inset a field's text.
private struct ArrowSecureField: NSViewRepresentable {
    let label: String
    let prompt: String
    @Binding var text: String
    /// Takes the focus each time this goes up.
    let focusRequests: Int
    let submit: () -> Void

    func makeNSView(context: Context) -> Field {
        let field = Field()
        field.bezelStyle = .roundedBezel
        field.isBezeled = true
        field.font = .systemFont(ofSize: NSFont.systemFontSize)
        field.placeholderString = prompt
        field.setAccessibilityLabel(label)
        field.delegate = context.coordinator
        field.target = context.coordinator
        field.action = #selector(Coordinator.returned)
        return field
    }

    func updateNSView(_ field: Field, context: Context) {
        context.coordinator.parent = self
        if field.stringValue != text {
            field.stringValue = text
        }
        field.isEnabled = context.environment.isEnabled
        if context.coordinator.focusRequests != focusRequests {
            context.coordinator.focusRequests = focusRequests
            field.wantsFocus = true
            DispatchQueue.main.async { field.takeFocusIfWanted() }
        }
    }

    func makeCoordinator() -> Coordinator {
        Coordinator(parent: self)
    }

    final class Coordinator: NSObject, NSTextFieldDelegate {
        var parent: ArrowSecureField
        var focusRequests = 0

        init(parent: ArrowSecureField) {
            self.parent = parent
        }

        func controlTextDidChange(_ notification: Notification) {
            guard let field = notification.object as? NSTextField else { return }
            parent.text = field.stringValue
        }

        @objc func returned() {
            parent.submit()
        }
    }

    final class Field: NSSecureTextField {
        /// Asked for the focus before it was in a window.
        var wantsFocus = false

        override class var cellClass: AnyClass? {
            get { ArrowRoomCell.self }
            set {}
        }

        func takeFocusIfWanted() {
            guard wantsFocus, let window, isEnabled else { return }
            wantsFocus = false
            window.makeFirstResponder(self)
        }

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            DispatchQueue.main.async { [weak self] in self?.takeFocusIfWanted() }
        }
    }

    /// Draws and edits the text short of the field's end, where the arrow is.
    final class ArrowRoomCell: NSSecureTextFieldCell {
        override func drawingRect(forBounds rect: NSRect) -> NSRect {
            var inside = super.drawingRect(forBounds: rect)
            inside.size.width -= 26
            return inside
        }
    }
}

/// A side-to-side shake, once for each step `times` goes up, as macOS gives a wrong
/// password.
struct Shake: GeometryEffect {
    var times: CGFloat
    var animatableData: CGFloat {
        get { times }
        set { times = newValue }
    }

    func effectValue(size: CGSize) -> ProjectionTransform {
        ProjectionTransform(CGAffineTransform(translationX: 8 * sin(times * .pi * 6), y: 0))
    }
}

extension String {
    var trimmed: String { trimmingCharacters(in: .whitespacesAndNewlines) }
}

/// The lock screen's backdrop and see-through title bar, while `on`: what's behind the
/// window, blurred, to its top edge. One for the window, so going from locked to unlocking
/// keeps it.
private struct LockBackdrop: ViewModifier {
    let on: Bool

    func body(content: Content) -> some View {
        content
            .background {
                if on {
                    DesktopBlur()
                        .ignoresSafeArea()
                }
            }
            .background(SeeThroughTitleBar(on: on))
    }
}

/// What's behind the window, blurred, as Control Center shows it. It stays blurred while
/// the window isn't the active one, and with Reduce Transparency macOS draws it plain.
private struct DesktopBlur: NSViewRepresentable {
    func makeNSView(context: Context) -> NSVisualEffectView {
        let view = NSVisualEffectView()
        view.material = .fullScreenUI
        view.blendingMode = .behindWindow
        view.state = .active
        return view
    }

    func updateNSView(_ view: NSVisualEffectView, context: Context) {}
}

/// Lets the content show through the title bar while `on`, title and line hidden, as the
/// lock screen needs: its backdrop runs to the window's top edge. Puts the title and line
/// back when it's off.
private struct SeeThroughTitleBar: NSViewRepresentable {
    let on: Bool

    final class Coordinator {
        weak var window: NSWindow?
        var restore: (() -> Void)?
        private var on = false

        /// Sets it so now, and again once SwiftUI has finished with the window: taking the
        /// unlocked window's toolbar away puts its title back after this runs.
        func apply(_ on: Bool) {
            self.on = on
            enforce()
            DispatchQueue.main.async { [weak self] in self?.enforce() }
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.25) { [weak self] in self?.enforce() }
        }

        private func enforce() {
            guard let window else { return }
            if on, restore != nil, window.titleVisibility != .hidden || !window.titlebarAppearsTransparent {
                // SwiftUI put the title back: hide it again, keeping what to restore.
                window.styleMask.insert(.fullSizeContentView)
                window.titlebarAppearsTransparent = true
                window.titleVisibility = .hidden
                window.titlebarSeparatorStyle = .none
            } else if on, restore == nil {
                let transparent = window.titlebarAppearsTransparent
                let visibility = window.titleVisibility
                let separator = window.titlebarSeparatorStyle
                // The full-size content view stays: the unlocked window's toolbar has it too.
                window.styleMask.insert(.fullSizeContentView)
                window.titlebarAppearsTransparent = true
                window.titleVisibility = .hidden
                window.titlebarSeparatorStyle = .none
                restore = { [weak window] in
                    window?.titlebarAppearsTransparent = transparent
                    window?.titleVisibility = visibility
                    window?.titlebarSeparatorStyle = separator
                }
            } else if !on, let restore {
                restore()
                self.restore = nil
            }
        }
    }

    final class WindowWatcher: NSView {
        var moved: ((NSWindow) -> Void)?

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            if let window { moved?(window) }
        }
    }

    func makeCoordinator() -> Coordinator { Coordinator() }

    func makeNSView(context: Context) -> NSView {
        let view = WindowWatcher()
        let coordinator = context.coordinator
        let on = self.on
        view.moved = { window in
            coordinator.window = window
            coordinator.apply(on)
        }
        return view
    }

    func updateNSView(_ view: NSView, context: Context) {
        context.coordinator.apply(on)
    }

    static func dismantleNSView(_ view: NSView, coordinator: Coordinator) {
        coordinator.apply(false)
    }
}
