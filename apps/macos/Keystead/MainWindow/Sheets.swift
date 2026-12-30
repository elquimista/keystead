import CoreImage
import LocalAuthentication
import SwiftUI
import UniformTypeIdentifiers

struct SheetContent: View {
    let sheet: AppModel.Sheet
    let model: AppModel

    var body: some View {
        switch sheet {
        case .history(let item):
            HistorySheet(model: model, item: item)
        case .deleteLogins(let items):
            DeleteLoginsSheet(model: model, items: items)
        case .deleteLogin(let item):
            DeleteLoginSheet(model: model, item: item)
        case .archiveLogins(let items):
            ArchiveLoginsSheet(model: model, items: items)
        case .archiveFolder(let folder):
            ArchiveFolderSheet(model: model, folder: folder)
        case .shareLogin(let item):
            ShareLoginSheet(model: model, item: item)
        case .shareLogins(let items):
            ShareLoginsSheet(model: model, logins: items)
        case .newFolder(let parent):
            NewFolderSheet(model: model, parent: parent)
        case .share(let folder, let user):
            ShareSheet(model: model, folder: folder, user: user)
        case .shareWithGroup(let group):
            ShareSheet(model: model, folder: nil, user: nil, group: group)
        case .manageFolder(let folder):
            ManageFolderSheet(model: model, folder: folder)
        case .removeUser(let user):
            RemoveUserSheet(model: model, user: user)
        case .addDevice:
            AddDeviceSheet(model: model)
        case .importLogins(let file):
            ImportSheet(model: model, file: file)
        case .invite:
            InviteSheet(model: model)
        case .approve(let user):
            ApproveSheet(model: model, user: user)
        case .fingerprint:
            FingerprintSheet(model: model)
        case .joined:
            JoinedSheet(model: model)
        case .recoveryKit(let afterSetup):
            RecoveryKitSheet(model: model, afterSetup: afterSetup)
        case .changeKit:
            ChangeKitSheet(model: model)
        case .newRecoveryKit:
            RecoveryKitSheet(model: model, afterSetup: false, newKit: true)
        case .signOut:
            SignOutSheet(model: model) { model.sheet = .recoveryKit(afterSetup: false) }
        case .newGroup:
            NewGroupSheet(model: model)
        case .addToGroup(let group):
            AddToGroupSheet(model: model, group: group)
        case .renameGroup(let group):
            RenameGroupSheet(model: model, group: group)
        case .renameDevice(let device):
            RenameDeviceSheet(model: model, device: device)
        case .helpRecover(let user):
            HelpRecoverSheet(model: model, user: user)
        case .exportLogins:
            ExportLoginsSheet(model: model)
        case .renameFolder(let folder):
            RenameFolderSheet(model: model, folder: folder)
        case .deleteFolders(let folders):
            DeleteFolderSheet(model: model, folders: folders)
        case .purgingDeleted:
            DeletedJobSheet(model: model, recovering: false)
        case .recoveringDeleted:
            DeletedJobSheet(model: model, recovering: true)
        }
    }
}

extension View {
    /// A sheet's form in the grouped style, as in System Settings, edge to edge with the
    /// sheet's other content. Sheets grow to fit it, so it doesn't scroll.
    func sheetForm() -> some View {
        formStyle(.grouped)
            .scrollDisabled(true)
            .padding(.horizontal, -20)
            .padding(.vertical, -12)
    }

    /// A sheet's form with a list that can get long: past a height, or where the window is
    /// too low for it, it scrolls, and the sheet's title and buttons stay in view.
    func sheetForm(upTo height: CGFloat) -> some View {
        formStyle(.grouped)
            .scrollBounceBehavior(.basedOnSize)
            .scrolls(past: height, margin: 12)
            .padding(.horizontal, -20)
            .padding(.vertical, -12)
    }
}

/// A grouped form's footer: a caption that reads from the left, as System Settings sets them.
struct FormFooter: View {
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

/// A sheet's main button: the default one, taking Return; or while a field of several lines
/// has Return for its own, blue all the same and taking ⌘Return.
private struct MainButtonKeys: ViewModifier {
    let typingLines: Bool

    func body(content: Content) -> some View {
        if typingLines {
            content
                .keyboardShortcut(.saveWhileTypingLines)
                .buttonStyle(.borderedProminent)
        } else {
            content
                .keyboardShortcut(.defaultAction)
        }
    }
}

extension KeyboardShortcut {
    /// Save, Add and the like while a field of several lines has the focus, Return being its
    /// own there, as in Xcode's commit message.
    static let saveWhileTypingLines = KeyboardShortcut(.return, modifiers: .command)
}

/// Text of several lines, such as notes: Return starts a new line (`typing` says while it has
/// the focus, so the default button leaves Return to it), Tab moves on as from any field, and
/// it grows with its text, so the page around it scrolls, mouse wheel and all.
///
/// An AppKit text view, plain, with no scroll view of its own. Unlike SwiftUI's TextEditor, it
/// never changes what's typed: no smart quotes or dashes, text replacements or corrections,
/// as notes hold commands, keys and codes.
struct MultilineField: View {
    let title: String
    @Binding var text: String
    var prompt = "Optional"
    /// How tall it is when empty, in lines.
    var lines = 3
    @Binding var typing: Bool
    /// It takes the keyboard when it appears.
    var takesKeyboard = false

    private static let firstBaseline = NSLayoutManager()
        .defaultBaselineOffset(for: .systemFont(ofSize: NSFont.systemFontSize))

    var body: some View {
        PlainTextView(title: title, text: $text, lines: lines, typing: $typing, takesKeyboard: takesKeyboard)
            // Where its first line sits, for rows lined up on text baselines: an AppKit view
            // doesn't say. It draws from its top with no margin.
            .alignmentGuide(.firstTextBaseline) { _ in Self.firstBaseline }
            // The row's whole width, beside any button.
            .frame(maxWidth: .infinity, alignment: .leading)
            .overlay(alignment: .topLeading) {
                if text.isEmpty {
                    Text(prompt)
                        .foregroundStyle(Color(nsColor: .placeholderTextColor))
                        .allowsHitTesting(false)
                        .accessibilityHidden(true)
                }
            }
    }
}

private struct PlainTextView: NSViewRepresentable {
    let title: String
    @Binding var text: String
    let lines: Int
    @Binding var typing: Bool
    let takesKeyboard: Bool

    func makeNSView(context: Context) -> FocusReportingTextView {
        let view = FocusReportingTextView(usingTextLayoutManager: false)
        view.isRichText = false
        view.importsGraphics = false
        view.allowsUndo = true
        view.drawsBackground = false
        view.font = .systemFont(ofSize: NSFont.systemFontSize)
        view.textContainerInset = .zero
        view.textContainer?.lineFragmentPadding = 0
        view.textContainer?.widthTracksTextView = true
        // SwiftUI sizes it, from sizeThatFits.
        view.isVerticallyResizable = false
        view.isHorizontallyResizable = false
        view.isAutomaticQuoteSubstitutionEnabled = false
        view.isAutomaticDashSubstitutionEnabled = false
        view.isAutomaticTextReplacementEnabled = false
        view.isAutomaticSpellingCorrectionEnabled = false
        view.isAutomaticLinkDetectionEnabled = false
        view.isAutomaticDataDetectionEnabled = false
        view.isContinuousSpellCheckingEnabled = false
        view.isGrammarCheckingEnabled = false
        view.smartInsertDeleteEnabled = false
        view.setAccessibilityLabel(title)
        view.string = text
        view.delegate = context.coordinator
        view.takesKeyboard = takesKeyboard
        return view
    }

    func updateNSView(_ view: FocusReportingTextView, context: Context) {
        context.coordinator.parent = self
        if view.string != text {
            view.string = text
        }
        let enabled = context.environment.isEnabled
        view.isEditable = enabled
        view.textColor = enabled ? .labelColor : .disabledControlTextColor
        let typing = $typing
        view.focusChanged = { focused in
            // Not while SwiftUI is updating views.
            DispatchQueue.main.async { typing.wrappedValue = focused }
        }
    }

    static func dismantleNSView(_ view: FocusReportingTextView, coordinator: Coordinator) {
        // Gone with the focus (hidden notes, a closed sheet): Return goes back to the button.
        if view.window?.firstResponder === view {
            view.focusChanged(false)
        }
    }

    /// As tall as its text, wrapped to the width offered, and never less than `lines`. Laid
    /// out apart from the view, whose own layout follows the width it's finally given: SwiftUI
    /// asks about other widths too.
    func sizeThatFits(_ proposal: ProposedViewSize, nsView view: FocusReportingTextView, context: Context) -> CGSize? {
        guard let font = view.font else { return nil }
        let offered = proposal.width ?? 0
        let width = offered.isFinite && offered > 0 ? offered : 240
        let storage = NSTextStorage(string: view.string, attributes: [.font: font])
        let layout = NSLayoutManager()
        let container = NSTextContainer(size: NSSize(width: width, height: .greatestFiniteMagnitude))
        container.lineFragmentPadding = 0
        layout.addTextContainer(container)
        storage.addLayoutManager(layout)
        layout.ensureLayout(for: container)
        let used = layout.usedRect(for: container).height
        let least = CGFloat(lines) * layout.defaultLineHeight(for: font)
        return CGSize(width: width, height: ceil(max(used, least)))
    }

    func makeCoordinator() -> Coordinator {
        Coordinator(parent: self)
    }

    final class Coordinator: NSObject, NSTextViewDelegate {
        var parent: PlainTextView

        init(parent: PlainTextView) {
            self.parent = parent
        }

        func textDidChange(_ notification: Notification) {
            guard let view = notification.object as? NSTextView else { return }
            parent.text = view.string
        }

        /// Tab and Shift-Tab move between fields, as from any other; Option-Tab still types
        /// a tab.
        func textView(_ view: NSTextView, doCommandBy selector: Selector) -> Bool {
            switch selector {
            case #selector(NSResponder.insertTab(_:)):
                view.window?.selectNextKeyView(nil)
                return true
            case #selector(NSResponder.insertBacktab(_:)):
                view.window?.selectPreviousKeyView(nil)
                return true
            default:
                return false
            }
        }
    }
}

/// A text view that says when it gains or loses the focus.
final class FocusReportingTextView: NSTextView {
    var focusChanged: (Bool) -> Void = { _ in }
    /// It takes the keyboard once it's in its window.
    var takesKeyboard = false

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        guard takesKeyboard, window != nil else { return }
        takesKeyboard = false
        // Once SwiftUI has placed it.
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            window?.makeFirstResponder(self)
        }
    }

    override func becomeFirstResponder() -> Bool {
        let became = super.becomeFirstResponder()
        if became { focusChanged(true) }
        return became
    }

    override func resignFirstResponder() -> Bool {
        let resigned = super.resignFirstResponder()
        if resigned { focusChanged(false) }
        return resigned
    }
}

/// A small tinted capsule beside a name, like "New".
struct Badge: View {
    let text: String
    var color: Color = .accentColor

    init(_ text: String, color: Color = .accentColor) {
        self.text = text
        self.color = color
    }

    var body: some View {
        Text(text)
            .font(.caption2.weight(.semibold))
            .foregroundStyle(color)
            .padding(.horizontal, 6)
            .padding(.vertical, 1.5)
            .background(color.opacity(0.15), in: Capsule())
    }
}

/// A line to send someone, like an invite, as a form row: monospaced and selectable, with a
/// copy button that says when it has copied.
private struct LineRow: View {
    let line: String
    let copy: () -> Void
    @State private var copied = false

    var body: some View {
        VStack(alignment: .trailing, spacing: 8) {
            CommandText(text: line)
            // A standard text button, like every other button in a form: a small one keeps
            // the form's full-size text, which crowds it.
            Button(copied ? "Copied" : "Copy") {
                copy()
                copied = true
            }
            .help("Copy the line")
        }
        .task(id: copied) {
            guard copied else { return }
            try? await Task.sleep(for: .seconds(2))
            if !Task.isCancelled { copied = false }
        }
    }
}

/// A command line to send someone, monospaced and selectable, that wraps only at its
/// spaces: SwiftUI's text would also break inside a token, after a hyphen or a slash.
/// What's selected and copied is the line exactly as it is.
private struct CommandText: NSViewRepresentable {
    let text: String

    func makeCoordinator() -> Coordinator {
        Coordinator()
    }

    func makeNSView(context: Context) -> NSTextView {
        // TextKit 1, for the layout manager's say in where lines break.
        let view = NSTextView(usingTextLayoutManager: false)
        view.isEditable = false
        view.isSelectable = true
        view.drawsBackground = false
        view.isVerticallyResizable = false
        view.isHorizontallyResizable = false
        view.textContainerInset = .zero
        view.textContainer?.lineFragmentPadding = 0
        view.textContainer?.widthTracksTextView = false
        view.layoutManager?.delegate = context.coordinator
        view.setAccessibilityLabel(text)
        update(view)
        return view
    }

    func updateNSView(_ view: NSTextView, context: Context) {
        if view.string != text { update(view) }
    }

    private func update(_ view: NSTextView) {
        let size = NSFont.preferredFont(forTextStyle: .callout).pointSize
        view.textStorage?.setAttributedString(NSAttributedString(string: text, attributes: [
            .font: NSFont.monospacedSystemFont(ofSize: size, weight: .regular),
            .foregroundColor: NSColor.labelColor,
        ]))
    }

    func sizeThatFits(_ proposal: ProposedViewSize, nsView view: NSTextView, context: Context) -> CGSize? {
        guard let container = view.textContainer, let layout = view.layoutManager else { return nil }
        let width = proposal.width ?? 400
        container.containerSize = NSSize(width: width, height: .greatestFiniteMagnitude)
        layout.ensureLayout(for: container)
        return CGSize(width: width, height: ceil(layout.usedRect(for: container).height))
    }

    final class Coordinator: NSObject, NSLayoutManagerDelegate {
        /// Lines break only after a space. A token longer than a whole line still breaks
        /// by character, as the layout manager falls back to.
        func layoutManager(
            _ layoutManager: NSLayoutManager, shouldBreakLineByWordBeforeCharacterAt index: Int
        ) -> Bool {
            guard index > 0, let string = layoutManager.textStorage?.string as NSString?,
                index <= string.length
            else { return true }
            return string.character(at: index - 1) == 0x20
        }
    }
}

/// A finished step: a big tinted symbol beside what happened.
private struct Outcome: View {
    var symbol = "checkmark.circle.fill"
    var color: Color = .green
    let title: String
    let detail: String

