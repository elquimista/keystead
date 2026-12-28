import AppKit
import PDFKit
import SwiftUI

/// Shows the recovery kit after Touch ID, and prints or copies it. The words stay hidden
/// until asked for, in case someone is looking over the user's shoulder. Right after setup it
/// first explains why the kit matters, since the owner's account then exists only on this Mac.
struct RecoveryKitSheet: View {
    let model: AppModel
    let afterSetup: Bool
    /// The new kit of a change of the kit started on this Mac, while it waits.
    var newKit = false
    @Environment(\.dismiss) private var dismiss
    @State private var kit: RecoveryKit?
    @State private var error: String?
    @State private var loading = false

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            if let kit {
                RecoveryKitShown(
                    model: model, kit: kit,
                    title: newKit ? "Your New Recovery Kit" : "Your Recovery Kit",
                    intro: newKit
                        ? "It takes your current kit's place once the change is done. Print this "
                            + "page, or write the 24 words down by hand, and keep it somewhere safe "
                            + "and offline."
                        : "Print this page, or write the 24 words down by hand, and keep it "
                            + "somewhere safe and offline. With it, you can bring your account back on "
                            + "a new Mac."
                ) { dismiss() }
            } else {
                Text(afterSetup ? "Save Your Recovery Kit" : newKit ? "New Recovery Kit" : "Recovery Kit")
                    .font(.title3.weight(.semibold))
                Text(
                    newKit
                        ? "The new kit of the change you started on this Mac. It takes your current "
                            + "kit's place once the change is done."
                        : afterSetup
                        ? "Your owner account exists only on this Mac. If it's lost, broken or "
                            + "wiped, the Recovery Kit is the only way back: without it, nobody "
                            + "could invite or approve people on your server again."
                        : "If this Mac is lost, broken or wiped, your Recovery Kit brings your "
                            + "account back on a new one."
                )
                .fixedSize(horizontal: false, vertical: true)
                Text("It's 24 words. Print them or write them down, and keep the page somewhere "
                    + "safe and offline, like a safe.")
                    .fixedSize(horizontal: false, vertical: true)
                if let error {
                    Label(error, systemImage: "exclamationmark.triangle.fill")
                        .foregroundStyle(.red)
                        .fixedSize(horizontal: false, vertical: true)
                }
                HStack {
                    if loading {
                        ProgressView().controlSize(.small)
                    }
                    Spacer()
                    Button(afterSetup ? "Later" : "Cancel") { dismiss() }
                        .keyboardShortcut(.cancelAction)
                    Button(newKit ? "Show New Kit" : "Show Recovery Kit") { Task { await load() } }
                        .keyboardShortcut(.defaultAction)
                        .disabled(loading)
                }
            }
        }
        .padding(20)
        .frame(width: 540)
        .keepsToWindowHeight()
        // Wherever the sheet was opened (Settings keeps its own sheets, which locking
        // doesn't close), the words don't stay on screen once Keystead locks.
        .onChange(of: model.phase) {
            if model.phase != .unlocked {
                kit = nil
                dismiss()
            }
        }
        #if DEBUG
        .task {
            // Demo snapshots show the kit itself; there's no Touch ID to wait for.
            if model.isDemo && !afterSetup { await load() }
        }
        #endif
    }

    private func load() async {
        loading = true
        error = nil
        do {
            kit = try await (newKit ? model.newRecoveryKit() : model.recoveryKit())
        } catch let failure {
            error = describe(failure)
        }
        loading = false
    }
}

/// A Recovery Kit shown: the words, hidden until asked for, to print or copy, with the
/// server and the owner's fingerprint.
struct RecoveryKitShown<Note: View>: View {
    let model: AppModel
    let kit: RecoveryKit
    let title: String
    let intro: String
    var note: Note?
    let done: () -> Void
    @State private var revealed = false
    /// When the words were last copied, while the clipboard still holds them.
    @State private var copiedAt: Date?
    /// How tall what scrolls is, and the room it has: less in a low window.
    @State private var contentHeight: CGFloat = 0
    @State private var roomHeight: CGFloat = 0

