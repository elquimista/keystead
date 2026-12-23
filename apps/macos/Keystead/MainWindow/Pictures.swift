import AppKit
import Collaboration
import SwiftUI

/// People's pictures, drawn once each by their contents. Kept while unlocked in a bounded
/// cache, forgotten on locking, like logins' website icons.
@MainActor
final class Pictures {
    static let shared = Pictures()
    /// Set while unlocked, to open someone's picture.
    weak var model: AppModel?
    private let cache: NSCache<NSString, NSImage> = {
        let cache = NSCache<NSString, NSImage>()
        cache.countLimit = 256
        return cache
    }()
    private var inFlight: [String: Task<NSImage?, Never>] = [:]

    func cached(_ avatarID: String) -> NSImage? {
        cache.object(forKey: avatarID as NSString)
    }

    func load(_ avatarID: String, of userID: Int64) async -> NSImage? {
        if let existing = cached(avatarID) { return existing }
        if let running = inFlight[avatarID] { return await running.value }
        guard let model else { return nil }
        let task = Task<NSImage?, Never> { @MainActor [weak self, weak model] in
            guard let model, let data = await model.avatar(of: userID) else { return nil }
            let image = await Task.detached { () -> NSImage? in
                guard let decoded = NSImage(data: data) else { return nil }
                _ = decoded.cgImage(forProposedRect: nil, context: nil, hints: nil)
                return decoded
            }.value
            if let self, let image, !Task.isCancelled {
                self.cache.setObject(image, forKey: avatarID as NSString)
            }
            return image
        }
        inFlight[avatarID] = task
        let result = await task.value
        inFlight[avatarID] = nil
        return result
    }

    /// Keeps a picture just set, so it shows without opening the vault.
    func keep(_ data: Data, as avatarID: String) {
        guard cached(avatarID) == nil, let image = NSImage(data: data) else { return }
        cache.setObject(image, forKey: avatarID as NSString)
    }

    func forget() {
        for task in inFlight.values { task.cancel() }
        inFlight.removeAll()
        cache.removeAllObjects()
    }

    /// The picture this Mac's account has, as its login window shows it; nil if there's
    /// none or it can't be read here.
    static var macAccountPicture: NSImage? {
        CBIdentity(name: NSUserName(), authority: .default())?.image
    }
}

extension Avatar {
    /// Someone's picture, or their initials without one.
    init(_ user: User, size: CGFloat) {
        self.init(name: user.name, size: size, avatarID: user.avatarId, userID: user.userId)
    }

    /// Someone's picture by who they are, among the people the vault knows.
    init(name: String, userID: Int64, size: CGFloat) {
        self.init(
            name: name, size: size, avatarID: Pictures.shared.model?.avatarID(of: userID) ?? "",
            userID: userID)
    }
}

/// Your picture, as everyone in the team sees it beside your name: a large round well a
/// picture can be dropped or pasted on (click it, then ⌘V), Choose Image…, your Mac's own
/// picture, or Remove for your initials again. Opens from your picture in the sidebar, and
/// in Settings › Account.
struct PicturePopover: View {
    let model: AppModel
    @State private var working = false
    @State private var problem: String?
    @State private var canSet = true

    private var me: User? {
        model.identity.flatMap { model.user(id: $0.userId) }
    }

    var body: some View {
        VStack(spacing: 12) {
            ZStack {
                if let me {
                    Avatar(me, size: 96)
                } else {
                    Avatar(name: model.identity?.name ?? "", size: 96)
                }
                Circle()
                    .strokeBorder(.quaternary, style: StrokeStyle(lineWidth: 1, dash: [4]))
                    .frame(width: 104, height: 104)
                PictureTaker(enabled: canSet && !working) { picture in
                    if let picture { Task { await use(picture) } }
                }
                .frame(width: 96, height: 96)
                .clipShape(Circle())
            }
            .help(canSet ? "Drop a picture here, or click and paste one" : "")
            Text(problem ?? "Drop or paste a picture on it.")
                .font(.caption)
                .foregroundStyle(.secondary)
                .multilineTextAlignment(.center)
                .fixedSize(horizontal: false, vertical: true)
            VStack(spacing: 8) {
                Button {
                    choose()
                } label: {
                    Text("Choose Image\u{2026}").frame(maxWidth: .infinity)
                }
                if let mac = Pictures.macAccountPicture {
                    Button {
                        Task { await use(mac) }
                    } label: {
                        Text("Use My Mac\u{2019}s Picture").frame(maxWidth: .infinity)
                    }
                }
                Button(role: .destructive) {
                    Task { await remove() }
                } label: {
                    Text("Remove").frame(maxWidth: .infinity)
                }
                .disabled(me?.avatarId.isEmpty ?? true)
            }
            .controlSize(.large)
            .disabled(!canSet || working)
            HStack(spacing: 6) {
                if working {
                    ProgressView().controlSize(.small)
                }
                Text(canSet
                    ? "Everyone in your team sees it, next to your name."
                    : "Pictures need your team\u{2019}s server on Keystead 0.28.0 or later.")
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .multilineTextAlignment(.center)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .padding(16)
        .frame(width: 240)
        .task { canSet = await model.serverTakesAvatars() }
        #if DEBUG
        .onChange(of: model.demoSetsPicture) {
            if model.demoSetsPicture, let picture = NSImage(data: AppModel.demoPicture) {
                Task { await use(picture) }
            }
        }
        #endif
    }

    private func use(_ picture: NSImage) async {
        working = true
        problem = nil
        defer { working = false }
        do {
            try await model.setAvatar(picture)
        } catch {
            problem = describe(error)
        }
    }

    private func remove() async {
        working = true
        problem = nil
        defer { working = false }
        do {
            try await model.removeAvatar()
        } catch {
            problem = describe(error)
        }
    }

    /// Choose Image…: the Open panel, for a picture from a file.
    private func choose() {
        let panel = NSOpenPanel()
        panel.allowedContentTypes = [.image]
        panel.message = "Choose a picture of yourself for your team to see."
        panel.prompt = "Choose"
        let use = { (picture: NSImage) in _ = Task { await self.use(picture) } }
        panel.begin { response in
            guard response == .OK, let url = panel.url, let picture = NSImage(contentsOf: url) else { return }
            use(picture)
        }
    }
}

/// Your picture as a button: a click opens the picture popover to change it.
struct MyPicture: View {
    let model: AppModel
    var size: CGFloat = 28
    @State private var showsPopover = false

    var body: some View {
        Button {
            showsPopover = true
        } label: {
            Group {
                if let me = model.identity.flatMap({ model.user(id: $0.userId) }) {
                    Avatar(me, size: size)
                } else {
                    Avatar(name: model.identity?.name ?? "", size: size)
                }
            }
            .contentShape(Circle())
        }
        .buttonStyle(.plain)
        .help("Change your picture")
        .popover(isPresented: $showsPopover, arrowEdge: .top) {
            PicturePopover(model: model)
        }
        #if DEBUG
        .onChange(of: model.demoShowsPicturePopover) {
            showsPopover = model.demoShowsPicturePopover && size <= 28
        }
        #endif
    }
}