    var body: some View {
        HStack(alignment: .top, spacing: 14) {
            Image(systemName: symbol)
                .font(.system(size: 34))
                .foregroundStyle(.white, color)
                .symbolRenderingMode(.palette)
            VStack(alignment: .leading, spacing: 4) {
                Text(title)
                    .font(.headline)
                Text(detail)
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

/// A code to type, like a fingerprint, as a form row: the label as other labels are, the
/// code monospaced.
private struct CodeField: View {
    let title: String
    let example: String
    @Binding var text: String

    /// A fingerprint's eight groups by default; a new device's code has five.
    init(_ title: String, text: Binding<String>, example: String = "1a2b-3c4d-5e6f-7a8b-9c0d-1e2f-3a4b-5c6d") {
        self.title = title
        self.example = example
        _text = text
    }

    var body: some View {
        LabeledContent(title) {
            TextField(title, text: $text, prompt: Text(example))
                .labelsHidden()
                .font(.system(.body, design: .monospaced))
                .multilineTextAlignment(.trailing)
                .autocorrectionDisabled()
        }
    }
}

/// Waiting on someone else, as a form row.
private struct WaitingRow: View {
    let text: String

    var body: some View {
        HStack(spacing: 8) {
            ProgressView()
                .controlSize(.small)
            Text(text)
                .foregroundStyle(.secondary)
        }
    }
}

/// What every sheet shares: a title, the content, an error line and the buttons. `action`
/// runs when the main button is pressed and returns whether the sheet should close.
private struct SheetScaffold<Content: View>: View {
    var width: CGFloat = 460
    let title: String
    let actionTitle: String
    var canAct = true
    var showsCancel = true
    /// A long job's progress, shown as a bar with a count while it runs, as deleting shows
    /// it, in place of the spinner.
    var progress: AppModel.ProgressCount?
    /// What's been done to them so far, for the count: "Imported 37 of 200 logins".
    var progressPast = "Deleted"
    /// Stops the job part way: Cancel becomes Stop while it runs.
    var stop: (() -> Void)?
    /// A field of several lines has the focus: Return starts a new line there, and the main
    /// button takes ⌘Return until it's left.
    var typingLines = false
    let action: () async throws -> Bool
    @ViewBuilder let content: Content

    @Environment(\.dismiss) private var dismiss
    @State private var busy = false
    @State private var stopping = false
    @State private var error: String?

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            Text(title)
                .font(.title3.weight(.semibold))
            content
            if let error {
                Label(error, systemImage: "exclamationmark.triangle.fill")
                    .foregroundStyle(.red)
                    .fixedSize(horizontal: false, vertical: true)
            }
            if let progress {
                ProgressCountBar(progress: progress, past: progressPast)
            }
            HStack {
                if busy && progress == nil {
                    ProgressView()
                        .controlSize(.small)
                }
                Spacer()
                if let stop, progress != nil {
                    Button(stopping ? "Stopping\u{2026}" : "Stop") {
                        stopping = true
                        stop()
                    }
                    .keyboardShortcut(.cancelAction)
                    .disabled(stopping)
                } else if showsCancel {
                    Button("Cancel", role: .cancel) { dismiss() }
                        .keyboardShortcut(.cancelAction)
                        // A job that can't stop part way runs to its end.
                        .disabled(progress != nil)
                }
                Button(actionTitle) {
                    Task { await run() }
                }
                .modifier(MainButtonKeys(typingLines: typingLines))
                .disabled(!canAct || busy)
            }
        }
        .padding(20)
        .frame(width: width)
        .keepsToWindowHeight()
    }

    private func run() async {
        busy = true
        stopping = false
        // The last message stays until this try ends: taking it away first, then showing
        // the next, resized the sheet twice over and left it the wrong height.
        do {
            let done = try await action()
            error = nil
            if done {
                dismiss()
            }
        } catch let failure {
            error = describe(failure)
        }
        busy = false
    }
}

/// A password field with show/hide and a generator.
struct LoginPasswordField: View {
    let title: String
    @Binding var password: String
    /// Focuses the password, as Change Password… does.
    var focus: FocusState<Bool>.Binding?
    /// What the login calls its password, chosen from the label's menu, as Contacts labels
    /// a phone number; without it, the label is plain text.
    var name: Binding<String>? = nil
    /// The server keeps such a name (0.25.0 and later).
    var canName = true
    @State private var visible = false

    var body: some View {
        // The field takes the rest of the row, a dot for each character, so a generated
        // password's fit: beside a label of its own, it would get half the row. One too long
        // for it ends in "…", short of the label.
        HStack {
            if let name {
                PasswordNameMenu(name: name, enabled: canName)
            } else {
                Text(title)
            }
            Group {
                if visible {
                    // Some sign-ins have none: an emailed code, a passkey.
                    TextField(title, text: $password, prompt: Text("Optional"))
                        .font(.system(.body, design: .monospaced))
                } else {
                    SecureField(title, text: $password, prompt: Text("Optional"))
                }
            }
            .labelsHidden()
            .multilineTextAlignment(.trailing)
            .truncationMode(.tail)
            .modifier(OptionalFocus(binding: focus))
            .padding(.leading, longValueGap)
            Button {
                visible.toggle()
            } label: {
                Image(systemName: visible ? "eye.slash" : "eye")
            }
            .buttonStyle(.borderless)
            .help(visible ? "Hide password" : "Show password")
            // Hidden like any other until its eye shows it: generating isn't asking to see it.
            GenerateButton { generated in
                password = generated
            }
        }
    }
}

/// The password row's label while editing: a menu of what a login may call its password,
/// as Contacts' label menu beside a phone number. Custom… takes any other name.
struct PasswordNameMenu: View {
    @Binding var name: String
    let enabled: Bool
    @State private var naming = false
    @State private var custom = ""

    static let common = ["Password", "Passcode", "Passphrase", "PIN"]
    /// Client-side, the longest a name may be (keystead-client's MAX_PASSWORD_LABEL).
    static let longest = 40

    /// The common names, and this login's own if it's another.
    private var names: [String] {
        Self.common.contains(name) ? Self.common : Self.common + [name]
    }

    var body: some View {
        Menu {
            ForEach(names, id: \.self) { choice in
                Toggle(choice, isOn: Binding(get: { name == choice }) { _ in name = choice })
            }
            Divider()
            Button("Custom\u{2026}") {
                custom = Self.common.contains(name) ? "" : name
                naming = true
            }
        } label: {
            Text(name)
        }
        .menuStyle(.borderlessButton)
        .fixedSize()
        // A borderless menu insets its title 3 points; the other rows' labels start at the
        // row's edge, measured on screen.
        .padding(.leading, -3)
        .disabled(!enabled)
        .help(enabled
            ? "What this login calls its password"
            : "Naming the password needs your server on 0.25.0 or later")
        .alert("Custom Name", isPresented: $naming) {
            TextField("Name", text: $custom, prompt: Text("Wi-Fi key"))
            Button("Cancel", role: .cancel) {}
            Button("OK") {
                let chosen = String(custom.trimmed.prefix(Self.longest))
                if !chosen.isEmpty {
                    name = chosen.caseInsensitiveCompare("password") == .orderedSame ? "Password" : chosen
                }
            }
        } message: {
            Text("What this login calls its password.")
        }
    }
}

/// How Generate makes passwords on this Mac, kept between uses; its menu sets it.
enum PasswordGenerator {
    static let lengthKey = "generatedPasswordLength"
    static let digitsKey = "generatedPasswordDigits"
    static let symbolsKey = "generatedPasswordSymbols"
    /// The lengths there are and the symbols used, from the generator itself.
    static let rules = passwordRules()
    /// The lengths its menu offers in one click; Other Length… takes any other.
    static let commonLengths = [12, 16, 20, 24, 32]
    static let defaultLength = 24
}

/// Generate, with a menu of how: the password's length and what goes in with the letters,
/// symbols listed so it's clear which a site will get. Choosing one makes a new password
/// that way, and it's kept for next time.
struct GenerateButton: View {
    let generated: (String) -> Void
    @AppStorage(PasswordGenerator.lengthKey) private var storedLength = PasswordGenerator.defaultLength
    @AppStorage(PasswordGenerator.digitsKey) private var digits = true
    @AppStorage(PasswordGenerator.symbolsKey) private var symbols = true
    @State private var choosingLength = false

    private var rules: PasswordRules { PasswordGenerator.rules }

    private var length: Int {
        min(max(storedLength, Int(rules.minLength)), Int(rules.maxLength))
    }

    /// The common ones, and the one in use if it's another.
    private var lengths: [Int] {
        Set(PasswordGenerator.commonLengths + [length]).sorted()
    }

    var body: some View {
        Menu {
            Section("Length") {
                ForEach(lengths, id: \.self) { choice in
                    Toggle("\(choice) characters", isOn: Binding(get: { length == choice }) { _ in
                        storedLength = choice
                        generate()
                    })
                }
                Button("Other Length\u{2026}") { choosingLength = true }
            }
            Section {
                Toggle("Digits", isOn: Binding(get: { digits }) { on in
                    digits = on
                    generate()
                })
                Toggle(
                    "Symbols (\(rules.symbols.map(String.init).joined(separator: " ")))",
                    isOn: Binding(get: { symbols }) { on in
                        symbols = on
                        generate()
                    })
            }
        } label: {
            Text("Generate")
        } primaryAction: {
            generate()
        }
        .fixedSize()
        .help("Make a random \(length)-character password. The arrow sets its length and characters.")
        .sheet(isPresented: $choosingLength) {
            PasswordLengthSheet(length: length) { chosen in
                storedLength = chosen
                generate()
            }
        }
        #if DEBUG
        .onReceive(NotificationCenter.default.publisher(for: Self.demoOtherLength)) { note in
            choosingLength = note.object as? Bool ?? true
        }
        #endif
    }

    #if DEBUG
    /// Opens Other Length… for `-snapshot`, as its menu can't be clicked there; `false`
    /// as the object closes it.
    static let demoOtherLength = Notification.Name("demoOtherLength")
    #endif

    private func generate() {
        generated(generatePassword(length: UInt32(length), digits: digits, symbols: symbols))
    }
}

/// Other Length…: any length a generated password can be, typed or stepped.
private struct PasswordLengthSheet: View {
    let chosen: (Int) -> Void
    @State private var text: String
    @FocusState private var focused: Bool

    init(length: Int, chosen: @escaping (Int) -> Void) {
        self.chosen = chosen
        _text = State(initialValue: String(length))
    }

    private var range: ClosedRange<Int> {
        Int(PasswordGenerator.rules.minLength)...Int(PasswordGenerator.rules.maxLength)
    }

    /// What's typed, if it's a length there is.
    private var length: Int? {
        Int(text.trimmed).flatMap { range.contains($0) ? $0 : nil }
    }

    var body: some View {
        SheetScaffold(
            width: 340, title: "Password Length", actionTitle: "OK", canAct: length != nil,
            action: {
                guard let length else { return false }
                chosen(length)
                return true
            }
        ) {
            HStack {
                Text("Characters:")
                TextField("Characters", text: $text)
                    .labelsHidden()
                    .multilineTextAlignment(.trailing)
                    .frame(width: 56)
                    .focused($focused)
                Stepper(
                    "Characters",
                    value: Binding(
                        get: { min(max(Int(text.trimmed) ?? range.lowerBound, range.lowerBound), range.upperBound) },
                        set: { text = String($0) }),
                    in: range
                )
                .labelsHidden()
                Text("\(range.lowerBound) to \(range.upperBound)")
                    .foregroundStyle(.secondary)
            }
        }
        .onAppear { focused = true }
    }
}

/// Room kept between a row's label and the start of a value too long for the row, which
/// ends in "…" instead of running up to the label: with the row's own spacing, 24 points,
/// while a generated password still fits in full.
let longValueGap: CGFloat = 16

/// `.focused(binding)` when there's a binding.
private struct OptionalFocus: ViewModifier {
    let binding: FocusState<Bool>.Binding?

    func body(content: Content) -> some View {
        if let binding {
            content.focused(binding)
        } else {
            content
        }
    }
}

// MARK: - Logins

/// What a login is for: shown and searched like its name, so not for secrets. A few lines,
/// as a login's page edits it.
struct DescriptionField: View {
    @Binding var description: String
    @Binding var typing: Bool
    /// Asked for, for a login without one: its box takes the keyboard as it appears.
    var takesKeyboard = false
    /// The end of this part, to scroll to.
    static let end = "description-end"

    var body: some View {
        Section {
            MultilineField(
                title: "Description", text: $description, lines: 2, typing: $typing,
                takesKeyboard: takesKeyboard)
        } header: {
            Text("Description")
        } footer: {
            FormFooter("Shown and searched like the name. Keep secrets in the notes or custom "
                + "fields.")
                .id(Self.end)
        }
    }
}

/// A custom field as a login's page edits it.
struct EditedField: Identifiable, Equatable {
    let id = UUID()
    var name = ""
    var value = ""
    /// Hidden like the password, as a new field is; or shown on the login's page.
    var hidden = true

    init() {}

    init(_ field: LoginField) {
        name = field.name
        value = field.value
        hidden = field.hidden
    }

    var loginField: LoginField { LoginField(name: name.trimmed, value: value, hidden: hidden) }
}

struct CustomFieldRow: View {
    @Binding var field: EditedField
    /// The server keeps fields shown rather than hidden (0.27.0 and later).
    var canShow = true
    /// Which field's name has the keyboard, by id.
    var nameFocus: FocusState<EditedField.ID?>.Binding
    /// Moves it up (-1) or down (1) among the fields.
    let move: (Int) -> Void
    /// Its handle is dragged this far down (or up, below zero), and let go.
    let drag: (CGFloat) -> Void
    let drop: () -> Void
    let remove: () -> Void
    @State private var visible = false

    /// A value with a line break: backup codes one per line, or a short one that came with
    /// line breaks after it, as exports can leave, unseen when it's shown. A secure field
    /// draws a dot for each character, line breaks and all, and grows a line for each,
    /// stretching the row: hidden, it shows as twelve dots, and shown, it's edited on its
    /// lines, where stray ones can be deleted. Any line break: \n, \r or both.
    private var multiline: Bool { field.value.contains(where: \.isNewline) }

    var body: some View {
        // Lined up on the first line, for a value of several.
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            // Its handle: dragged, the row lifts and follows (see `FieldList`).
            Image(systemName: "line.3.horizontal")
                .foregroundStyle(.secondary)
                .frame(width: 16)
                .contentShape(Rectangle())
                .help("Drag to move this field, or press \u{2325}\u{2318}\u{2191} or \u{2325}\u{2318}\u{2193} in its name")
                .accessibilityLabel("Move this field")
                .gesture(
                    DragGesture(minimumDistance: 1, coordinateSpace: .named(FieldList.space))
                        .onChanged { drag($0.translation.height) }
                        .onEnded { _ in drop() })
            TextField("Name", text: $field.name, prompt: Text("Name"))
                .labelsHidden()
                .multilineTextAlignment(.leading)
                // A long name ends in … until it's edited, whole in its help tag.
                .truncationMode(.tail)
                .help(field.name)
                .frame(width: 130)
                .focused(nameFocus, equals: field.id)
                // ⌥⌘↑ and ⌥⌘↓ move it, as the handle does.
                .onKeyPress(keys: [.upArrow, .downArrow], phases: .down) { press in
                    guard press.modifiers.contains(.option), press.modifiers.contains(.command) else {
                        return .ignored
                    }
                    move(press.key == .upArrow ? -1 : 1)
                    return .handled
                }
            // On the right, next to its buttons, like the password's. One shown on the login's
            // page is typed in plainly, as the username is.
            Group {
                if !field.hidden && multiline {
                    TextField("Value", text: $field.value, prompt: Text("Value"), axis: .vertical)
                        .lineLimit(1...)
                } else if !field.hidden {
                    // On its line, as the name is, ending in … until it's edited.
                    TextField("Value", text: $field.value, prompt: Text("Value"))
                        .truncationMode(.tail)
                        .help(field.value)
                } else if visible {
                    TextField("Value", text: $field.value, prompt: Text("Value"), axis: .vertical)
                        .font(.system(.body, design: .monospaced))
                        .lineLimit(1...)
                } else if multiline {
                    // Twelve dots, drawn as the secure fields around it draw theirs; not a
                    // place to type: it's changed once shown.
                    SecureField("Value", text: .constant(String(repeating: "x", count: 12)))
                        .allowsHitTesting(false)
                        .focusable(false)
                        .help("It has several lines: show it to change it")
                } else {
                    SecureField("Value", text: $field.value, prompt: Text("Value"))
                        .truncationMode(.tail)
                }
            }
            .labelsHidden()
            // Several lines shown read from the left, as notes do; one hugs the right.
            .multilineTextAlignment((visible || !field.hidden) && multiline ? .leading : .trailing)
            if field.hidden {
                Button {
                    visible.toggle()
                } label: {
                    Image(systemName: visible ? "eye.slash" : "eye")
                }
                .buttonStyle(.borderless)
                .help(visible ? "Hide the value" : "Show the value")
            }
            // Locked, it's hidden like the password; unlocked, shown on the login's page and
            // copied as the username is.
            Button {
                field.hidden.toggle()
                visible = false
            } label: {
                Image(systemName: field.hidden ? "lock" : "lock.open")
            }
            .buttonStyle(.borderless)
            .disabled(field.hidden && !canShow)
            .help(!field.hidden
                ? "Shown on the login\u{2019}s page and copied as the username is: click to hide it like the password"
                : canShow
                    ? "Hidden like the password: click to show it on the login\u{2019}s page"
                    : "Fields that aren\u{2019}t hidden need your server on 0.27.0 or later")
            Button(action: remove) {
                Image(systemName: "minus.circle")
            }
            .buttonStyle(.borderless)
            .help("Remove this field")
        }
    }
}

/// The card a lifted custom field's row is on: the form's own colour with a faint tint of the
/// accent colour, an accent edge and a soft shadow, so it's clear which one is moving.
struct LiftedCard: View {
    var corner: CGFloat = 8
    /// Not for what's dragged between views, whose picture macOS gives its own.
    var shadow = true

    /// The form's own card: a touch off the window's background, as measured on screen.
    static let formCard = Color(nsColor: NSColor(name: nil) { appearance in
        appearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua
            ? NSColor(white: 35 / 255, alpha: 1)
            : NSColor(white: 252 / 255, alpha: 1)
    })

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: corner)
        shape.fill(Self.formCard)
            .overlay(shape.fill(Color.accentColor.opacity(0.14)))
            .overlay(shape.strokeBorder(Color.accentColor.opacity(0.55), lineWidth: 1))
            .shadow(color: .black.opacity(shadow ? 0.25 : 0), radius: 8, y: 3)
    }
}

/// The custom fields while editing, in one block of the form, so one can be lifted over the
/// others: dragged by its handle, the row itself rises with a shadow and follows the pointer,
/// as Shortcuts moves an action, while the others slide out of its way; let go, it settles
/// into the gap. Its size never changes, and nothing stands in for it.
struct FieldList: View {
    static let space = "customFields"
    /// Between two rows, as the form spaces its own: its padding under one and over the next.
    static let spacing: CGFloat = 21

    @Binding var fields: [EditedField]
    let canShow: Bool
    var nameFocus: FocusState<EditedField.ID?>.Binding
    let move: (EditedField.ID, Int) -> Void
    let remove: (EditedField.ID) -> Void

    /// Each row's height, as laid out, spacing included.
    @State private var heights: [EditedField.ID: CGFloat] = [:]
    /// The row lifted, and where its top was and how far the pointer's gone since.
    @State private var lifted: EditedField.ID?
    @State private var startTop: CGFloat = 0
    @State private var travel: CGFloat = 0

    var body: some View {
        ZStack(alignment: .top) {
            ForEach($fields) { $field in
                let id = field.id
                let up = lifted == id
                CustomFieldRow(
                    field: $field, canShow: canShow, nameFocus: nameFocus,
                    move: { step in move(id, step) },
                    drag: { dragged(id, by: $0) },
                    drop: { dropped(id) }
                ) {
                    remove(id)
                }
                .frame(minHeight: loginRowHeight)
                .padding(.vertical, Self.spacing / 2)
                .background {
                    // Lifted: on its own card, a little wider than the row, with a shadow.
                    LiftedCard()
                        .padding(.horizontal, -10)
                        .opacity(up ? 1 : 0)
                }
                .overlay(alignment: .top) {
                    // The form's line between rows, but none on either side of the gap.
                    Divider().opacity(divides(id) ? 1 : 0)
                }
                .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { heights[id] = $0 }
                .offset(y: up ? liftedTop(id) : top(of: id))
                .zIndex(up ? 1 : 0)
            }
        }
        .frame(height: fields.reduce(0) { $0 + height(of: $1.id) }, alignment: .top)
        .padding(.vertical, -Self.spacing / 2)
        .coordinateSpace(name: Self.space)
    }


    private func height(of id: EditedField.ID) -> CGFloat { heights[id] ?? 41 }

    /// Where a row's top is in the order as it stands.
    private func top(of id: EditedField.ID) -> CGFloat {
        var top: CGFloat = 0
        for field in fields {
            if field.id == id { break }
            top += height(of: field.id)
        }
        return top
    }

    /// Where the lifted row is: where the pointer's taken it, within the block.
    private func liftedTop(_ id: EditedField.ID) -> CGFloat {
        let bottom = fields.reduce(0) { $0 + height(of: $1.id) } - height(of: id)
        return min(max(startTop + travel, 0), bottom)
    }

