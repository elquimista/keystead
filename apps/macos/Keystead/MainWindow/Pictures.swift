import AppKit
import Collaboration
import SwiftUI

/// People's pictures, drawn once each by their contents. Kept while unlocked, forgotten on
/// locking, like logins' website icons.
@Observable
final class Pictures {
    static let shared = Pictures()
    /// Set while unlocked, to open someone's picture.
    @ObservationIgnored weak var model: AppModel?
    private(set) var images: [String: NSImage] = [:]
    @ObservationIgnored private var loading: Set<String> = []

    func load(_ avatarID: String, of userID: Int64) async {
        guard images[avatarID] == nil, !loading.contains(avatarID), let model else { return }
        loading.insert(avatarID)
        defer { loading.remove(avatarID) }
        if let data = await model.avatar(of: userID), let image = NSImage(data: data) {
            images[avatarID] = image
        }
    }

    /// Keeps a picture just set, so it shows without opening the vault.
    func keep(_ data: Data, as avatarID: String) {
        guard images[avatarID] == nil, let image = NSImage(data: data) else { return }
        images[avatarID] = image
    }

    func forget() {
        images = [:]
        loading = []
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
        model.identity.flatMap { identity in model.users.first { $0.userId == identity.userId } }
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
        let use = { (picture: NSImage) in Task { await self.use(picture) } }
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
                if let me = model.identity.flatMap({ identity in
                    model.users.first { $0.userId == identity.userId }
                }) {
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