    init(
        model: AppModel, kit: RecoveryKit, title: String, intro: String,
        note: Note? = nil, done: @escaping () -> Void
    ) {
        self.model = model
        self.kit = kit
        self.title = title
        self.intro = intro
        self.note = note
        self.done = done
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            // Where the window is too low for all of it, this scrolls and the buttons stay.
            ScrollView {
                kitPage
                    .padding(.horizontal, 20)
                    .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { contentHeight = $0 }
            }
            .scrollBounceBehavior(.basedOnSize)
            .scrollIndicatorsFlash(onAppear: true)
            .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { roomHeight = $0 }
            .overlay(alignment: .bottom) {
                if contentHeight > roomHeight + 1 { Divider() }
            }
            .padding(.horizontal, -20)
            HStack {
                Spacer()
                Button("Print…") { printRecoveryKit(kit) }
                Button("Done") { done() }
                    .keyboardShortcut(.defaultAction)
            }
        }
    }

    private var kitPage: some View {
        VStack(alignment: .leading, spacing: 16) {
            Text(title)
                .font(.title3.weight(.semibold))
            Text(intro)
                .fixedSize(horizontal: false, vertical: true)
            if let note {
                note
            }
            RecoveryKitWords(words: kit.words, hidden: !revealed)
            HStack(spacing: 12) {
                Button {
                    revealed.toggle()
                } label: {
                    Label(revealed ? "Hide Words" : "Show Words",
                          systemImage: revealed ? "eye.slash" : "eye")
                        .contentTransition(.symbolEffect(.replace))
                }
                Button {
                    model.copyRecoveryWords(of: kit)
                    copiedAt = .now
                } label: {
                    Label("Copy Words", systemImage: "doc.on.doc")
                }
                .help("Copy only the 24 words, to this Mac's clipboard")
                if copiedAt != nil {
                    Text("Copied to this Mac only. The clipboard clears in 30 seconds.")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }
            }
            .task(id: copiedAt) {
                guard copiedAt != nil else { return }
                try? await Task.sleep(for: SecureClipboard.clearAfter)
                if !Task.isCancelled { copiedAt = nil }
            }
            Form {
                Section {
                    LabeledContent("Server", value: kit.server)
                    LabeledContent("Owner's fingerprint") {
                        Text(kit.ownerFingerprint + (kit.ownerFingerprint == kit.fingerprint ? " (you)" : ""))
                            .font(.system(.body, design: .monospaced))
                            .textSelection(.enabled)
                    }
                } footer: {
                    Text("Anyone with these words can be you on \(host(kit.server)). Don't "
                        + "photograph them. If you copy them, paste them only somewhere as safe as "
                        + "Keystead, like an encrypted vault, never into a note, chat or email.")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .multilineTextAlignment(.leading)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            .sheetForm()
            // Inside a scroll view a form draws a background of its own, unlike in the sheet.
            .scrollContentBackground(.hidden)
        }
    }
}

extension RecoveryKitShown where Note == EmptyView {
    init(model: AppModel, kit: RecoveryKit, title: String, intro: String, done: @escaping () -> Void) {
        self.init(model: model, kit: kit, title: title, intro: intro, note: nil, done: done)
    }
}

/// Changing the Recovery Kit (0.40.0 and later): what happens, then the new kit to save,
/// with what comes next.
struct ChangeKitSheet: View {
    let model: AppModel
    @Environment(\.dismiss) private var dismiss
    @State private var kit: RecoveryKit?
    @State private var error: String?
    @State private var busy = false

    private var isOwner: Bool { model.identity?.isOwner == true }
    private var ownerName: String { model.users.first(where: \.isOwner)?.name ?? "your team's owner" }

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            if let kit {
                RecoveryKitShown(
                    model: model, kit: kit, title: "Your New Recovery Kit",
                    intro: "Print this page, or write the 24 words down by hand, and keep it somewhere "
                        + "safe and offline.",
                    note: next
                ) { dismiss() }
            } else {
                Text("Change Recovery Kit")
                    .font(.title3.weight(.semibold))
                Text("Your account gets new keys and a new kit of 24 words. From now on your current "
                    + "kit adds no device; once the change is done it opens nothing.")
                    .fixedSize(horizontal: false, vertical: true)
                Text(isOwner
                    ? "It takes effect after 72 hours, so a change you didn't start can be cancelled "
                        + "from any of your devices. Until then only this Mac makes changes as the "
                        + "owner. Then your other devices are signed out, invites nobody has used stop "
                        + "working, and your team's apps follow your new keys. Every device on the team "
                        + "must have \(appName) 0.40.0 or later."
                    : "\(ownerName) approves the change after you read them its fingerprint. Until "
                        + "then only this Mac makes changes for your account. Then your other devices "
                        + "are signed out: add them again from this Mac.")
                    .fixedSize(horizontal: false, vertical: true)
                if let error {
                    Label(error, systemImage: "exclamationmark.triangle.fill")
                        .foregroundStyle(.red)
                        .fixedSize(horizontal: false, vertical: true)
                }
                HStack {
                    if busy {
                        ProgressView().controlSize(.small)
                    }
                    Spacer()
                    Button("Cancel") { dismiss() }
                        .keyboardShortcut(.cancelAction)
                    Button("Change Kit") { Task { await start() } }
                        .keyboardShortcut(.defaultAction)
                        .disabled(busy)
                }
            }
        }
        .padding(20)
        .frame(width: 540)
        .keepsToWindowHeight()
        .onChange(of: model.phase) {
            if model.phase != .unlocked {
                kit = nil
                dismiss()
            }
        }
    }

    /// What comes next, beside the new kit.
    private var next: some View {
        let change = model.kitChange
        return Group {
            if let change, change.owner {
                Text("It takes effect \(when(change.until)), at this Mac's first sync after that.")
            } else if let change {
                VStack(alignment: .leading, spacing: 6) {
                    Text("Read this fingerprint to \(ownerName), in person or on a call, for them to "
                        + "approve the change:")
                    Text(change.fingerprint)
                        .font(.system(.body, design: .monospaced))
                        .textSelection(.enabled)
                }
            }
        }
        .fixedSize(horizontal: false, vertical: true)
    }

    private func start() async {
        busy = true
        error = nil
        do {
            kit = try await model.startKitChange()
        } catch let failure {
            error = describe(failure)
        }
        busy = false
    }
}