    /// Lines go between rows, but not on the lifted one, nor under the gap it leaves.
    private func divides(_ id: EditedField.ID) -> Bool {
        guard let index = fields.firstIndex(where: { $0.id == id }), index > 0 else { return false }
        return lifted != id && lifted != fields[index - 1].id
    }

    private func dragged(_ id: EditedField.ID, by distance: CGFloat) {
        if lifted != id {
            startTop = top(of: id)
            travel = 0
            withAnimation(.easeOut(duration: 0.12)) { lifted = id }
        }
        travel = distance
        // Past the middle of the row above or below, it takes that row's place, which slides
        // the other way: by where the pointer is, as the row stops at the block's ends.
        let middle = startTop + travel + height(of: id) / 2
        while let index = fields.firstIndex(where: { $0.id == id }) {
            if index > 0, middle < top(of: fields[index - 1].id) + height(of: fields[index - 1].id) / 2 {
                withAnimation(.easeOut(duration: 0.18)) { fields.swapAt(index, index - 1) }
            } else if index < fields.count - 1,
                middle > top(of: fields[index + 1].id) + height(of: fields[index + 1].id) / 2
            {
                withAnimation(.easeOut(duration: 0.18)) { fields.swapAt(index, index + 1) }
            } else {
                break
            }
        }
    }

    /// Let go: it settles into the gap, then the card and shadow go.
    private func dropped(_ id: EditedField.ID) {
        guard lifted == id else { return }
        withAnimation(.spring(response: 0.28, dampingFraction: 0.9)) {
            travel = top(of: id) - startTop
        } completion: {
            withAnimation(.easeOut(duration: 0.12)) { lifted = nil }
        }
    }
}

/// Sets up one-time codes for a login with the secret a site shows for typing in, or the
/// one in its QR code, read from a screenshot. Kept secret like the password. The field
/// shows the secret alone; what's kept is the link the core makes of it, or the QR code's,
/// with the settings it came with, kept as long as the secret is.
struct OneTimeCodeField: View {
    /// What's saved: the login's link, a QR code's, or a secret typed in.
    @Binding var setup: String
    /// The setup the login has, when editing one: kept, settings and all, while its secret is.
    var saved: String?
    /// The secret alone, as it's typed or shown.
    @State private var secret = ""
    @State private var visible = false
    @State private var problem: String?

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            // Laid out as the password is: the field takes the rest of the row.
            HStack {
                Text("One-time code secret")
                Group {
                    if visible {
                        TextField("One-time code secret", text: $secret, prompt: Text("Optional"))
                            .font(.system(.body, design: .monospaced))
                    } else {
                        SecureField("One-time code secret", text: $secret, prompt: Text("Optional"))
                    }
                }
                .labelsHidden()
                .multilineTextAlignment(.trailing)
                .truncationMode(.tail)
                .padding(.leading, longValueGap)
                .help("The secret key a site shows when you set up its one-time codes")
                Button {
                    visible.toggle()
                } label: {
                    Image(systemName: visible ? "eye.slash" : "eye")
                }
                .buttonStyle(.borderless)
                .help(visible ? "Hide the secret" : "Show the secret")
                Button {
                    readQRCode()
                } label: {
                    Image(systemName: "qrcode.viewfinder")
                }
                .buttonStyle(.borderless)
                .help("Read the secret from a screenshot or image of the site's QR code")
            }
            if let problem {
                Text(problem)
                    .font(.caption)
                    .foregroundStyle(.red)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        // Loaded or read from a QR code: its secret shows.
        .onChange(of: setup, initial: true) {
            let shown = Self.secret(of: setup)
            if shown != secret.trimmed { secret = shown }
            check()
        }
        // Typed: kept as typed, unless it's the secret the setup already has.
        .onChange(of: secret) {
            let typed = secret.trimmed
            guard typed != Self.secret(of: setup) else { return }
            if let saved, !typed.isEmpty, typed == Self.secret(of: saved) {
                setup = saved
            } else {
                setup = secret
            }
        }
    }

    /// The secret in a setup, or what was typed, as it is.
    private static func secret(of setup: String) -> String {
        (try? oneTimeCodeSecret(link: setup.trimmed)) ?? setup.trimmed
    }

    private func check() {
        guard !setup.trimmed.isEmpty else {
            problem = nil
            return
        }
        do {
            _ = try describeOneTimeCode(text: setup)
            problem = nil
        } catch {
            problem = describe(error)
        }
    }

    private func readQRCode() {
        let panel = NSOpenPanel()
        panel.allowedContentTypes = [.image]
        panel.message = "Choose a screenshot or image of the site's QR code."
        guard panel.runModal() == .OK, let url = panel.url, let image = CIImage(contentsOf: url) else {
            return
        }
        let detector = CIDetector(
            ofType: CIDetectorTypeQRCode, context: nil, options: [CIDetectorAccuracy: CIDetectorAccuracyHigh])
        let messages = detector?.features(in: image).compactMap { ($0 as? CIQRCodeFeature)?.messageString } ?? []
        if let link = messages.first(where: { $0.lowercased().hasPrefix("otpauth://") }) {
            setup = link
        } else {
            problem = "There's no one-time code QR code in that image."
        }
    }
}

/// Notes on a login: a few lines, kept secret like the password. Given `shown`, as a login
/// being edited has, they stay hidden until its eye button shows them.
struct NotesField: View {
    @Binding var notes: String
    @Binding var typing: Bool
    @Binding var shown: Bool
    /// Asked for, for a login without any: their box takes the keyboard as it appears.
    var takesKeyboard = false
    /// The end of this part, to scroll to.
    static let end = "notes-end"

    var body: some View {
        Section {
            // On the first line's baseline, as in the login pane: "Hidden" and the eye line
            // up, and shown, the eye sits by the first line.
            HStack(alignment: .firstTextBaseline, spacing: 8) {
                if shown {
                    MultilineField(
                        title: "Notes", text: $notes, typing: $typing, takesKeyboard: takesKeyboard)
                } else {
                    Text("Hidden")
                        .foregroundStyle(.secondary)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
                Button {
                    shown.toggle()
                } label: {
                    Image(systemName: shown ? "eye.slash" : "eye")
                }
                .buttonStyle(.borderless)
                .help(shown ? "Hide the notes" : "Show the notes to change them")
            }
            .frame(minHeight: loginRowHeight)
        } header: {
            Text("Notes")
        } footer: {
            FormFooter("Hidden until shown, like the password, and not searched.")
                .id(Self.end)
        }
    }
}

/// A login's history, as 1Password shows an item's: its versions on the left, newest first,
/// with when each was saved, by whom and what it changed; on the right, every field of the
/// one picked, laid out as the login's page lays them out and hidden as there, with what that
/// version changed marked. Restore This Version… brings the one picked back as a new
/// version.
private struct HistorySheet: View {
    let model: AppModel
    let item: ItemSummary
    @Environment(\.dismiss) private var dismiss
    @State private var entries: [HistoryEntry]?
    @State private var loadError: String?
    /// The version picked on the left, and its fields once opened.
    @State private var picked: UInt64?
    @State private var opened: (version: UInt64, fields: HistoryVersion)?
    @State private var openError: String?
    /// Secrets of the version picked shown so far: "password", "notes", or a custom field's
    /// name after "field:".
    @State private var shown: Set<String> = []
    /// The version asked about before restoring it.
    @State private var restoring: HistoryEntry?
    /// The version being restored, until the server has it.
    @State private var restoringNow: UInt64?
    @State private var error: String?

    private var pickedEntry: HistoryEntry? {
        entries?.first { $0.version == picked }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("History of \u{201C}\(item.name)\u{201D}")
                .font(.title3.weight(.semibold))
            if let loadError {
                Label(loadError, systemImage: "exclamationmark.triangle.fill")
                    .foregroundStyle(.red)
                    .fixedSize(horizontal: false, vertical: true)
            } else if let entries {
                HStack(spacing: 0) {
                    versionList(entries)
                        .frame(width: 240)
                    Divider()
                    detail
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                }
                // Short enough for the window's first size, 580 points tall; the fields
                // scroll, and give way to an error in a lower one.
                .frame(minHeight: 200, idealHeight: 340, maxHeight: 340)
                .background(.background.opacity(0.35), in: RoundedRectangle(cornerRadius: 8))
                .overlay(RoundedRectangle(cornerRadius: 8).strokeBorder(.quaternary))
                Text("The server keeps the last 10 earlier versions. Restoring one saves it as a new "
                    + "version; if its password differs, change it at the website too.")
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            } else {
                ProgressView()
                    .controlSize(.small)
                    .frame(maxWidth: .infinity, minHeight: 120)
            }
            if let error {
                Label(error, systemImage: "exclamationmark.triangle.fill")
                    .foregroundStyle(.red)
                    .fixedSize(horizontal: false, vertical: true)
            }
            HStack(spacing: 8) {
                // While it's saved, as other sheets show a save under way.
                if let restoringNow {
                    ProgressView()
                        .controlSize(.small)
                    Text("Restoring version \(restoringNow)\u{2026}")
                        .foregroundStyle(.secondary)
                }
                Spacer()
                // Always there, greyed out for the current version and those that can't be
                // opened here.
                Button("Restore This Version\u{2026}") { restoring = pickedEntry }
                    .disabled(!canRestore || restoringNow != nil)
                Button("Done") { dismiss() }
                    .keyboardShortcut(.defaultAction)
            }
        }
        .padding(20)
        .frame(width: 760)
        .keepsToWindowHeight()
        .onExitCommand { dismiss() }
        .task { await load() }
        .onChange(of: picked) { Task { await open() } }
        #if DEBUG
        .onChange(of: model.demoRestoresPicked) {
            if model.demoRestoresPicked, let entry = pickedEntry { Task { await restore(entry) } }
        }
        #endif
        .confirmationDialog(
            "Restore version \(restoring?.version ?? 0)?",
            isPresented: Binding(get: { restoring != nil }, set: { if !$0 { restoring = nil } })
        ) {
            Button("Restore") {
                if let entry = restoring { Task { await restore(entry) } }
            }
        } message: {
            Text("Everything in it, from its name to its notes, becomes the login's current "
                + "fields, as a new version. Who has the login stays the same.")
        }
    }

    private var canRestore: Bool {
        guard let entry = pickedEntry else { return false }
        return entry.readable && !entry.current && item.role != .view
    }

    // MARK: The versions

    private func versionList(_ entries: [HistoryEntry]) -> some View {
        List(selection: $picked) {
            ForEach(entries, id: \.version) { entry in
                HStack(alignment: .top, spacing: 8) {
                    Avatar(name: entry.author, size: 24)
                    VStack(alignment: .leading, spacing: 1) {
                        Text(entry.current ? "Now" : day(entry))
                            .fontWeight(.medium)
                        Text(changes(entry))
                            .font(.caption)
                            .foregroundStyle(.secondary)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }
                .padding(.vertical, 2)
                .opacity(entry.readable ? 1 : 0.5)
                .tag(entry.version)
            }
        }
        .listStyle(.sidebar)
        .scrollContentBackground(.hidden)
    }

    /// "Nov 21, 2026", or its version number when the server didn't say (before 0.7.0).
    private func day(_ entry: HistoryEntry) -> String {
        entry.savedAt.map {
            Date(timeIntervalSince1970: TimeInterval($0)).formatted(date: .abbreviated, time: .omitted)
        } ?? "Version \(entry.version)"
    }

    /// "Mo · Nov 21, 2026 at 5:26 PM · Version 4".
    private func saved(_ entry: HistoryEntry) -> String {
        let date = entry.savedAt.map {
            Date(timeIntervalSince1970: TimeInterval($0)).formatted(date: .abbreviated, time: .shortened)
        }
        return [entry.author, date, "Version \(entry.version)"].compactMap { $0 }.joined(separator: " · ")
    }

    private func changes(_ entry: HistoryEntry) -> String {
        if !entry.readable { return "From before it was shared with you" }
        if entry.changes == ["created"] { return "Created" }
        if entry.changes.isEmpty { return "Shared or moved" }
        let names = entry.changes.map { $0 == "website" ? "URL" : $0 }
        return "Changed the " + ListFormatter.localizedString(byJoining: names)
    }

    // MARK: The version picked

    @ViewBuilder
    private var detail: some View {
        if let entry = pickedEntry {
            if !entry.readable {
                ContentUnavailableView(
                    "Can't Be Opened Here", systemImage: "lock",
                    description: Text("This version is from before this login was shared with you."))
            } else if let opened, opened.version == entry.version {
                fields(entry, opened.fields)
            } else if let openError {
                Label(openError, systemImage: "exclamationmark.triangle.fill")
                    .foregroundStyle(.red)
                    .padding()
            } else {
                ProgressView()
                    .controlSize(.small)
            }
        }
    }

    /// Where each change shows, in the order the fields do: the first is scrolled to.
    private static let changeOrder = [
        "name", "website", "username", "sign-in", "archived", "password", "password's name", "one-time code",
        "custom fields", "description", "notes",
    ]

    private func fields(_ entry: HistoryEntry, _ version: HistoryVersion) -> some View {
        let changed = Set(entry.changes)
        let passwordName = version.passwordLabel.isEmpty ? "Password" : version.passwordLabel
        let first = Self.changeOrder.first { changed.contains($0) }
        return ScrollViewReader { proxy in
        Form {
            Section {
                VStack(alignment: .leading, spacing: 2) {
                    Text(entry.current ? "As it is now" : changes(entry))
                        .fontWeight(.medium)
                    Text(saved(entry))
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }
            }
            Section {
                // A field empty in this version shows only if this version emptied it.
                plainRow("Name", version.name, changed: changed.contains("name"))
                    .id("name")
                if !version.url.isEmpty || changed.contains("website") {
                    plainRow("URL", version.url, changed: changed.contains("website"))
                        .id("website")
                }
                if !version.username.isEmpty || changed.contains("username") {
                    plainRow("Username", version.username, changed: changed.contains("username")) {
                        model.copy(version.username, as: "username from version \(entry.version)", of: item)
                    }
                    .id("username")
                }
                // How it signed in, if not with its password, or that this version went back
                // to one.
                if !version.signIn.isEmpty || changed.contains("sign-in") {
                    plainRow(
                        "Sign in with", version.signIn.isEmpty ? "Password" : version.signInName,
                        changed: changed.contains("sign-in"))
                        .id("sign-in")
                }
                // Whether it was archived, and why, if this version archived or unarchived it.
                if version.archived || changed.contains("archived") {
                    plainRow(
                        "Archived",
                        version.archived ? (version.archiveReason.isEmpty ? "Yes" : version.archiveReason) : "No",
                        changed: changed.contains("archived"))
                        .id("archived")
                }
                if version.signIn.isEmpty {
                    secretRow(
                        passwordName, key: "password", value: version.password,
                        changed: changed.contains("password") || changed.contains("password's name"),
                        what: "\(ItemSummary.inSentence(passwordName)) from version \(entry.version)")
                        .id("password")
                }
                if version.hasOneTimeCode || changed.contains("one-time code") {
                    plainRow(
                        "One-time code", version.hasOneTimeCode ? "Set up" : "None",
                        changed: changed.contains("one-time code"))
                        .id("one-time code")
                }
                // Each as it was then: hidden, or shown as the username is.
                ForEach(Array(version.fields.enumerated()), id: \.element.name) { index, field in
                    Group {
                        if field.hidden {
                            secretRow(
                                field.name, key: "field:\(field.name)", value: field.value,
                                changed: changed.contains("custom fields"),
                                what: "\(field.name) from version \(entry.version)")
                        } else {
                            plainRow(field.name, field.value, changed: changed.contains("custom fields")) {
                                model.copy(field.value, as: "\(field.name) from version \(entry.version)", of: item)
                            }
                        }
                    }
                    .id(index == 0 ? "custom fields" : "field:\(field.name)")
                }
            }
            if !version.description.isEmpty || changed.contains("description") {
                Section {
                    Text(version.description.isEmpty ? "None" : version.description)
                        .foregroundStyle(version.description.isEmpty ? .tertiary : .primary)
                        .textSelection(.enabled)
                        .id("description")
                } header: {
                    sectionHeader("Description", changed: changed.contains("description"))
                }
            }
            Section {
                HStack(alignment: .firstTextBaseline) {
                    if shown.contains("notes") {
                        Text(version.notes.isEmpty ? "No notes" : version.notes)
                            .foregroundStyle(version.notes.isEmpty ? .tertiary : .primary)
                            .textSelection(.enabled)
                            .fixedSize(horizontal: false, vertical: true)
                    } else {
                        Text("Hidden")
                            .foregroundStyle(.secondary)
                    }
                    Spacer(minLength: 8)
                    RevealButton(what: "notes", shown: shown.contains("notes")) { toggle("notes") }
                }
                .id("notes")
            } header: {
                sectionHeader("Notes", changed: changed.contains("notes"))
            }
        }
        .formStyle(.grouped)
        .scrollContentBackground(.hidden)
        // What this version changed in view, wherever it is on the page.
        .onAppear {
            if let first { proxy.scrollTo(first == "password's name" ? "password" : first, anchor: .center) }
        }
        }
    }

    /// A field as the login's page shows it, marked if this version changed it.
    private func plainRow(
        _ label: String, _ value: String, changed: Bool, copy: (() -> Void)? = nil
    ) -> some View {
        HStack(spacing: 8) {
            Text(label)
            if changed { Badge("Changed") }
            Spacer(minLength: 8)
            Text(value.isEmpty ? "None" : value)
                .foregroundStyle(value.isEmpty ? .tertiary : .primary)
                .lineLimit(1)
                .truncationMode(.middle)
                .textSelection(.enabled)
            if let copy {
                Button(action: copy) { Image(systemName: "doc.on.doc") }
                    .buttonStyle(.borderless)
                    .help("Copy")
            }
        }
        .frame(minHeight: loginRowHeight)
    }

    /// A secret, hidden until its eye shows it, copied as the login's page copies one.
    private func secretRow(
        _ label: String, key: String, value: String, changed: Bool, what: String
    ) -> some View {
        HStack(spacing: 8) {
            Text(label)
            if changed { Badge("Changed") }
            Spacer(minLength: 8)
            if shown.contains(key) {
                Text(value.isEmpty ? "None" : value)
                    .font(.system(.body, design: .monospaced))
                    .foregroundStyle(value.isEmpty ? .tertiary : .primary)
                    .lineLimit(1)
                    .truncationMode(.middle)
                    .textSelection(.enabled)
            } else {
                Text("••••••••••••")
                    .font(.system(.body, design: .monospaced))
            }
            RevealButton(what: ItemSummary.inSentence(label), shown: shown.contains(key)) { toggle(key) }
            Button {
                model.copyFromHistory(value, as: what, of: item)
            } label: {
                Image(systemName: "doc.on.doc")
            }
            .buttonStyle(.borderless)
            .help("Copy (cleared after 30 seconds)")
            .disabled(value.isEmpty)
        }
        .frame(minHeight: loginRowHeight)
    }

    private func sectionHeader(_ title: String, changed: Bool) -> some View {
        HStack(spacing: 8) {
            Text(title)
            if changed { Badge("Changed") }
        }
    }

    private func toggle(_ key: String) {
        if shown.contains(key) { shown.remove(key) } else { shown.insert(key) }
    }

    // MARK: Loading and restoring

    private func load() async {
        do {
            let loaded = try await model.history(of: item)
            entries = loaded
            loadError = nil
            // The version before the current one, the likeliest to look at; or the only one.
            if picked == nil || !loaded.contains(where: { $0.version == picked }) {
                picked = loaded.first { !$0.current && $0.readable }?.version ?? loaded.first?.version
            }
        } catch {
            loadError = describe(error)
        }
    }

    /// Opens the version picked, hiding what was shown of the one before.
    private func open() async {
        shown = []
        openError = nil
        guard let entry = pickedEntry, entry.readable else { return }
        let version = entry.version
        do {
            let fields = try await model.historyVersion(of: item, version: version)
            if picked == version { opened = (version, fields) }
        } catch let failure {
            if picked == version { openError = describe(failure) }
        }
    }

    /// Restores a version, then closes, as Pages goes back to the document after restoring
    /// one of its versions: the login's page shows it. If someone saved another version first,
    /// nothing was saved, and the main window says so. If it fails, the sheet stays, saying why.
    private func restore(_ entry: HistoryEntry) async {
        error = nil
        restoringNow = entry.version
        defer { restoringNow = nil }
        do {
            let conflict = try await model.restore(item, version: entry.version)
            dismiss()
            if let conflict { model.say(conflict) }
        } catch let failure {
            error = describe(failure)
        }
    }
}

/// Adds another device to this account: shows the line to paste into it, waits for it,
/// then takes the code it shows and sends it the account, sealed so only it can open it.
private struct AddDeviceSheet: View {
    let model: AppModel
    @State private var line: String?
    @State private var newDevice: String?
    @State private var code = ""
    @State private var loadError: String?
    @State private var sent = false

    var body: some View {
        SheetScaffold(
            width: 520, title: "Add a Device", actionTitle: "Send",
            canAct: newDevice != nil && !code.trimmed.isEmpty
        ) {
            _ = try await model.sendAccount(toNewDevice: code)
            model.noteAddedDevice()
            sent = true
            return true
        } content: {
            if let loadError {
                Label(loadError, systemImage: "exclamationmark.triangle.fill")
                    .foregroundStyle(.red)
                    .fixedSize(horizontal: false, vertical: true)
            } else if let line {
                Form {
                    Section {
                        LineRow(line: line) { model.copyLine(line) }
                    } header: {
                        Text("1. Paste this line on the new device")
                    } footer: {
                        FormFooter("In Keystead, choose \u{201C}Add this Mac\u{201D} and paste it. On "
                            + "the command line, run it.")
                    }
                    Section {
                        if newDevice != nil {
                            CodeField("Code", text: $code, example: "1a2b-3c4d-5e6f-7a8b-9c0d")
                        } else {
                            WaitingRow(text: "Waiting for the new device, for up to ten minutes…")
                        }
                    } header: {
                        Text(newDevice.map { "2. Type the code \u{201C}\($0)\u{201D} shows" }
                            ?? "2. Type the code it shows")
                    } footer: {
                        FormFooter("Typing it checks that your account goes to that device and "
                            + "nowhere else. Then Touch ID confirms sending it.")
                    }
                }
                .sheetForm()
                .animation(.snappy(duration: 0.25), value: newDevice)
            } else {
                ProgressView()
                    .controlSize(.small)
                    .frame(maxWidth: .infinity, minHeight: 120)
            }
        }
        .task { await run() }
        .onDisappear {
            if !sent { Task { await model.cancelAddingDevice() } }
        }
    }

    /// Starts, then asks every two seconds whether the new device has joined.
    private func run() async {
        do {
            line = try await model.startAddingDevice()
            while newDevice == nil && !Task.isCancelled {
                newDevice = try await model.newDevice()
                if newDevice == nil { try await Task.sleep(for: .seconds(2)) }
            }
        } catch is CancellationError {
            return
        } catch {
            loadError = describe(error)
        }
    }
}

/// Imports logins from a Passbolt export, or a KeePass or KeePassXC file: choose the file,
/// open it with its passphrase, look at what would happen, then import.
/// The Open panel that starts an import, as Mac apps' Import commands do; the sheet then asks
/// for the file's passphrase.
@MainActor
func chooseFileToImport() -> URL? {
    let panel = NSOpenPanel()
    panel.allowedContentTypes = [UTType(filenameExtension: "kdbx") ?? .data]
    panel.message = "Choose a KeePass file (.kdbx): one from KeePass or KeePassXC, or a Passbolt "
        + "export (in Passbolt, choose Export and the KDBX format)."
    return panel.runModal() == .OK ? panel.url : nil
}

private struct ImportSheet: View {
    let model: AppModel
    let file: URL
    @State private var passphrase = ""
    @FocusState private var passphraseFocused: Bool
    /// Passphrases that didn't open the file. After three, the note says the file may be
    /// damaged, as the login window shows a hint after three wrong passwords.
    @State private var wrongTries = 0
    @State private var export: LoginExport?
    @State private var preview: ImportPreview?
    /// Where logins in no folder go: nowhere (they stay yours), or this folder.
    @State private var intoFolder = false
    @State private var unfiledFolder = "Imported"
    @State private var result: ImportResult?
    @State private var replanTask: Task<Void, Never>?

    private var unfiled: String? { intoFolder && !unfiledFolder.trimmed.isEmpty ? unfiledFolder.trimmed : nil }

    var body: some View {
        SheetScaffold(
            width: 500, title: "Import Logins",
            actionTitle: result != nil ? "Done" : preview != nil ? "Import \(toImport) Logins" : "Open",
            canAct: result != nil || (preview != nil && toImport > 0)
                || (preview == nil && !passphrase.isEmpty),
            showsCancel: result == nil,
            progress: model.jobProgress, progressPast: "Imported",
            stop: { model.stopJob() }
        ) {
            if result != nil { return true }
            if let export {
                result = try await model.runImport(export, unfiled: unfiled)
                return false
            }
            // The field empties at once, as Mac password prompts do: after a wrong one it's
            // ready to type again, and the passphrase isn't kept once used.
            let typed = passphrase
            passphrase = ""
            do {
                let data = try Data(contentsOf: file)
                let export = try await model.readExport(data, passphrase: typed)
                preview = try await model.planImport(export, unfiled: unfiled)
                self.export = export
            } catch CoreError.WrongPassphrase(_) {
                // As macOS's password prompts: the sheet shakes, the field is empty and ready
                // for another try, and there's no message. VoiceOver hears it.
                wrongTries += 1
                NSApp.keyWindow?.shake()
                NSAccessibility.post(
                    element: NSApp as Any, notification: .announcementRequested,
                    userInfo: [.announcement: "Wrong passphrase", .priority: NSAccessibilityPriorityLevel.high.rawValue])
                passphraseFocused = true
                return false
            } catch {
                passphraseFocused = true
                throw error
            }
            return false
        } content: {
            if let result {
                Outcome(
                    title: (result.stopped
                        ? "Imported \(result.added) of \(toImport) logins"
                        : "Imported \(result.added) \(result.added == 1 ? "login" : "logins")")
                        + (result.foldersCreated > 0 ? " into \(result.foldersCreated) new folders" : ""),
                    detail: (result.stopped
                        ? "Stopped. Importing the file again leaves out those already here and "
                            + "brings the rest. "
                        : "")
                        + "New folders are yours alone until you share them, for example with a group.")
            } else if let preview {
                // As the Delete Folder sheet lays it out: a sentence, the folders in a box
                // that scrolls on its own, nested as the sidebar shows them, then what else
                // to know. The sheet keeps its size however many folders there are.
                VStack(alignment: .leading, spacing: 10) {
                    Text(summary(preview))
                        .fixedSize(horizontal: false, vertical: true)
                    RowBox(count: preview.folders.count + (preview.own > 0 ? 1 : 0)) {
                        ForEach(preview.folders, id: \.name) { folderRow($0) }
                        if preview.own > 0 {
                            countRow(
                                "In no folder", symbol: "person", help: "Yours alone until you share them",
                                count: preview.own, depth: 0)
                        }
                    }
                    VStack(alignment: .leading, spacing: 2) {
                        ForEach(notes(preview), id: \.self) { note in
                            Text(note)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                    }
                    .font(.callout)
                    .foregroundStyle(.secondary)
                    if preview.own > 0 || intoFolder {
                        HStack {
                            Toggle("Put logins in no folder into", isOn: $intoFolder)
                                .toggleStyle(.checkbox)
                            TextField("Folder name", text: $unfiledFolder)
                                .textFieldStyle(.roundedBorder)
                                .disabled(!intoFolder)
                        }
                        .padding(.top, 4)
                    }
                }
                // What's being imported can't change part way.
                .disabled(model.jobProgress != nil)
            } else {
                Form {
                    Section {
                        LabeledContent("File") {
                            HStack(spacing: 6) {
                                Image(nsImage: NSWorkspace.shared.icon(forFile: file.path))
                                    .resizable()
                                    .frame(width: 16, height: 16)
                                Text(file.lastPathComponent)
                                    .lineLimit(1)
                                    .truncationMode(.middle)
                            }
                        }
                        SecureField("Passphrase", text: $passphrase, prompt: Text("The one it was exported with"))
                            .focused($passphraseFocused)
                    } footer: {
                        // A damaged file can fail as a wrong passphrase would: after a few
                        // tries, say so, in place of the note, so the sheet keeps its size.
                        FormFooter(wrongTries >= 3
                            ? "Sure of the passphrase? The file may be damaged: export it again."
                            : "Nothing is saved until you've seen what would be imported.")
                    }
                }
                .sheetForm()
                .onAppear { passphraseFocused = true }
            }
        }
        .onChange(of: intoFolder) {
            replanTask?.cancel()
            replanTask = Task { await replan() }
        }
        .onChange(of: unfiledFolder) {
            replanTask?.cancel()
            replanTask = Task {
                try? await Task.sleep(for: .milliseconds(200))
                guard !Task.isCancelled else { return }
                await replan()
            }
        }
        .onDisappear { replanTask?.cancel() }
        #if DEBUG
        .task {
            // In the demo, passbolt-export.kdbx shows its logins at once; another file asks
            // for its passphrase.
            if model.isDemo && file.lastPathComponent == AppModel.demoImportFile.lastPathComponent {
                preview = AppModel.demoImportPreview
            }
        }
        #endif
    }

    /// What goes where, above the folders: "102 logins in “export.kdbx”: 97 into 16
    /// folders, 15 of them new, and 5 into no folder."
    private func summary(_ preview: ImportPreview) -> String {
        let folders = preview.folders.count
        let new = preview.folders.filter(\.new).count
        let inFolders = Int(toImport) - Int(preview.own)
        var parts: [String] = []
        if folders > 0 {
            var part = "\(inFolders) into \(folders == 1 ? "1 folder" : "\(folders) folders")"
            if new > 0 {
                part += new == folders ? (folders == 1 ? ", a new one" : ", all new") : ", \(new) of them new"
            }
            parts.append(part)
        }
        if preview.own > 0 {
            parts.append("\(preview.own) into no folder")
        }
        var text = "\(AppModel.logins(toImport)) in \u{201C}\(file.lastPathComponent)\u{201D}: "
            + ListFormatter.localizedString(byJoining: parts) + "."
        if new > 0 || preview.own > 0 {
            text += " New folders and logins in none are yours alone until you share them."
        }
        return text
    }

    /// A folder, by its last name, indented under the ones it's in, as the sidebar nests
    /// them. A new one has Finder's new-folder symbol.
    private func folderRow(_ folder: ImportFolderSummary) -> some View {
        let path = folder.name.components(separatedBy: FolderNode.separator)
        return countRow(
            path.last ?? folder.name, symbol: folder.new ? "folder.badge.plus" : "folder",
            help: folder.new ? "A new folder, yours alone until you share it" : "A folder you have",
            count: folder.logins, depth: path.count - 1)
    }

    /// A folder, or logins in none, and how many logins would go there; none for a level
    /// that only holds folders.
    private func countRow(_ name: String, symbol: String, help: String, count: UInt32, depth: Int) -> some View {
        HStack(spacing: 6) {
            Image(systemName: symbol)
                .foregroundStyle(.secondary)
                .frame(width: 22)
                .help(help)
            Text(name)
                .lineLimit(1)
                .truncationMode(.middle)
            Spacer(minLength: 8)
            if count > 0 {
                Text(count == 1 ? "1 login" : "\(count) logins")
                    .font(.callout)
                    .monospacedDigit()
                    .foregroundStyle(.secondary)
            }
        }
        .padding(.leading, CGFloat(depth) * 18)
    }

    private var toImport: UInt32 {
        guard let preview else { return 0 }
        return preview.folders.reduce(preview.own) { $0 + $1.logins }
    }

    private func notes(_ preview: ImportPreview) -> [String] {
        var notes: [String] = []
        if preview.duplicates > 0 {
            notes.append("\(preview.duplicates) already here (same folder, name and username) are left out.")
        }
        for folder in preview.viewOnly {
            notes.append("\(folder.logins) in \u{201C}\(folder.name)\u{201D} are left out: you can only view it.")
        }
        if preview.oneTimeCodes > 0 {
            notes.append("\(preview.oneTimeCodes) come with one-time codes.")
        }
        if preview.customFields > 0 {
            notes.append(preview.fieldsIntoNotes
                ? "\(preview.customFields) have fields of their own, which go into their notes: "
                    + "the server is older than 0.21.0 and can't keep them as custom fields."
                : "\(preview.customFields) come with custom fields.")
        }
        return notes
    }

    private func replan() async {
        guard let export, result == nil else { return }
        preview = try? await model.planImport(export, unfiled: unfiled)
    }
}

/// The owner helps someone who lost every device and their Recovery Kit: a line to send
/// them, then the fingerprint their new Mac shows, to approve its new keys.
private struct HelpRecoverSheet: View {
    let model: AppModel
    let user: User
    @Environment(\.dismiss) private var dismiss
    /// The line made here; one made earlier isn't shown again.
    @State private var line: String?
    @State private var request: PendingRecovery?
    @State private var loaded = false
    @State private var fingerprint = ""
    @State private var busy = false
    @State private var error: String?
    @State private var approved: RecoveryApproval?
    /// Sign out their devices when making the line.
    @State private var signOut = false
    @State private var signedOut = false