/// "on 14 Dec at 14:02" from seconds since 1970.
func when(_ seconds: Int64) -> String {
    let date = Date(timeIntervalSince1970: TimeInterval(seconds))
    let time = date.formatted(date: .omitted, time: .shortened)
    if Calendar.current.isDateInToday(date) { return "today at \(time)" }
    if Calendar.current.isDateInTomorrow(date) { return "tomorrow at \(time)" }
    return "on \(date.formatted(.dateTime.day().month(.abbreviated))) at \(time)"
}

/// The 24 words in six rows of four, numbered across the rows so they read in order like
/// text. Hidden, each shows as the same row of dots, so not even word lengths show.
struct RecoveryKitWords: View {
    let words: [String]
    var hidden = false
    var fontSize: CGFloat = 13

    var body: some View {
        Grid(alignment: .leading, horizontalSpacing: 20, verticalSpacing: 8) {
            ForEach(0..<6, id: \.self) { row in
                GridRow {
                    ForEach(0..<4, id: \.self) { column in
                        let index = row * 4 + column
                        let word = index < words.count ? words[index] : ""
                        HStack(spacing: 6) {
                            Text("\(index + 1)")
                                .font(.system(size: fontSize - 2).monospacedDigit())
                                .foregroundStyle(.secondary)
                                .frame(width: 20, alignment: .trailing)
                            Text(hidden ? "••••••••" : word)
                                .font(.system(size: fontSize, design: .monospaced))
                                .foregroundStyle(hidden ? .secondary : .primary)
                                .accessibilityLabel(hidden ? "Hidden" : word)
                        }
                    }
                }
            }
        }
        .padding(16)
        .frame(maxWidth: .infinity)
        .background(.quaternary.opacity(0.4), in: RoundedRectangle(cornerRadius: 10, style: .continuous))
        .overlay {
            RoundedRectangle(cornerRadius: 10, style: .continuous)
                .strokeBorder(.separator.opacity(0.6), lineWidth: 0.5)
        }
    }
}

/// 24 numbered boxes for entering the recovery words, laid out like the kit. Pasting several
/// words into a box fills it and the boxes after it, and typing a space moves on to the
/// next box. Masked unless `hidden` is false.
struct RecoveryWordsInput: View {
    @Binding var words: [String]
    let hidden: Bool
    @FocusState private var focused: Int?

    var body: some View {
        Grid(alignment: .leading, horizontalSpacing: 12, verticalSpacing: 8) {
            ForEach(0..<6, id: \.self) { row in
                GridRow {
                    ForEach(0..<4, id: \.self) { column in
                        let index = row * 4 + column
                        HStack(spacing: 6) {
                            Text("\(index + 1)")
                                .font(.callout.monospacedDigit())
                                .foregroundStyle(.secondary)
                                .frame(width: 20, alignment: .trailing)
                            box(index)
                        }
                    }
                }
            }
        }
    }

    @ViewBuilder
    private func box(_ index: Int) -> some View {
        let text = Binding(get: { words[index] }, set: { enter($0, at: index) })
        Group {
            if hidden {
                SecureField("", text: text)
            } else {
                TextField("", text: text)
                    // Spelling correction could swap one valid word for another.
                    .autocorrectionDisabled()
            }
        }
        .textFieldStyle(.roundedBorder)
        .focused($focused, equals: index)
        .accessibilityLabel("Word \(index + 1)")
    }