    private var claimed: Bool { request?.claimed == true }
    /// They're changing their Recovery Kit from a device they have, not recovering.
    private var kitChange: Bool { request?.kitChange ?? user.kitChange }

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            HStack(spacing: 10) {
                Avatar(user, size: 28)
                Text(kitChange ? "Approve \(user.name)'s New Recovery Kit" : "Help \(user.name) Recover")
                    .font(.title3.weight(.semibold))
            }
            if let approved, kitChange {
                Outcome(
                    symbol: "checkmark.seal.fill",
                    title: "\(approved.name)'s new Recovery Kit is approved",
                    detail: "The device they changed it on moves to it at its next sync, and their "
                        + "other devices are signed out. Their old kit opens nothing any more.")
            } else if let approved {
                Outcome(
                    symbol: "checkmark.seal.fill",
                    title: "\(approved.name)'s new keys are approved",
                    detail: "Their old devices no longer work. What's shared with them comes back as "
                        + "everyone's Keystead syncs."
                        + (approved.ownLogins
                            ? ""
                            : " Their own logins and the folders only they were in don't come back: "
                                + "escrow was off."))
            } else if !loaded {
                ProgressView()
                    .controlSize(.small)
                    .frame(maxWidth: .infinity, minHeight: 100)
            } else if claimed, kitChange {
                Text("\(user.name) is changing their Recovery Kit. Ask them to read out the "
                    + "fingerprint their device shows for it, in person or on a call, and type it here.")
                    .fixedSize(horizontal: false, vertical: true)
                Form {
                    Section {
                        CodeField("Fingerprint", text: $fingerprint)
                    } footer: {
                        FormFooter("If it doesn't match, don't approve: someone with their old kit may "
                            + "have started it. Their other devices are signed out when you approve; "
                            + "the one that started it stays.")
                    }
                }
                .sheetForm()
            } else if let request, claimed {
                Text("\(user.name)'s new Mac is ready. Ask them to read out the fingerprint it "
                    + "shows, in person or on a call, and type it here.")
                    .fixedSize(horizontal: false, vertical: true)
                Form {
                    Section {
                        CodeField("Fingerprint", text: $fingerprint)
                    } footer: {
                        FormFooter("If it doesn't match, don't approve: someone else may have used "
                            + "the line. "
                            + (request.escrow
                                ? "Their own logins and folders come back too: they're in escrow."
                                : "Their own logins and the folders only they're in won't come "
                                    + "back: escrow is off."))
                    }
                }
                .sheetForm()
            } else {
                if line == nil && request == nil {
                    Text("Make \(user.name) a one-time line. With it, their new Mac asks for new "
                        + "keys, and you approve them once they read you its fingerprint.")
                        .fixedSize(horizontal: false, vertical: true)
                }
                Form {
                    if let line {
                        Section {
                            LineRow(line: line) { model.copyLine(line) }
                        } header: {
                            Text("Send \(user.name) this line, privately")
                        } footer: {
                            FormFooter("For example in a direct message. On a new Mac they choose "
                                + "\u{201C}Recover your account\u{201D}, then \u{201C}Recover with your "
                                + "team owner's help\u{201D}, and paste it. It works once, for a week.")
                        }
                    } else if request != nil {
                        Section {
                            Text("A line was sent earlier. Make a new one if they don't have it; the "
                                + "old one stops working.")
                                .foregroundStyle(.secondary)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                    }
                    if line != nil || request != nil {
                        Section {
                            WaitingRow(text: "Waiting for \(user.name) to use it\u{2026}")
                        }
                    }
                    if signedOut {
                        Section {
                            Label("\(user.name)'s devices are signed out.", systemImage: "checkmark.circle")
                                .foregroundStyle(.secondary)
                        }
                    } else if line == nil {
                        Section {
                            Toggle("Sign out \(user.name)'s devices now", isOn: $signOut)
                        } footer: {
                            FormFooter("A lost device that still works could cancel this recovery. If "
                                + "\(user.name) still has one after all, their Recovery Kit gets them "
                                + "back in.")
                        }
                    }
                }
                .sheetForm()
            }
            if let error {
                Label(error, systemImage: "exclamationmark.triangle.fill")
                    .foregroundStyle(.red)
                    .fixedSize(horizontal: false, vertical: true)
            }
            HStack {
                if approved == nil && request != nil {
                    Button(role: .destructive) {
                        run { try await cancel() }
                    } label: {
                        Text(kitChange ? "Cancel Change" : "Cancel Recovery")
                            .foregroundStyle(.red)
                    }
                    .disabled(busy)
                }
                if busy {
                    ProgressView().controlSize(.small)
                }
                Spacer()
                if approved != nil {
                    Button("Done") { dismiss() }
                        .keyboardShortcut(.defaultAction)
                } else if claimed {
                    Button("Close") { dismiss() }
                        .keyboardShortcut(.cancelAction)
                    Button("Approve") { run { try await approve() } }
                        .keyboardShortcut(.defaultAction)
                        .disabled(fingerprint.trimmed.isEmpty || busy)
                } else {
                    Button("Close") { dismiss() }
                        .keyboardShortcut(.cancelAction)
                    Button(line == nil && request == nil ? "Create Line" : "New Line") {
                        run { try await start() }
                    }
                    .keyboardShortcut(line == nil ? .defaultAction : nil)
                    .disabled(busy)
                }
            }
        }
        .padding(20)
        .frame(width: 520)
        .animation(.snappy(duration: 0.25), value: claimed)
        .animation(.snappy(duration: 0.25), value: line)
        .task { await watch() }
    }

    /// Where the recovery stands, asked again every few seconds until their new Mac is ready.
    private func watch() async {
        while !Task.isCancelled && approved == nil {
            do {
                request = try await model.recoveryRequest(for: user)
            } catch let failure {
                error = describe(failure)
            }
            loaded = true
            if claimed { return }
            try? await Task.sleep(for: .seconds(3))
        }
    }

    private func start() async throws {
        line = try await model.startRecovery(for: user, signOutDevices: signOut)
        signedOut = signedOut || signOut
        request = try await model.recoveryRequest(for: user)
    }

    private func approve() async throws {
        approved = try await model.approveRecovery(for: user, fingerprint: fingerprint)
    }

    private func cancel() async throws {
        try await model.cancelRecovery(for: user.userId)
        dismiss()
    }

    private func run(_ action: @escaping () async throws -> Void) {
        busy = true
        error = nil
        Task {
            do {
                try await action()
            } catch let failure {
                error = describe(failure)
            }
            busy = false
        }
    }
}

/// Exports every login you can open to a KeePass file encrypted with a passphrase.
private struct ExportLoginsSheet: View {
    let model: AppModel
    @State private var passphrase = ""
    @State private var again = ""
    @State private var result: (logins: UInt32, leftOut: UInt32, file: String)?

    private let minimum = Int(minExportPassphrase())
    private var long: Bool { passphrase.count >= minimum }
    private var matches: Bool { passphrase == again }

    var body: some View {
        SheetScaffold(
            width: 500, title: "Export Logins", actionTitle: result == nil ? "Export…" : "Done",
            canAct: result != nil || (long && matches),
            showsCancel: result == nil
        ) {
            if result != nil { return true }
            guard let url = chooseFile() else { return false }
            let exported = try await model.exportLogins(to: url, passphrase: passphrase)
            passphrase = ""
            again = ""
            result = (exported.logins, exported.leftOut, url.lastPathComponent)
            return false
        } content: {
            if let result {
                Text("Exported \(result.logins) \(result.logins == 1 ? "login" : "logins") to "
                    + "\(result.file).")
                Text("KeePassXC and KeePass open it with the passphrase, and Import reads it back. "
                    + "Keep the file and the passphrase safe, and apart.")
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
                if result.leftOut > 0 {
                    Text("\(result.leftOut) couldn't be opened here and were left out; a newer "
                        + "Keystead may have saved them.")
                        .font(.caption)
                        .foregroundStyle(.orange)
                        .fixedSize(horizontal: false, vertical: true)
                }
            } else {
                Text("Saves every login you can open, \(model.items.count) in all, to a KeePass "
                    + "file (.kdbx), with folders as groups and one-time codes kept. KeePassXC and "
                    + "KeePass open it, and Import reads it back.")
                    .fixedSize(horizontal: false, vertical: true)
                Text("It's encrypted with the passphrase you choose here: anyone with the file "
                    + "and the passphrase can read every password in it.")
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
                Form {
                    SecureField("Passphrase", text: $passphrase,
                                prompt: Text("At least \(minimum) characters"))
                    SecureField("Again", text: $again, prompt: Text("The same passphrase"))
                }
                .sheetForm()
                if !again.isEmpty && !matches {
                    Text("The passphrases don't match.")
                        .font(.caption)
                        .foregroundStyle(.orange)
                }
            }
        }
    }

    private func chooseFile() -> URL? {
        let panel = NSSavePanel()
        panel.allowedContentTypes = [UTType(filenameExtension: "kdbx") ?? .data]
        panel.nameFieldStringValue =
            "Keystead \(Date.now.formatted(.iso8601.year().month().day())).kdbx"
        panel.message = "Choose where to save the export."
        return panel.runModal() == .OK ? panel.url : nil
    }
}

/// Renames a folder; the folders inside it that you manage follow.
private struct RenameFolderSheet: View {
    let model: AppModel
    let folder: String
    @State private var name: String

    init(model: AppModel, folder: String) {
        self.model = model
        self.folder = folder
        _name = State(initialValue: folder)
    }

    private var exists: Bool { name.trimmed != folder && model.folders.contains(name.trimmed) }

    var body: some View {
        SheetScaffold(
            title: "Rename \u{201C}\(folder)\u{201D}", actionTitle: "Rename",
            canAct: !name.trimmed.isEmpty && !exists && name.trimmed != folder
        ) {
            try await model.rename(folder: folder, to: name)
            return true
        } content: {
            Form {
                TextField("Name", text: $name)
            }
            .sheetForm()
            if exists {
                Text("There's already a folder with that name.")
                    .font(.caption)
                    .foregroundStyle(.orange)
            }
            Text(caption)
                .font(.caption)
                .foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
        }
    }

    private var caption: String {
        var text = "Everyone in it sees the new name. Name it \u{201C}Parent / Name\u{201D} to "
            + "show it inside another folder; who can open it stays the same."
        let inside = model.folders.filter { $0.hasPrefix(folder + " / ") }.count
        if inside == 1 {
            text += " The folder inside it is renamed too, if you manage it."
        } else if inside > 1 {
            text += " The \(inside) folders inside it are renamed too, where you manage them."
        }
        return text
    }
}

/// Asks before deleting a folder: what goes with it for good, and what stays.
private struct DeleteFolderSheet: View {
    let model: AppModel
    /// The folders chosen: one, or several selected in the sidebar.
    let folders: [String]
    @Environment(\.dismiss) private var dismiss
    @State private var plan: FolderDeletion?
    /// Delete the folders inside them too: those you manage.
    @State private var withInside = false
    @State private var busy = false
    @State private var error: String?

    private var one: Bool { folders.count == 1 }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text(one ? "Delete \u{201C}\(folders[0])\u{201D}?" : "Delete \(folders.count) Folders?")
                .font(.title3.weight(.semibold))
            if let plan {
                if !one {
                    list(plan.folders) { chosenRow($0) }
                }
                ForEach(consequence(plan), id: \.self) { paragraph in
                    Text(paragraph)
                        .fixedSize(horizontal: false, vertical: true)
                }
                if !plan.inside.isEmpty {
                    inside(plan)
                }
            } else if error == nil {
                ProgressView().controlSize(.small)
            }
            if let error {
                Label(error, systemImage: "exclamationmark.triangle.fill")
                    .foregroundStyle(.red)
                    .fixedSize(horizontal: false, vertical: true)
            }
            if let progress = model.jobProgress {
                ProgressCountBar(progress: progress)
            }
            HStack {
                Spacer()
                // Return cancels; deleting takes a deliberate click. Once it's started, it
                // can't be: the sheet closes when it's done.
                Button("Cancel") { dismiss() }
                    .keyboardShortcut(.defaultAction)
                    .disabled(deleting)
                Button(role: .destructive) {
                    Task { await delete() }
                } label: {
                    Text(actionTitle)
                        .foregroundStyle(.red)
                }
                .disabled(plan == nil || deleting)
            }
        }
        .padding(20)
        .frame(width: 460)
        .keepsToWindowHeight()
        .task { await load() }
    }

    private var deleting: Bool { busy || model.jobProgress != nil }

    /// Folders in a box that scrolls past a few.
    private func list(
        _ folders: [FolderContents], @ViewBuilder row: @escaping (FolderContents) -> some View
    ) -> some View {
        RowBox(count: folders.count) {
            ForEach(folders, id: \.name) { row($0) }
        }
    }

    /// The folders inside: a checkbox to delete them too, and their list.
    @ViewBuilder
    private func inside(_ plan: FolderDeletion) -> some View {
        let managed = plan.inside.filter(\.manage)
        let them = one ? "it" : "them"
        VStack(alignment: .leading, spacing: 8) {
            if managed.isEmpty {
                Text("\(count(plan.inside.count, "folder")) inside \(them) stay, with their logins: "
                    + "you don't manage \(plan.inside.count == 1 ? "it" : "them").")
                    .fixedSize(horizontal: false, vertical: true)
            } else {
                Toggle(isOn: $withInside) {
                    Text("Also delete the \(count(managed.count, "folder")) inside \(them), with "
                        + "their " + count(managed.reduce(0) { $0 + $1.logins }, "login"))
                        .fixedSize(horizontal: false, vertical: true)
                }
                .toggleStyle(.checkbox)
                if !withInside {
                    Text("Otherwise \(plan.inside.count == 1 ? "it stays" : "they stay"), with "
                        + "\(plan.inside.count == 1 ? "its" : "their") logins.")
                        .font(.callout)
                        .foregroundStyle(.secondary)
                }
            }
            list(plan.inside) { insideRow($0) }
        }
    }

    /// A folder chosen, by its full name, with its logins.
    private func chosenRow(_ folder: FolderContents) -> some View {
        HStack(spacing: 6) {
            Image(systemName: "folder")
                .foregroundStyle(.secondary)
            Text(folder.name)
                .lineLimit(1)
                .truncationMode(.middle)
            Spacer(minLength: 8)
            Text(count(folder.logins, "login"))
                .font(.callout)
                .monospacedDigit()
                .foregroundStyle(.secondary)
        }
    }

    /// A folder inside, with what happens to it: by its name under the one being deleted,
    /// or its full name when several are.
    private func insideRow(_ inside: FolderContents) -> some View {
        let goes = withInside && inside.manage
        let name = one
            ? String(inside.name.dropFirst(folders[0].count + FolderNode.separator.count))
            : inside.name
        return HStack(spacing: 6) {
            Image(systemName: "folder")
                .foregroundStyle(.secondary)
            Text(name)
                .lineLimit(1)
                .truncationMode(.middle)
            Spacer(minLength: 8)
            Group {
                if withInside && !inside.manage {
                    Text("Stays: you don't manage it")
                } else {
                    Text(count(inside.logins, "login"))
                        .monospacedDigit()
                }
            }
            .font(.callout)
            .foregroundStyle(.secondary)
        }
        .foregroundStyle(goes || !withInside ? .primary : .secondary)
    }

    /// The folders deleted, with the logins agreed for each: those chosen, and with the
    /// checkbox, those inside them you manage.
    private func chosen(_ plan: FolderDeletion) -> [FolderToDelete] {
        let inside = withInside ? plan.inside.filter(\.manage) : []
        return (plan.folders + inside).map { FolderToDelete(name: $0.name, logins: $0.logins) }
    }

    private var totals: (folders: Int, logins: UInt64, unreadable: UInt64, toChange: UInt64) {
        guard let plan else { return (folders.count, 0, 0, 0) }
        let all = plan.folders + (withInside ? plan.inside.filter(\.manage) : [])
        return (
            all.count,
            all.reduce(0) { $0 + $1.logins },
            all.reduce(0) { $0 + $1.unreadable },
            all.reduce(0) { $0 + $1.toChange })
    }

    private var actionTitle: String {
        let (folders, logins, _, _) = totals
        let what = folders == 1 ? "Folder" : "\(folders) Folders"
        switch logins {
        case 0: return "Delete \(what)"
        case 1: return "Delete \(what) and 1 Login"
        default: return "Delete \(what) and \(logins) Logins"
        }
    }

    private func count(_ number: some BinaryInteger, _ noun: String) -> String {
        number == 1 ? "1 \(noun)" : "\(number) \(noun)s"
    }

    /// What goes, and where to, a paragraph each.
    private func consequence(_ plan: FolderDeletion) -> [String] {
        let (folders, logins, unreadable, toChange) = totals
        let it = folders == 1 ? "it" : "them"
        var parts: [String]
        switch logins {
        case 0:
            parts = ["Everyone in \(it) loses \(it). \(folders == 1 ? "It has" : "They have") no logins."]
        case 1:
            parts = ["Everyone in \(it) loses \(it). The login in \(it) is deleted for everyone, "
                + "including anyone it's shared with directly. Recently Deleted keeps it for 30 "
                + "days; brought back, it's yours alone, without the folder or the people who "
                + "had it."]
        default:
            parts = ["Everyone in \(it) loses \(it). The \(logins) logins in \(it) are deleted for "
                + "everyone, including anyone they're shared with directly. Recently Deleted "
                + "keeps them for 30 days; brought back, each is yours alone, without the folder "
                + "or the people who had it."]
        }
        if unreadable > 0 {
            parts.append((unreadable == 1
                ? "One of them, saved by a newer Keystead, can't be opened here, so it goes "
                : "\(unreadable) of them, saved by a newer Keystead, can't be opened here, so "
                    + "they go ")
                + "for good.")
        }
        if toChange == 1 {
            parts.append("One of their passwords is on To Change, which deleting forgets: if the "
                + "account stays, change that password at its website first.")
        } else if toChange > 1 {
            parts.append("\(toChange) of their passwords are on To Change, which deleting "
                + "forgets: if those accounts stay, change their passwords first.")
        }
        return parts
    }

    private func load() async {
        do {
            plan = try await model.deletion(of: folders)
            #if DEBUG
            if model.isDemo { withInside = model.demoDeletesInside }
            #endif
        } catch let failure {
            error = describe(failure)
        }
    }

    private func delete() async {
        guard let plan else { return }
        busy = true
        do {
            try await model.delete(folders: chosen(plan))
            dismiss()
        } catch let failure {
            error = describe(failure)
            // Someone may have added or deleted a login meanwhile, or some went before it
            // stopped: show what's there now.
            self.plan = try? await model.deletion(of: folders)
        }
        busy = false
    }
}

/// How far deleting has got: a bar, and how many logins have gone, as Finder's progress
/// shows for files.
private struct ProgressCountBar: View {
    let progress: AppModel.ProgressCount
    /// What's been done to them so far: "Deleted 18 of 36 logins".
    var past = "Deleted"

    private var working: String {
        switch past {
        case "Imported": "Importing\u{2026}"
        case "Recovered": "Recovering\u{2026}"
        case "Shared": "Sharing\u{2026}"
        default: "Deleting\u{2026}"
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            if progress.total == 0 {
                // Before the count is known, or folders with no logins.
                ProgressView()
                    .progressViewStyle(.linear)
                Text(working)
                    .font(.callout)
                    .foregroundStyle(.secondary)
            } else {
                ProgressView(value: Double(progress.done), total: Double(progress.total))
                Text("\(past) \(progress.done) of \(progress.total) \(progress.total == 1 ? "login" : "logins")")
                    .font(.callout)
                    .monospacedDigit()
                    .foregroundStyle(.secondary)
            }
        }
    }
}

/// Logins in Recently Deleted being deleted for good or recovered: how far it's got, and
/// Stop, as Finder shows while emptying the Trash. It closes itself when done.
private struct DeletedJobSheet: View {
    let model: AppModel
    let recovering: Bool
    @State private var stopping = false

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text(recovering ? "Recovering Logins" : "Deleting Logins for Good")
                .font(.title3.weight(.semibold))
            if let progress = model.jobProgress {
                ProgressCountBar(progress: progress, past: recovering ? "Recovered" : "Deleted")
            }
            HStack {
                Spacer()
                Button(stopping ? "Stopping\u{2026}" : "Stop") {
                    stopping = true
                    model.stopJob()
                }
                .keyboardShortcut(.cancelAction)
                .disabled(stopping)
            }
        }
        .padding(20)
        .frame(width: 400)
        .interactiveDismissDisabled()
    }
}

/// Asks before deleting a login, and says who loses it.
private struct DeleteLoginSheet: View {
    let model: AppModel
    let item: ItemSummary
    @Environment(\.dismiss) private var dismiss
    @State private var busy = false
    @State private var note: String?

    /// Everyone and every group it's shared with directly, as they read in a sentence.
    private var sharedWith: [String] {
        item.sharedWith + item.sharedWithGroups.map { "everyone in \($0)" }
    }

    /// Who loses the login, and whether it can come back, in a sentence or two.
    private var consequence: String {
        let people = ListFormatter.localizedString(byJoining: sharedWith)
        let whoLoses: String
        if let folder = item.folder {
            whoLoses = sharedWith.isEmpty
                ? "everyone in \u{201C}\(folder)\u{201D}"
                : "everyone in \u{201C}\(folder)\u{201D} and for \(people)"
        } else if item.sharedWithMe {
            let others = ([item.owner].compactMap { $0 } + sharedWith)
            whoLoses = (others.isEmpty
                ? "everyone it's shared with"
                : ListFormatter.localizedString(byJoining: others)) + " as well as for you"
        } else if sharedWith.isEmpty {
            return model.keepsDeleted == true
                ? "Only you have this login. Recently Deleted can bring it back for 30 days."
                : "Only you have this login. Once deleted, it can't be brought back."
        } else {
            whoLoses = "you and for \(people)"
        }
        return model.keepsDeleted == true
            ? "It's deleted for \(whoLoses). Recently Deleted can bring it back for 30 days."
            : "It's deleted for \(whoLoses), and can't be brought back."
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text("Delete \u{201C}\(item.name)\u{201D}?")
                .font(.title3.weight(.semibold))
            if let note {
                Text(note)
                    .fixedSize(horizontal: false, vertical: true)
                HStack {
                    Spacer()
                    Button("Close") { dismiss() }
                        .keyboardShortcut(.defaultAction)
                }
            } else {
                Text(consequence)
                    .fixedSize(horizontal: false, vertical: true)
                HStack {
                    Spacer()
                    if busy {
                        ProgressView().controlSize(.small)
                    }
                    // Return cancels; deleting takes a deliberate click.
                    Button("Cancel") { dismiss() }
                        .keyboardShortcut(.defaultAction)
                    Button(role: .destructive) {
                        Task { await delete() }
                    } label: {
                        Text("Delete")
                            .foregroundStyle(.red)
                    }
                    .disabled(busy)
                }
            }
        }
        .padding(20)
        .frame(width: 460)
        .task {
            if model.keepsDeleted == nil { await model.reloadDeleted() }
        }
    }

    private func delete() async {
        busy = true
        do {
            note = try await model.delete(item)
            if note == nil { dismiss() }
        } catch {
            note = describe(error)
        }
        busy = false
    }
}

/// Archives one login or several, once asked why: their accounts are no longer in use.
/// They leave every list but Archive for everyone who has them, and keep everything else.
private struct ArchiveLoginsSheet: View {
    let model: AppModel
    let items: [ItemSummary]
    @Environment(\.dismiss) private var dismiss
    @State private var reason = ""
    @State private var busy = false
    @State private var note: String?

    /// The ones that can be: you can edit them and they aren't archived yet.
    private var archivable: [ItemSummary] { items.filter { $0.role != .view && !$0.isArchived } }

    private var title: String {
        archivable.count == 1
            ? "Archive \u{201C}\(archivable[0].name)\u{201D}?"
            : "Archive \(archivable.count) Logins?"
    }

    /// What archiving does, and which stay as they are.
    private var consequence: String {
        let one = archivable.count == 1
        var text = (one ? "It leaves" : "They leave")
            + " your lists, search, quick search and the menu bar for everyone who has "
            + (one ? "it" : "them") + ", and " + (one ? "stays" : "stay")
            + " in Archive as " + (one ? "it is" : "they are")
            + ": fields, folder, sharing and history. Unarchive brings "
            + (one ? "it" : "them") + " back."
        let left = items.count - archivable.count
        if left > 0 {
            text += left == 1
                ? " One you can only view, or already archived, stays as it is."
                : " \(left) you can only view, or already archived, stay as they are."
        }
        return text
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text(title)
                .font(.title3.weight(.semibold))
            if let note {
                Text(note)
                    .fixedSize(horizontal: false, vertical: true)
                HStack {
                    Spacer()
                    Button("Close") { dismiss() }
                        .keyboardShortcut(.defaultAction)
                }
            } else {
                Text(consequence)
                    .fixedSize(horizontal: false, vertical: true)
                TextField("Why", text: $reason, prompt: Text("Why, such as Account closed (optional)"))
                    .onSubmit { Task { await archive() } }
                HStack {
                    Spacer()
                    if busy {
                        ProgressView().controlSize(.small)
                    }
                    Button("Cancel") { dismiss() }
                        .keyboardShortcut(.cancelAction)
                    Button("Archive") { Task { await archive() } }
                        .keyboardShortcut(.defaultAction)
                        .disabled(busy || archivable.isEmpty)
                }
            }
        }
        .padding(20)
        .frame(width: 460)
    }

    private func archive() async {
        guard !busy, !archivable.isEmpty else { return }
        busy = true
        do {
            try await model.archive(archivable, reason: reason)
            dismiss()
        } catch {
            note = describe(error)
        }
        busy = false
    }
}

/// Archives a folder as a whole, once asked why, as the Archive sheet does logins: its logins
/// and those in the folders inside it leave every list but Archive for everyone who has them,
/// and the folder moves there with them, kept as it is.
private struct ArchiveFolderSheet: View {
    let model: AppModel
    let folder: String
    @Environment(\.dismiss) private var dismiss
    @State private var reason = ""
    @State private var busy = false
    @State private var note: String?

    private var logins: [ItemSummary] { model.logins(inside: folder) }
    /// The ones it archives: in use, and yours to edit.
    private var archivable: Int { logins.filter { !$0.isArchived && $0.role != .view }.count }
    /// In use, but you can only view them: they stay, and keep the folder in use.
    private var viewOnly: Int { logins.filter { !$0.isArchived && $0.role == .view }.count }
    /// Archived one at a time before: they stay as they are.
    private var onTheirOwn: Int { logins.filter(\.isArchived).count }
    private var hasFoldersInside: Bool {
        model.folders.contains { $0.hasPrefix(folder + FolderNode.separator) }
    }

    /// What archiving does: the logins it takes, where the folder goes, and what stays.
    private var consequence: String {
        let kept = hasFoldersInside
            ? "who has access, the folders inside it, fields and history"
            : "who has access, fields and history"
        if archivable == 0 && viewOnly == 0 {
            return (logins.count == 1 ? "Its one login is" : "Its \(logins.count) logins are")
                + " already archived, one at a time. Archiving the folder moves it to Archive with "
                + (logins.count == 1 ? "it" : "them")
                + ", as it is: \(kept). Each keeps when and why it was archived."
        }
        if archivable == 0 {
            return "You can only view the logins in use here, so the folder stays in use."
        }
        let one = archivable == 1
        let these = hasFoldersInside
            ? (one ? "The one login in it and the folders inside it" : "The \(archivable) logins in it and the folders inside it")
            : (one ? "Its one login" : "Its \(archivable) logins")
        var text = these + (one ? " leaves" : " leave")
            + " your lists, search, quick search and the menu bar for everyone who has "
            + (one ? "it" : "them")
        if viewOnly == 0 {
            text += ", and the folder moves to Archive as it is: \(kept). Unarchive Folder brings it all back."
        } else {
            text += ". " + (viewOnly == 1 ? "One you can only view stays" : "\(viewOnly) you can only view stay")
                + " in use, so the folder stays in Folders, with the rest folded at the end of its list."
        }
        if onTheirOwn > 0 {
            text += onTheirOwn == 1
                ? " One already archived on its own stays as it is."
                : " \(onTheirOwn) already archived on their own stay as they are."
        }
        return text
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text("Archive \u{201C}\(FolderNode.lastPart(of: folder))\u{201D}?")
                .font(.title3.weight(.semibold))
            if let note {
                Text(note)
                    .fixedSize(horizontal: false, vertical: true)
                HStack {
                    Spacer()
                    Button("Close") { dismiss() }
                        .keyboardShortcut(.defaultAction)
                }
            } else {
                Text(consequence)
                    .fixedSize(horizontal: false, vertical: true)
                // Only for logins it archives: those already archived keep their reasons.
                if archivable > 0 {
                    TextField("Why", text: $reason, prompt: Text("Why, such as Contract ended (optional)"))
                        .onSubmit { Task { await archive() } }
                }
                HStack {
                    Spacer()
                    if busy {
                        ProgressView().controlSize(.small)
                    }
                    Button("Cancel") { dismiss() }
                        .keyboardShortcut(.cancelAction)
                    Button("Archive") { Task { await archive() } }
                        .keyboardShortcut(.defaultAction)
                        .disabled(busy || (archivable == 0 && viewOnly > 0))
                }
            }
        }
        .padding(20)
        .frame(width: 460)
    }

    private func archive() async {
        guard !busy, archivable > 0 || viewOnly == 0 else { return }
        busy = true
        do {
            try await model.archiveFolder(folder, reason: reason)
            dismiss()
        } catch {
            note = describe(error)
        }
        busy = false
    }
}

/// Deletes several selected logins at once, for everyone who can open each, as Delete
/// does one. Ones you can only view stay.
private struct DeleteLoginsSheet: View {
    let model: AppModel
    let items: [ItemSummary]
    @Environment(\.dismiss) private var dismiss
    @State private var busy = false
    @State private var note: String?

    private var deletable: [ItemSummary] { items.filter { $0.role != .view } }

    /// Who loses them, whether they can come back, and which stay.
    private var consequence: String {
        if deletable.isEmpty {
            return "You can only view these logins, so you can't delete them."
        }
        let shared = deletable.contains {
            $0.folder != nil || $0.sharedWithMe || !$0.sharedWithAll.isEmpty
        }
        var text = shared
            ? "They're deleted for everyone who can open them, not just for you."
            : "Only you have them."
        text += model.keepsDeleted == true
            ? " Recently Deleted can bring each back for 30 days."
            : " Once deleted, they can't be brought back."
        let viewed = items.filter { $0.role == .view }
        if viewed.count == 1 {
            text += " \u{201C}\(viewed[0].name)\u{201D} stays: you can only view it."
        } else if viewed.count > 1 {
            text += " The \(viewed.count) you can only view stay."
        }
        return text
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text(AppModel.deleteLoginsTitle(items, ending: "?"))
                .font(.title3.weight(.semibold))
            if let note {
                Text(note)
                    .fixedSize(horizontal: false, vertical: true)
                HStack {
                    Spacer()
                    Button("Close") { dismiss() }
                        .keyboardShortcut(.defaultAction)
                }
            } else {
                // Which ones, as the Delete Folder sheet lists folders.
                RowBox(count: items.count) {
                    ForEach(items) { row($0) }
                }
                Text(consequence)
                    .fixedSize(horizontal: false, vertical: true)
                if let progress = model.jobProgress {
                    ProgressCountBar(progress: progress)
                }
                HStack {
                    Spacer()
                    // Return cancels; deleting takes a deliberate click. Once it's started,
                    // it can't be: the sheet closes when it's done.
                    Button("Cancel") { dismiss() }
                        .keyboardShortcut(.defaultAction)
                        .disabled(deleting)
                    Button(role: .destructive) {
                        Task { await delete() }
                    } label: {
                        Text(AppModel.deleteLoginsTitle(items, ending: ""))
                            .foregroundStyle(.red)
                    }
                    .disabled(deleting || deletable.isEmpty)
                }
            }
        }
        .padding(20)
        .frame(width: 460)
        .keepsToWindowHeight()
        .task {
            if model.keepsDeleted == nil { await model.reloadDeleted() }
        }
    }

    private var deleting: Bool { busy || model.jobProgress != nil }

    /// A login, with where it is, or that it stays.
    private func row(_ item: ItemSummary) -> some View {
        HStack(spacing: 8) {
            LoginTile(item, size: 18)
            Text(item.name)
                .lineLimit(1)
                .truncationMode(.middle)
            Spacer(minLength: 8)
            Text(item.role == .view ? "Stays: you can only view it" : item.folder ?? "")
                .font(.callout)
                .lineLimit(1)
                .truncationMode(.middle)
                .foregroundStyle(.secondary)
        }
        .foregroundStyle(item.role == .view ? .secondary : .primary)
    }

    private func delete() async {
        busy = true
        do {
            note = try await model.delete(items)
            if note == nil { dismiss() }
        } catch {
            note = describe(error)
        }
        busy = false
    }
}

/// Rows in a box that scrolls past six, so a sheet keeps its size however many there are:
/// six and a half show, so it's clear the box scrolls. Fewer do where the window is too low
/// for the sheet, so its buttons stay in view.
private struct RowBox<Rows: View>: View {
    let count: Int
    @ViewBuilder let rows: Rows

    static var rowHeight: CGFloat { 26 }

    var body: some View {
        RowBoxHeight(count: count, rowHeight: Self.rowHeight) {
            ScrollView {
                if count > 20 {
                    LazyVStack(spacing: 0) {
                        rows
                            .padding(.horizontal, 8)
                            .frame(height: Self.rowHeight)
                    }
                } else {
                    VStack(spacing: 0) {
                        rows
                            .padding(.horizontal, 8)
                            .frame(height: Self.rowHeight)
                    }
                }
            }
        }
        .background(.quaternary.opacity(0.5), in: RoundedRectangle(cornerRadius: 6))
    }
}

/// The height of a box of rows: all of them up to six, else six and a half, or as many and
/// a half as there's room for.
private struct RowBoxHeight: Layout {
    let count: Int
    let rowHeight: CGFloat

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let most = count > 6 ? 6.5 : CGFloat(count)
        let room = ((proposal.height ?? .infinity) - 8) / rowHeight
        let rows = room >= most ? most : max((room - 0.5).rounded(.down) + 0.5, min(most, 1.5))
        return CGSize(width: proposal.replacingUnspecifiedDimensions().width, height: rows * rowHeight + 8)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        subviews.first?.place(at: bounds.origin, proposal: ProposedViewSize(bounds.size))
    }
}

/// Who or what a folder or login is shared with: a person or a group.
private enum Recipient: Hashable {
    case person(Int64)
    case group(String)
}

/// The people, then the groups, to pick from in a "With" picker.
private struct RecipientOptions: View {
    let people: [User]
    let groups: [GroupSummary]

    var body: some View {
        if !people.isEmpty {
            Section("People") {
                ForEach(people) { Text($0.name).tag(Recipient?.some(.person($0.userId))) }
            }
        }
        if !groups.isEmpty {
            Section("Groups") {
                ForEach(groups) { Text($0.name).tag(Recipient?.some(.group($0.id))) }
            }
        }
    }
}

/// Shares one login with an approved person or a group, and shows who already has it
/// directly.
private struct ShareLoginSheet: View {
    let model: AppModel
    let item: ItemSummary
    @State private var recipient: Recipient?
    @State private var role: Role = .edit
    @State private var sharing = Sharing(people: [], groups: [])
    @State private var problem: String?

    init(model: AppModel, item: ItemSummary) {
        self.model = model
        self.item = item
        let people = Self.people(for: item, in: model)
        let groups = Self.groups(for: item, in: model)
        _recipient = State(initialValue: people.first.map { .person($0.userId) }
            ?? groups.first.map { .group($0.id) })
    }

    /// Approved people other than you who don't have this login directly yet.
    private static func people(for item: ItemSummary, in model: AppModel) -> [User] {
        model.users.filter { user in
            user.approved && !user.removed && user.userId != model.identity?.userId
                && user.name != item.owner && !item.sharedWith.contains(user.name)
        }
    }

    /// Groups this login isn't shared with yet.
    private static func groups(for item: ItemSummary, in model: AppModel) -> [GroupSummary] {
        model.groups.filter { !item.sharedWithGroups.contains($0.name) }
    }

    private var people: [User] { Self.people(for: item, in: model) }
    private var groups: [GroupSummary] { Self.groups(for: item, in: model) }
    private var manages: Bool { item.role == .manage }
    /// Whether there's someone, or a group, to pick to share with.
    private var canPick: Bool { manages && !(people.isEmpty && groups.isEmpty) }

    /// Whom the login would go to, by name, and whether it's a group.
    private var chosen: (name: String, isGroup: Bool)? {
        switch recipient {
        case .person(let id): people.first { $0.userId == id }.map { ($0.name, false) }
        case .group(let id): groups.first { $0.id == id }.map { ($0.name, true) }
        case nil: nil
        }
    }