    private func enter(_ text: String, at index: Int) {
        guard text.contains(where: \.isWhitespace) else {
            words[index] = text
            return
        }
        let parts = text.split(whereSeparator: \.isWhitespace).map(String.init)
        words[index] = parts.first ?? ""
        for (offset, part) in parts.enumerated().dropFirst() where index + offset < words.count {
            words[index + offset] = part
        }
        // Move on, and leave the box either way: a box still being edited may keep showing
        // everything that was pasted into it.
        if !parts.isEmpty {
            let next = index + parts.count
            focused = next < words.count ? next : nil
        }
    }
}

/// The printed recovery kit: one US Letter page, black on white.
struct RecoveryKitPage: View {
    let kit: RecoveryKit
    let printed: Date

    var body: some View {
        VStack(alignment: .leading, spacing: 18) {
            HStack(spacing: 12) {
                Image(nsImage: NSApp.applicationIconImage)
                    .resizable()
                    .frame(width: 52, height: 52)
                VStack(alignment: .leading, spacing: 3) {
                    Text("Keystead Recovery Kit")
                        .font(.system(size: 24, weight: .bold))
                    Text("For \(kit.name) on \(kit.server), printed "
                        + printed.formatted(date: .long, time: .omitted))
                        .font(.system(size: 11))
                }
            }
            Divider()
            Text("Your 24 words")
                .font(.system(size: 13, weight: .semibold))
            RecoveryKitWords(words: kit.words, fontSize: 15)
            Grid(alignment: .leadingFirstTextBaseline, horizontalSpacing: 14, verticalSpacing: 6) {
                GridRow {
                    Text("Server address").font(.system(size: 11, weight: .semibold))
                    Text(kit.server).font(.system(size: 12, design: .monospaced))
                }
                GridRow {
                    Text("Owner's fingerprint").font(.system(size: 11, weight: .semibold))
                    Text(kit.ownerFingerprint).font(.system(size: 12, design: .monospaced))
                }
                GridRow {
                    Text("Your fingerprint").font(.system(size: 11, weight: .semibold))
                    Text(kit.fingerprint).font(.system(size: 12, design: .monospaced))
                }
            }
            VStack(alignment: .leading, spacing: 6) {
                Text("To recover on a new Mac")
                    .font(.system(size: 13, weight: .semibold))
                Text("Open Keystead, choose Recover an account, and enter the server address, the "
                    + "owner's fingerprint and these 24 words. Then remove your old Mac under "
                    + "People › You, so it can't sign in any more.")
                    .font(.system(size: 11))
                    .fixedSize(horizontal: false, vertical: true)
            }
            VStack(alignment: .leading, spacing: 6) {
                Text("Keep this page safe")
                    .font(.system(size: 13, weight: .semibold))
                Text("Anyone with these words can be you on this server and read everything you "
                    + "can. Keep the page somewhere safe and offline, like a safe or a sealed "
                    + "envelope with someone you trust. Don't photograph it or store it on a "
                    + "computer or online.")
                    .font(.system(size: 11))
                    .fixedSize(horizontal: false, vertical: true)
            }
            Spacer(minLength: 0)
        }
        .padding(48)
        .frame(width: 612, height: 792, alignment: .topLeading)
        .background(Color.white)
        .environment(\.colorScheme, .light)
    }
}

/// Renders the kit to a PDF in memory and opens the print panel, which can also save it
/// as a PDF. Nothing is written to disk unless the user chooses to.
@MainActor
func printRecoveryKit(_ kit: RecoveryKit) {
    let renderer = ImageRenderer(content: RecoveryKitPage(kit: kit, printed: .now))
    let data = NSMutableData()
    renderer.render { size, draw in
        var box = CGRect(origin: .zero, size: size)
        guard let consumer = CGDataConsumer(data: data),
            let pdf = CGContext(consumer: consumer, mediaBox: &box, nil)
        else { return }
        pdf.beginPDFPage(nil)
        draw(pdf)
        pdf.endPDFPage()
        pdf.closePDF()
    }
    guard let document = PDFDocument(data: data as Data),
        let operation = document.printOperation(
            for: NSPrintInfo.shared, scalingMode: .pageScaleToFit, autoRotate: false)
    else { return }
    operation.jobTitle = "Keystead Recovery Kit"
    operation.showsPrintPanel = true
    operation.run()
}