    var body: some View {
        SheetScaffold(
            title: manages ? "Share \u{201C}\(item.name)\u{201D}" : "Access to \u{201C}\(item.name)\u{201D}",
            actionTitle: manages ? "Share" : "Done",
            canAct: !manages || chosen != nil,
            showsCancel: manages
        ) {
            guard manages else { return true }
            switch recipient {
            case .person(let id):
                guard let user = people.first(where: { $0.userId == id }) else { return false }
                try await model.share(login: item, with: user, role: role)
            case .group(let id):
                guard let group = groups.first(where: { $0.id == id }) else { return false }
                try await model.share(login: item, with: group, role: role)
            case nil:
                return false
            }
            return true
        } content: {
            if manages && people.isEmpty && groups.isEmpty {
                Text(model.users.contains { $0.approved && !$0.removed && $0.userId != model.identity?.userId }
                    ? "Everyone approved, and every group, can already open this login."
                    : "There's no one approved to share with yet. "
                        + (model.isOwner
                            ? "Invite people from People, then approve them once they've joined."
                            : "The owner approves people as they join."))
                    .fixedSize(horizontal: false, vertical: true)
            } else if !manages {
                Text("Only people who manage this login can share it.")
                    .foregroundStyle(.secondary)
            }
            if canPick || !sharing.people.isEmpty || !sharing.groups.isEmpty {
                Form {
                    if canPick {
                        Section {
                            Picker("With", selection: $recipient) {
                                RecipientOptions(people: people, groups: groups)
                            }
                            Picker("Access", selection: $role) {
                                ForEach(Role.all, id: \.self) { Text($0.label).tag($0) }
                            }
                        } footer: {
                            if let chosen {
                                FormFooter((chosen.isGroup ? "Everyone in \(chosen.name)" : chosen.name)
                                    + " will see this login"
                                    + (item.folder.map { ", not the rest of \u{201C}\($0)\u{201D}" } ?? "")
                                    + ".")
                            }
                        }
                    }
                    if !sharing.people.isEmpty {
                        PeopleWithAccess(
                            title: "Has it directly", people: sharing.people, canManage: manages, canLeave: false,
                            isMaker: { $0.name == (item.owner ?? model.identity?.name) && $0.role == .manage && item.folder == nil },
                            setRole: { person, role in
                                try await model.setRole(role, for: person, on: item)
                                await reload()
                            },
                            remove: { person in
                                try await model.unshare(item, from: person)
                                await reload()
                            })
                    }
                    if !sharing.groups.isEmpty {
                        GroupsWithAccess(
                            groups: sharing.groups, canManage: manages,
                            setRole: { share, role in
                                try await model.setRole(role, for: share, on: item)
                                await reload()
                            },
                            remove: { share in
                                try await model.unshare(item, from: share)
                                await reload()
                            })
                    }
                }
                .sheetForm(upTo: 520)
            }
            if let problem {
                Label(problem, systemImage: "exclamationmark.triangle.fill")
                    .foregroundStyle(.red)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .task { await reload() }
    }

    private func reload() async {
        do {
            sharing = try await model.sharing(of: item)
            problem = nil
        } catch {
            problem = describe(error)
        }
    }
}

/// Shares several logins at once with an approved person or a group: each listed, saying
/// why any stays as it is (one you don't manage, or that they already have). Who already has
/// each stays as it is too; that's in each login's own Share sheet, as Finder's Get Info for
/// several files only adds.
private struct ShareLoginsSheet: View {
    let model: AppModel
    let logins: [ItemSummary]
    @State private var recipient: Recipient?
    @State private var role: Role = .edit

    init(model: AppModel, logins: [ItemSummary]) {
        self.model = model
        self.logins = logins
        _recipient = State(initialValue: Self.people(in: model).first.map { .person($0.userId) }
            ?? model.groups.first.map { .group($0.id) })
    }

    /// Approved people other than you who are still on the team.
    private static func people(in model: AppModel) -> [User] {
        model.users.filter { $0.approved && !$0.removed && $0.userId != model.identity?.userId }
    }

    private var people: [User] { Self.people(in: model) }
    private var groups: [GroupSummary] { model.groups }

    /// Whom the logins would go to, by name, and whether it's a group.
    private var chosen: (name: String, isGroup: Bool)? {
        switch recipient {
        case .person(let id): people.first { $0.userId == id }.map { ($0.name, false) }
        case .group(let id): groups.first { $0.id == id }.map { ($0.name, true) }
        case nil: nil
        }
    }

    /// Why a login stays as it is, if it does, as the client decides it: only its managers
    /// share it, and one they already have directly stays.
    private func staying(_ login: ItemSummary) -> String? {
        switch login.role {
        case .view: return "You can only view it"
        case .edit: return "You can't share it"
        default: break
        }
        guard let chosen else { return nil }
        let has = chosen.isGroup
            ? login.sharedWithGroups.contains(chosen.name)
            : login.owner == chosen.name || login.sharedWith.contains(chosen.name)
        return has ? "Already has it" : nil
    }

    private var shareable: [ItemSummary] { logins.filter { staying($0) == nil } }

    var body: some View {
        let shareable = shareable
        let shareableOrder = Dictionary(
            uniqueKeysWithValues: shareable.enumerated().map { ($0.element.id, $0.offset) })
        let doneCount = model.jobProgress?.done ?? 0
        SheetScaffold(
            title: "Share \(logins.count) Logins",
            actionTitle: shareable.count == 1 ? "Share 1 Login" : "Share \(shareable.count) Logins",
            canAct: chosen != nil && !shareable.isEmpty,
            progress: model.jobProgress,
            progressPast: "Shared"
        ) {
            let note: String?
            switch recipient {
            case .person(let id):
                note = try await model.share(
                    logins: logins, userId: id, group: nil, role: role, shareable: shareable.count)
            case .group(let id):
                guard let group = groups.first(where: { $0.id == id }) else { return false }
                note = try await model.share(
                    logins: logins, userId: nil, group: group.name, role: role, shareable: shareable.count)
            case nil:
                return false
            }
            if let note { model.say(note) }
            return true
        } content: {
            if people.isEmpty && groups.isEmpty {
                Text("There's no one approved to share with yet. "
                    + (model.isOwner
                        ? "Invite people from People, then approve them once they've joined."
                        : "The owner approves people as they join."))
                    .fixedSize(horizontal: false, vertical: true)
            } else {
                Form {
                    Section {
                        Picker("With", selection: $recipient) {
                            RecipientOptions(people: people, groups: groups)
                        }
                        Picker("Access", selection: $role) {
                            ForEach(Role.all, id: \.self) { Text($0.label).tag($0) }
                        }
                    } footer: {
                        if let chosen {
                            FormFooter((chosen.isGroup ? "Everyone in \(chosen.name)" : chosen.name)
                                + " will see these logins, not the rest of their folders. Who already "
                                + "has each one stays as it is.")
                        }
                    }
                    Section("Logins") {
                        ForEach(logins, id: \.id) { login in
                            row(login, done: shareableOrder[login.id].map { $0 < doneCount } ?? false)
                        }
                    }
                }
                .sheetForm(upTo: 520)
            }
        }
    }

    /// A login, greyed out with why if it stays as it is; ticked once shared.
    private func row(_ login: ItemSummary, done: Bool) -> some View {
        let reason = staying(login)
        return HStack(spacing: 10) {
            LoginTile(login, size: 24)
                .opacity(reason == nil ? 1 : 0.45)
            Text(login.name)
                .foregroundStyle(reason == nil ? .primary : .secondary)
                .lineLimit(1)
            Spacer()
            if let reason {
                Text(reason)
                    .foregroundStyle(.secondary)
            } else if done {
                Image(systemName: "checkmark.circle.fill")
                    .foregroundStyle(.green)
                    .accessibilityLabel("Shared")
            }
        }
    }
}

/// A role as a pop-up menu that also removes: the roles to pick from, then Remove.
private struct RoleMenu: View {
    let role: Role
    let removeTitle: String
    let setRole: (Role) -> Void
    let remove: () -> Void

    var body: some View {
        Menu {
            Picker("Access", selection: Binding(get: { role }, set: setRole)) {
                ForEach(Role.all, id: \.self) { Text($0.label).tag($0) }
            }
            .pickerStyle(.inline)
            .labelsHidden()
            Divider()
            Button(removeTitle, role: .destructive, action: remove)
        } label: {
            Text(role.label)
        }
        .menuStyle(.button)
        .buttonStyle(.borderless)
        .fixedSize()
    }
}

/// A person or group's row: their picture and name, a note in grey, and what's on the right.
private struct AccessRow<Picture: View, Trailing: View>: View {
    let name: String
    var note: String?
    @ViewBuilder let picture: Picture
    @ViewBuilder let trailing: Trailing

    var body: some View {
        HStack(spacing: 10) {
            picture
            HStack(spacing: 4) {
                Text(name)
                if let note {
                    Text(note)
                        .foregroundStyle(.secondary)
                }
            }
            .lineLimit(1)
            Spacer(minLength: 8)
            trailing
        }
    }
}

/// The people with access and their roles, as a form section. Managers change roles and
/// remove people here; everyone else just reads it.
private struct PeopleWithAccess: View {
    let title: String
    let people: [Person]
    let canManage: Bool
    /// Whether people who don't manage can take themselves off, as members leave a folder.
    var canLeave = true
    /// Who made a login outside folders: they always manage it, so their row can't change.
    var isMaker: (Person) -> Bool = { _ in false }
    var setRole: (Person, Role) async throws -> Void
    var remove: (Person) async throws -> Void
    var removeTitle: (Person) -> String = { $0.isMe ? "Leave" : "Remove \($0.name)" }
    @State private var busy: Int64?
    @State private var error: String?

    var body: some View {
        Section {
            ForEach(people) { person in
                AccessRow(name: person.name, note: person.isMe ? "(you)" : nil) {
                    Avatar(name: person.name, userID: person.userId, size: 24)
                } trailing: {
                    if busy == person.userId {
                        ProgressView().controlSize(.small)
                    }
                    if isMaker(person) {
                        Text("Made it")
                            .foregroundStyle(.secondary)
                            .help(person.isMe
                                ? "It's your login, so you always manage it."
                                : "It's \(person.name)'s login, so they always manage it.")
                    } else if canManage {
                        RoleMenu(
                            role: person.role, removeTitle: removeTitle(person),
                            setRole: { role in
                                guard role != person.role else { return }
                                run(person) { try await setRole(person, role) }
                            },
                            remove: { run(person) { try await remove(person) } })
                    } else {
                        Text(person.role.label)
                            .foregroundStyle(.secondary)
                        if person.isMe && canLeave {
                            Button(removeTitle(person)) { run(person) { try await remove(person) } }
                        }
                    }
                }
                .disabled(busy != nil)
            }
        } header: {
            Text(title)
        } footer: {
            if let error {
                FormFooter(error, color: .red)
            }
        }
    }

    private func run(_ person: Person, _ action: @escaping () async throws -> Void) {
        busy = person.userId
        Task {
            do {
                try await action()
                error = nil
            } catch let failure {
                error = describe(failure)
            }
            busy = nil
        }
    }
}

/// The groups a folder or login is shared with and their roles, as a form section.
/// Managers change roles and remove groups here; everyone else just reads it.
private struct GroupsWithAccess: View {
    let groups: [GroupShare]
    let canManage: Bool
    var setRole: (GroupShare, Role) async throws -> Void
    var remove: (GroupShare) async throws -> Void
    @State private var busy: String?
    @State private var error: String?

    var body: some View {
        Section {
            ForEach(groups) { share in
                AccessRow(name: share.name, note: share.isMine ? "(you're in it)" : nil) {
                    GroupTile(size: 24)
                } trailing: {
                    if busy == share.groupId {
                        ProgressView().controlSize(.small)
                    }
                    if canManage {
                        RoleMenu(
                            role: share.role, removeTitle: "Remove \(share.name)",
                            setRole: { role in
                                guard role != share.role else { return }
                                run(share) { try await setRole(share, role) }
                            },
                            remove: { run(share) { try await remove(share) } })
                    } else {
                        Text(share.role.label)
                            .foregroundStyle(.secondary)
                    }
                }
                .disabled(busy != nil)
            }
        } header: {
            Text(groups.count == 1 ? "1 group" : "\(groups.count) groups")
        } footer: {
            if let error {
                FormFooter(error, color: .red)
            }
        }
    }

    private func run(_ share: GroupShare, _ action: @escaping () async throws -> Void) {
        busy = share.groupId
        Task {
            do {
                try await action()
                error = nil
            } catch let failure {
                error = describe(failure)
            }
            busy = nil
        }
    }
}

/// Who is in a folder and the groups it's shared with, with their roles. Managers change
/// roles and remove people and groups; anyone can leave. Removing someone gives the folder
/// a new key.
private struct ManageFolderSheet: View {
    let model: AppModel
    let folder: String
    @Environment(\.dismiss) private var dismiss
    @State private var sharing: Sharing?
    @State private var problem: String?

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text("Access to \u{201C}\(folder)\u{201D}")
                .font(.title3.weight(.semibold))
            if model.folders.contains(where: { $0.hasPrefix(folder + FolderNode.separator) }) {
                Text("Folders inside it have their own access: sharing this one doesn't share them.")
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
            if let sharing {
                Form {
                    if !sharing.people.isEmpty {
                        PeopleWithAccess(
                            title: "\(sharing.people.count) \(sharing.people.count == 1 ? "person" : "people")",
                            people: sharing.people, canManage: model.manages(folder: folder),
                            setRole: { person, role in
                                try await model.setRole(role, for: person, in: folder)
                                await reload()
                            },
                            remove: { person in
                                try await model.remove(person, from: folder)
                                if person.isMe { dismiss() } else { await reload() }
                            },
                            removeTitle: { $0.isMe ? "Leave \u{201C}\(folder)\u{201D}" : "Remove \($0.name)" })
                    }
                    if !sharing.groups.isEmpty {
                        GroupsWithAccess(
                            groups: sharing.groups, canManage: model.manages(folder: folder),
                            setRole: { share, role in
                                try await model.setRole(role, for: share, in: folder)
                                await reload()
                            },
                            remove: { share in
                                try await model.remove(share, from: folder)
                                await reload()
                            })
                    }
                }
                .sheetForm(upTo: 480)
            } else if problem == nil {
                ProgressView()
                    .controlSize(.small)
                    .frame(maxWidth: .infinity, minHeight: 100)
            }
            Text(model.manages(folder: folder)
                ? "Viewers can open and copy, editors can also change logins, and managers can "
                    + "also share and remove people. A group's role is everyone's in it. Removing "
                    + "someone gives the folder a new key, so they can't read what's saved afterwards."
                : "Only the folder's managers change who has access.")
                .font(.caption)
                .foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
            if let problem {
                Label(problem, systemImage: "exclamationmark.triangle.fill")
                    .foregroundStyle(.red)
                    .fixedSize(horizontal: false, vertical: true)
            }
            HStack {
                if model.manages(folder: folder) {
                    Button("Share…") { model.sheet = .share(folder: folder, user: nil) }
                }
                Spacer()
                Button("Done") { dismiss() }
                    .keyboardShortcut(.defaultAction)
            }
        }
        .padding(20)
        .frame(width: 500)
        .keepsToWindowHeight()
        .task { await reload() }
    }

    private func reload() async {
        do {
            sharing = try await model.sharing(of: folder)
            problem = nil
        } catch {
            problem = describe(error)
        }
    }
}

/// The owner removes someone from the team, after saying what that does.
private struct RemoveUserSheet: View {
    let model: AppModel
    let user: User
    @Environment(\.dismiss) private var dismiss
    @State private var busy = false
    @State private var error: String?

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text("Remove \(user.name) from the Team?")
                .font(.title3.weight(.semibold))
            Text("Their devices stop working right away, and they lose every folder and login. "
                + "Folders they were in get new keys, so they can't read what's saved afterwards.")
                .fixedSize(horizontal: false, vertical: true)
            Text("Passwords they've already seen can't be taken back. Change the important ones.")
                .fixedSize(horizontal: false, vertical: true)
            if let error {
                Label(error, systemImage: "exclamationmark.triangle.fill")
                    .foregroundStyle(.red)
                    .fixedSize(horizontal: false, vertical: true)
            }
            HStack {
                Spacer()
                if busy {
                    ProgressView().controlSize(.small)
                }
                // Return cancels; removing someone takes a deliberate click.
                Button("Cancel") { dismiss() }
                    .keyboardShortcut(.defaultAction)
                Button(role: .destructive) {
                    Task {
                        busy = true
                        do {
                            try await model.remove(user: user)
                            dismiss()
                        } catch let failure {
                            error = describe(failure)
                        }
                        busy = false
                    }
                } label: {
                    Text("Remove")
                        .foregroundStyle(.red)
                }
                .disabled(busy)
            }
        }
        .padding(20)
        .frame(width: 460)
    }
}

// MARK: - Folders

/// A new folder, or one inside another, which starts out shared like its parent unless
/// asked not to. After that, each folder has its own access.
private struct NewFolderSheet: View {
    let model: AppModel
    let parent: String?
    @State private var name = ""
    @State private var shareLikeParent = true
    @State private var parentSharing: Sharing?

    private var fullName: String {
        parent.map { "\($0)\(FolderNode.separator)\(name.trimmed)" } ?? name.trimmed
    }
    private var exists: Bool { model.folders.contains(fullName) }
    /// The parent is a level, not a folder: there's no sharing to copy, and it becomes a
    /// folder of yours too.
    private var parentIsLevel: Bool { parent.map(model.folderLevels.contains) ?? false }

    var body: some View {
        SheetScaffold(
            title: parent.map { "New Folder in \u{201C}\($0)\u{201D}" } ?? "New Folder",
            actionTitle: "Create", canAct: !name.trimmed.isEmpty && !exists
        ) {
            if let parent {
                try await model.createFolder(
                    named: name, inside: parent, shareLikeParent: shareLikeParent && !parentIsLevel)
            } else {
                try await model.createFolder(named: name)
            }
            return true
        } content: {
            Form {
                TextField("Name", text: $name, prompt: Text(parent == nil ? "Production" : "Databases"))
                if let parent, !parentIsLevel {
                    Toggle("Share it like \u{201C}\(parent)\u{201D}", isOn: $shareLikeParent)
                }
            }
            .sheetForm()
            Text(caption)
                .font(.caption)
                .foregroundStyle(exists ? AnyShapeStyle(.orange) : AnyShapeStyle(.secondary))
                .fixedSize(horizontal: false, vertical: true)
        }
        .task {
            if let parent, !parentIsLevel { parentSharing = try? await model.sharing(of: parent) }
        }
    }

    private var caption: String {
        if exists { return "There's already a folder with that name." }
        if let parent, parentIsLevel {
            return "\u{201C}\(parent)\u{201D} becomes a folder of yours too. Only you can see them "
                + "until you share them."
        }
        guard let parent, shareLikeParent else {
            return "Only you can see a new folder until you share it."
        }
        guard let parentSharing else {
            return "It starts out shared like its parent; after that, each has its own access."
        }
        let others = parentSharing.people.filter { !$0.isMe }
            .map { "\($0.name) (\($0.role.label.lowercased()))" }
            + parentSharing.groups.map { "\($0.name) (group, \($0.role.label.lowercased()))" }
        if others.isEmpty {
            return "\u{201C}\(parent)\u{201D} isn't shared with anyone else, so neither is this."
        }
        return "Shared with " + ListFormatter.localizedString(byJoining: others)
            + ". After that, each folder has its own access: sharing one doesn't share the other."
    }
}

private struct ShareSheet: View {
    let model: AppModel
    @State private var folder: String
    @State private var recipient: Recipient?
    @State private var role: Role = .edit

    init(model: AppModel, folder: String?, user: User?, group: GroupSummary? = nil) {
        self.model = model
        _folder = State(initialValue: folder ?? Self.folders(in: model).first ?? "")
        let first: Recipient? = Self.people(in: model).first.map { .person($0.userId) }
            ?? model.groups.first.map { .group($0.id) }
        _recipient = State(initialValue: group.map { .group($0.id) } ?? user.map { .person($0.userId) } ?? first)
    }

    /// Approved people other than you who are still on the team.
    private static func people(in model: AppModel) -> [User] {
        model.users.filter { $0.approved && !$0.removed && $0.userId != model.identity?.userId }
    }

    /// The folders you manage, which are the ones you can share.
    private static func folders(in model: AppModel) -> [String] {
        model.folders.filter { model.manages(folder: $0) }
    }

    /// Whom the folder would go to, by name, and whether it's a group.
    private var chosen: (name: String, isGroup: Bool)? {
        switch recipient {
        case .person(let id): Self.people(in: model).first { $0.userId == id }.map { ($0.name, false) }
        case .group(let id): model.groups.first { $0.id == id }.map { ($0.name, true) }
        case nil: nil
        }
    }

    var body: some View {
        SheetScaffold(title: "Share a Folder", actionTitle: "Share", canAct: chosen != nil && !folder.isEmpty) {
            switch recipient {
            case .person(let id):
                guard let user = Self.people(in: model).first(where: { $0.userId == id }) else { return false }
                try await model.share(folder: folder, with: user, role: role)
            case .group(let id):
                guard let group = model.groups.first(where: { $0.id == id }) else { return false }
                try await model.share(folder: folder, with: group, role: role)
            case nil:
                return false
            }
            return true
        } content: {
            if Self.folders(in: model).isEmpty {
                Text("You don't manage any folders, so you can't share one. A folder's managers "
                    + "can share it with \(chosen?.name ?? "people").")
                    .fixedSize(horizontal: false, vertical: true)
            } else if Self.people(in: model).isEmpty && model.groups.isEmpty {
                Text("There's no one approved to share with yet. "
                    + (model.isOwner
                        ? "Invite people from People, then approve them once they've joined."
                        : "The owner approves people as they join."))
                    .fixedSize(horizontal: false, vertical: true)
            } else {
                Form {
                    Picker("Folder", selection: $folder) {
                        ForEach(Self.folders(in: model), id: \.self) { Text($0).tag($0) }
                    }
                    Picker("With", selection: $recipient) {
                        RecipientOptions(people: Self.people(in: model), groups: model.groups)
                    }
                    Picker("Access", selection: $role) {
                        ForEach(Role.all, id: \.self) { Text($0.label).tag($0) }
                    }
                }
                .sheetForm()
                if let chosen {
                    Text(chosen.isGroup
                        ? "Everyone in \(chosen.name) will see every login in \u{201C}\(folder)\u{201D}, "
                            + "including ones added later, and so will anyone who joins the group."
                        : "\(chosen.name) will see every login in \u{201C}\(folder)\u{201D}, "
                            + "including ones added later.")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
        }
    }
}

// MARK: - Groups

private struct NewGroupSheet: View {
    let model: AppModel
    @State private var name = ""
    @State private var chosen: Set<Int64> = []

    private var exists: Bool { model.groups.contains { $0.name == name.trimmed } }

    /// Approved people other than you who are still on the team.
    private var people: [User] {
        model.users.filter { $0.approved && !$0.removed && $0.userId != model.identity?.userId }
    }

    var body: some View {
        SheetScaffold(title: "New Group", actionTitle: "Create", canAct: !name.trimmed.isEmpty && !exists) {
            try await model.createGroup(named: name, with: people.map(\.userId).filter(chosen.contains))
            return true
        } content: {
            Form {
                TextField("Name", text: $name, prompt: Text("Engineering"))
            }
            .sheetForm()
            if !people.isEmpty {
                VStack(alignment: .leading, spacing: 6) {
                    Text("In the group")
                        .font(.headline)
                    ScrollView {
                        VStack(alignment: .leading, spacing: 4) {
                            ForEach(people) { user in
                                Toggle(user.name, isOn: Binding(
                                    get: { chosen.contains(user.userId) },
                                    set: { on in
                                        if on { chosen.insert(user.userId) } else { chosen.remove(user.userId) }
                                    }))
                                .toggleStyle(.checkbox)
                            }
                        }
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .multilineTextAlignment(.leading)
                    }
                    .frame(maxHeight: 160)
                }
            }
            Text(exists
                ? "There's already a group with that name."
                : "You're in it too, as its manager. Share folders and logins with the group, "
                    + "and everyone in it gets them, including people added later.")
                .font(.caption)
                .foregroundStyle(exists ? AnyShapeStyle(.orange) : AnyShapeStyle(.secondary))
                .fixedSize(horizontal: false, vertical: true)
        }
    }
}

private struct AddToGroupSheet: View {
    let model: AppModel
    let group: GroupSummary
    @State private var userId: Int64

    init(model: AppModel, group: GroupSummary) {
        self.model = model
        self.group = group
        _userId = State(initialValue: Self.candidates(for: group, in: model).first?.userId ?? 0)
    }

    /// Approved people on the team who aren't in the group yet.
    private static func candidates(for group: GroupSummary, in model: AppModel) -> [User] {
        model.users.filter { user in
            user.approved && !user.removed && !group.members.contains { $0.userId == user.userId }
        }
    }

    private var candidates: [User] { Self.candidates(for: group, in: model) }
    private var person: User? { candidates.first { $0.userId == userId } }

    var body: some View {
        SheetScaffold(title: "Add to \u{201C}\(group.name)\u{201D}", actionTitle: "Add", canAct: person != nil) {
            guard let person else { return false }
            try await model.add(person, to: group)
            return true
        } content: {
            if candidates.isEmpty {
                Text("Everyone approved is already in \(group.name).")
                    .fixedSize(horizontal: false, vertical: true)
            } else {
                Form {
                    Picker("Person", selection: $userId) {
                        ForEach(candidates) { Text($0.name).tag($0.userId) }
                    }
                }
                .sheetForm()
                if let person {
                    Text("\(person.name) will get every folder and login shared with \(group.name).")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
        }
    }
}

/// A new name for one of the account's devices: how it shows in Keystead, on all of them.
private struct RenameDeviceSheet: View {
    let model: AppModel
    let device: AccountDevice
    @State private var name: String

    init(model: AppModel, device: AccountDevice) {
        self.model = model
        self.device = device
        _name = State(initialValue: device.name)
    }

    /// The name as the server will keep it.
    private var cleaned: String { cleanDeviceName(name: name) }
    /// Counted as the server counts, by Unicode scalar.
    private var tooLong: Bool { cleaned.unicodeScalars.count > 100 }
    private var title: String {
        device.name.isEmpty ? "Rename Device" : "Rename \u{201C}\(device.name)\u{201D}"
    }

    var body: some View {
        SheetScaffold(
            title: title, actionTitle: "Rename",
            canAct: !cleaned.isEmpty && !tooLong && cleaned != device.name
        ) {
            try await model.renameDevice(device, to: name)
            return true
        } content: {
            Form {
                TextField("Name", text: $name)
            }
            .sheetForm()
            if tooLong {
                Text("A name can be up to 100 characters.")
                    .font(.caption)
                    .foregroundStyle(.orange)
            }
            Text(device.current
                ? "This is how this Mac shows in Keystead, on all your devices. Its name in "
                    + "System Settings stays as it is."
                : "This is how it shows in Keystead, on all your devices. The computer's own "
                    + "name stays as it is.")
                .font(.caption)
                .foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
        }
    }
}

private struct RenameGroupSheet: View {
    let model: AppModel
    let group: GroupSummary
    @State private var name: String

    init(model: AppModel, group: GroupSummary) {
        self.model = model
        self.group = group
        _name = State(initialValue: group.name)
    }

    private var exists: Bool { model.groups.contains { $0.name == name.trimmed && $0.id != group.id } }

    var body: some View {
        SheetScaffold(
            title: "Rename \u{201C}\(group.name)\u{201D}", actionTitle: "Rename",
            canAct: !name.trimmed.isEmpty && !exists && name.trimmed != group.name
        ) {
            try await model.rename(group, to: name)
            return true
        } content: {
            Form {
                TextField("Name", text: $name)
            }
            .sheetForm()
            if exists {
                Text("There's already a group with that name.")
                    .font(.caption)
                    .foregroundStyle(.orange)
            }
        }
    }
}

// MARK: - People

private struct InviteSheet: View {
    let model: AppModel
    @State private var name = ""
    @State private var invitation: Invitation?

    var body: some View {
        SheetScaffold(
            title: invitation == nil ? "Invite Someone" : "Send \(name.trimmed) This Invite",
            actionTitle: invitation == nil ? "Create Invite" : "Done",
            canAct: invitation != nil || !name.trimmed.isEmpty,
            showsCancel: invitation == nil
        ) {
            if invitation != nil { return true }
            invitation = try await model.invite(name: name)
            return false
        } content: {
            if let invitation {
                Text("Send it to \(name.trimmed) directly, for example in a private message: "
                    + "whoever has it can join as them. It works once"
                    + (invitation.expiresAt.map { ", until \(date($0))" } ?? "") + ".")
                    .fixedSize(horizontal: false, vertical: true)
                Form {
                    Section {
                        LineRow(line: invitation.command) { model.copyLine(invitation.command) }
                    } footer: {
                        FormFooter(
                            (invitation.key == nil
                                ? "They paste it into Keystead's welcome screen, with Keystead "
                                    + "0.20.0 or later. Once they've joined, they show up under "
                                    + "People: approve them after they read you their fingerprint."
                                : "They paste it into Keystead's welcome screen, with Keystead "
                                    + "0.20.0 or later. Once they've joined, your Keystead approves "
                                    + "them on its own.")
                            + (invitation.expiresAt == nil
                                ? "" : " Until then, you can revoke the invite from People."))
                    }
                }
                .sheetForm()
            } else {
                Form {
                    TextField("Name", text: $name, prompt: Text("As your team will see them"))
                }
                .sheetForm()
            }
        }
    }
}

private struct ApproveSheet: View {
    let model: AppModel
    let user: User
    @State private var fingerprint = ""

    var body: some View {
        SheetScaffold(
            title: "Approve \(user.name)", actionTitle: "Approve", canAct: !fingerprint.trimmed.isEmpty
        ) {
            try await model.approve(user, fingerprint: fingerprint)
            return true
        } content: {
            Text("Ask \(user.name) to read out the fingerprint their Keystead shows, in person or "
                + "on a call, not by message. Keystead checks it against the keys they joined with.")
                .fixedSize(horizontal: false, vertical: true)
            Form {
                CodeField("Fingerprint", text: $fingerprint)
            }
            .sheetForm()
            Text("Once approved, \(user.name) can see the folders and logins you share with them.")
                .font(.caption)
                .foregroundStyle(.secondary)
        }
    }
}

/// Asks before signing out, and says what it costs: coming back takes the Recovery Kit.
/// Sets the Keystead password this Mac unlocks with instead of the Mac password, or
/// changes it. Saving asks for this Mac's approval as it's set to unlock now.
struct KeysteadPasswordSheet: View {
    let model: AppModel
    @State private var password = ""
    @State private var again = ""

    private static let minimum = 8
    private var changing: Bool { model.unlockSetting != .macPassword }
    private var long: Bool { password.count >= Self.minimum }
    private var matches: Bool { password == again }

    var body: some View {
        SheetScaffold(
            title: changing ? "Change \(appName) Password" : "Unlock with a \(appName) Password",
            actionTitle: changing ? "Change Password" : "Use Password",
            canAct: long && matches
        ) {
            try await model.useKeysteadPassword(password)
            password = ""
            again = ""
            return true
        } content: {
            Text(changing
                ? "\(appName) asks for this one when Touch ID isn't at hand, as over a remote "
                    + "connection."
                : "\(appName) asks for this one instead of your Mac password, which "
                    + "remote-access apps can type for you. Touch ID still unlocks it at the Mac.")
                .fixedSize(horizontal: false, vertical: true)
            Form {
                Section {
                    SecureField("Password", text: $password, prompt: Text("At least \(Self.minimum) characters"))
                    SecureField("Again", text: $again, prompt: Text("The same password"))
                } footer: {
                    FormFooter(!again.isEmpty && !matches
                        ? "The passwords don't match."
                        : DeviceAuthentication.touchIDAvailable
                            ? "Forgot it? Touch ID still unlocks \(appName), and your Recovery Kit "
                                + "brings your account back."
                            : "Touch ID isn't set up on this Mac now, so only this password will "
                                + "unlock \(appName). Forgot it? Your Recovery Kit brings your "
                                + "account back.",
                        color: !again.isEmpty && !matches ? .orange : nil)
                }
            }
            .sheetForm()
        }
    }
}

struct SignOutSheet: View {
    let model: AppModel
    /// Shows the Recovery Kit instead, wherever this sheet was opened.
    let showKit: () -> Void
    @Environment(\.dismiss) private var dismiss
    @State private var busy = false
    @State private var problem: String?

    /// Whether this Mac is the account's only device, as far as the device list shows.
    private var onlyDevice: Bool { !model.devices.contains { !$0.current } }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text("Sign Out of \(appName)?")
                .font(.title3.weight(.semibold))
            Text("This Mac forgets your account: your logins and the keys that open them. "
                + "Your team and the server keep everything else, and the server forgets this Mac.")
                .fixedSize(horizontal: false, vertical: true)
            Text("To use your account again, on this Mac or another, you'll need your Recovery Kit.")
                .fixedSize(horizontal: false, vertical: true)
            if model.kitChange?.here == true {
                Label("Your new Recovery Kit hasn't taken effect yet, and only this Mac can finish "
                    + "the change. Signing out cancels it: the new kit won't work, and your current "
                    + "one keeps working.",
                      systemImage: "exclamationmark.triangle.fill")
                    .foregroundStyle(.orange)
                    .fixedSize(horizontal: false, vertical: true)
            }
            if model.isOwner && onlyDevice {
                Label("You're the owner, and this is your only device. Without your Recovery Kit, "
                    + "nobody could invite or approve people on "
                    + "\(host(model.identity?.server ?? "your server")) again.",
                      systemImage: "exclamationmark.triangle.fill")
                    .foregroundStyle(.orange)
                    .fixedSize(horizontal: false, vertical: true)
            }
            if let problem {
                Label(problem, systemImage: "exclamationmark.triangle.fill")
                    .foregroundStyle(.red)
                    .fixedSize(horizontal: false, vertical: true)
            }
            HStack {
                Button("Show Recovery Kit…", action: showKit)
                Spacer()
                if busy {
                    ProgressView().controlSize(.small)
                }
                // Return cancels; signing out takes a deliberate click.
                Button("Cancel") { dismiss() }
                    .keyboardShortcut(.defaultAction)
                Button(role: .destructive) {
                    Task { await signOut() }
                } label: {
                    Text("Sign Out")
                        .foregroundStyle(.red)
                }
                .disabled(busy)
            }
        }
        .padding(20)
        .frame(width: 460)
    }

    /// Signs out once Touch ID or the Mac password confirms it; otherwise the sheet stays.
    private func signOut() async {
        busy = true
        problem = nil
        do {
            try await model.signOut()
            dismiss()
        } catch let error as LAError where error.code == .userCancel || error.code == .appCancel {
            // Cancelled at the prompt: nothing to say.
        } catch {
            problem = describe(error)
        }
        busy = false
    }
}

/// Shown right after joining with an invite's key: nothing to read out.
private struct JoinedSheet: View {
    let model: AppModel

    var body: some View {
        SheetScaffold(title: "You've Joined", actionTitle: "Done", showsCancel: false) {
            true
        } content: {
            if let identity = model.identity {
                let owner = model.users.first(where: \.isOwner)?.name ?? "the owner"
                VStack(alignment: .leading, spacing: 12) {
                    Text("You've joined \(host(identity.server)). \(owner)'s Keystead approves you "
                        + "the next time it syncs, usually within minutes; then you can add logins, "
                        + "and logins shared with you show up here.")
                        .fixedSize(horizontal: false, vertical: true)
                    Text("If you're still waiting later, read \(owner) your fingerprint, under "
                        + "People.")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
        }
    }
}

/// Shown right after joining with an invite that has no key.
private struct FingerprintSheet: View {
    let model: AppModel

    var body: some View {
        SheetScaffold(title: "One More Step", actionTitle: "Done", showsCancel: false) {
            true
        } content: {
            if let identity = model.identity {
                let owner = model.users.first(where: \.isOwner)?.name ?? "the owner"
                VStack(alignment: .leading, spacing: 12) {
                    Text("You've joined \(host(identity.server)). Now \(owner) needs to approve "
                        + "you. Read them this fingerprint, in person or on a call:")
                        .fixedSize(horizontal: false, vertical: true)
                    Text(identity.fingerprint)
                        .font(.system(.title2, design: .monospaced))
                        .textSelection(.enabled)
                        .padding(12)
                        .frame(maxWidth: .infinity)
                        .background(.quaternary, in: RoundedRectangle(cornerRadius: 8))
                    Text("Once they approve you, you can add logins, and logins shared with you "
                        + "show up here. You can find your fingerprint again under People.")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
        }
    }
}
