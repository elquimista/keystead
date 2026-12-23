import CoreImage.CIFilterBuiltins
import SwiftUI
import UniformTypeIdentifiers

/// A login's tile: the first letter of its name on a colour picked from its website, or
/// from its name without one, so logins for the same site look alike; or the colour and
/// symbol or emoji chosen for it (see `TileLook`). Drawn here, never fetched: no server
/// learns which sites you have logins for.
struct LoginTile: View {
    let name: String
    let url: String
    var size: CGFloat = 28
    /// Grey, for a deleted or archived login: its website icon or picture in shades of grey,
    /// or what it shows on grey.
    var muted = false
    /// The colour chosen for it, by name, and what it shows: as a login keeps them.
    var color = ""
    var icon = ""
    /// Its website's icon, shown in place of the rest.
    var image: NSImage?
    /// The website icon it keeps, by its contents, loaded from the login when shown.
    var imageID = ""
    var itemID = ""
    @State private var loaded: CachedTileImage?
    @State private var loadedID = ""

    init(
        name: String, url: String, size: CGFloat = 28, muted: Bool = false, color: String = "",
        icon: String = "", image: NSImage? = nil, imageID: String = "", itemID: String = ""
    ) {
        self.name = name
        self.url = url
        self.size = size
        self.muted = muted
        self.color = color
        self.icon = icon
        self.image = image
        self.imageID = imageID
        self.itemID = itemID
    }

    /// The login's tile, as it chose it, its website icon loaded when it keeps one.
    init(_ item: ItemSummary, size: CGFloat = 28) {
        // Grey for an archived one, as for a deleted one: not in use.
        self.init(
            name: item.name, url: item.url, size: size, muted: item.isArchived,
            color: item.tileColor, icon: item.tileIcon, imageID: item.tileImageId, itemID: item.id)
    }

    var body: some View {
        if let image {
            websiteTile(muted ? TileImages.shared.monochrome(image, id: imageID) : image, fills: image.fillsItsSquare)
        } else if let cached = (!imageID.isEmpty && loadedID == imageID ? loaded : nil)
            ?? (imageID.isEmpty ? nil : TileImages.shared.cached(imageID))
        {
            // Grey, the same picture: drawn again in shades of grey, not filtered on screen.
            websiteTile(muted ? TileImages.shared.monochrome(cached) : cached.image, fills: cached.fillsItsSquare)
        } else {
            drawn
                .task(id: imageID) {
                    guard !imageID.isEmpty else {
                        loaded = nil
                        loadedID = ""
                        return
                    }
                    if let fetched = await TileImages.shared.load(imageID, of: itemID) {
                        loadedID = imageID
                        loaded = fetched
                    }
                }
        }
    }

    /// A website's icon: one drawn to fill its square, as Apple's touch icons are, fills the
    /// tile; a shape on a clear background sits on white, inset a little, as Safari shows
    /// its favourites.
    private func websiteTile(_ website: NSImage, fills: Bool) -> some View {
        let shape = RoundedRectangle(cornerRadius: size * 0.24, style: .continuous)
        return shape
            .fill(Color.white)
            .overlay {
                Image(nsImage: website)
                    .resizable()
                    .interpolation(.high)
                    .aspectRatio(contentMode: fills ? .fill : .fit)
                    .padding(fills ? 0 : size * 0.12)
            }
            .clipShape(shape)
            .overlay { shape.strokeBorder(.black.opacity(0.12), lineWidth: 0.5) }
            .frame(width: size, height: size)
            .accessibilityHidden(true)
    }

    private var drawn: some View {
        let shape = RoundedRectangle(cornerRadius: size * 0.24, style: .continuous)
        let fill = muted ? Color.gray
            : TileLook.color(named: color) ?? Self.color(for: Self.colorKey(name: name, url: url))
        return shape
            .fill(fill.gradient)
            .overlay {
                switch TileLook.icon(icon) {
                case .symbol(let symbol):
                    Image(systemName: symbol)
                        .font(.system(size: size * 0.44, weight: .semibold))
                        .foregroundStyle(.white)
                        .shadow(color: .black.opacity(0.15), radius: 0.5, y: 0.5)
                case .emoji(let emoji):
                    if muted {
                        Image(nsImage: TileImages.shared.monochrome(emoji: emoji, size: size * 0.58))
                    } else {
                        Text(emoji)
                            .font(.system(size: size * 0.58))
                    }
                case .letter:
                    Text(Self.initial(of: name))
                        .font(.system(size: size * 0.48, weight: .semibold, design: .rounded))
                        .foregroundStyle(.white)
                        .shadow(color: .black.opacity(0.15), radius: 0.5, y: 0.5)
                }
            }
            .overlay {
                shape.strokeBorder(.black.opacity(0.08), lineWidth: 0.5)
            }
            .frame(width: size, height: size)
            .accessibilityHidden(true)
    }

    /// The first letter or digit of the name, capitalised.
    static func initial(of name: String) -> String {
        guard let first = name.first(where: { $0.isLetter || $0.isNumber }) else { return "•" }
        return String(first).uppercased()
    }

    /// The site's whole host name, such as "accounts.google.com", or the name without one.
    /// Every part counts but a leading "www.", the same site with or without it: a host's
    /// last two parts aren't its site where a country's domain has two ("bank.co.uk" and
    /// "shop.co.uk" would match), so "mail.google.com" and "accounts.google.com" get colours
    /// of their own too.
    static func colorKey(name: String, url: String) -> String {
        let trimmed = url.trimmingCharacters(in: .whitespaces)
        if !trimmed.isEmpty,
            let host = URL(string: trimmed.contains("://") ? trimmed : "https://\(trimmed)")?.host()
        {
            let lowered = host.lowercased()
            return lowered.hasPrefix("www.") ? String(lowered.dropFirst(4)) : lowered
        }
        return name.lowercased()
    }

    /// The same colour for the same key on every launch: FNV-1a, as Swift's own hashing
    /// changes between launches.
    static func color(for key: String) -> Color {
        var hash: UInt64 = 0xcbf2_9ce4_8422_2325
        for byte in key.utf8 {
            hash = (hash ^ UInt64(byte)) &* 0x0000_0100_0000_01b3
        }
        return palette[Int(hash % UInt64(palette.count))]
    }

    /// Colours white letters read well on, in light and dark.
    private static let palette: [Color] = [
        .blue, .indigo, .purple, .pink, .red, .orange, .green, .teal, .brown, .gray,
    ]
}

extension NSImage {
    /// Whether all four corners are opaque: an icon drawn to fill its square, rather than a
    /// shape on a clear background.
    var fillsItsSquare: Bool {
        guard let cgImage = cgImage(forProposedRect: nil, context: nil, hints: nil) else { return false }
        let bitmap = NSBitmapImageRep(cgImage: cgImage)
        let (right, bottom) = (bitmap.pixelsWide - 1, bitmap.pixelsHigh - 1)
        guard right > 0, bottom > 0 else { return false }
        return [(0, 0), (right, 0), (0, bottom), (right, bottom)].allSatisfy { x, y in
            (bitmap.colorAt(x: x, y: y)?.alphaComponent ?? 0) > 0.95
        }
    }
}

/// A decoded website icon, whether it fills its square (worked out once off the view path),
/// and its greyscale copy once needed.
final class CachedTileImage: NSObject, @unchecked Sendable {
    let image: NSImage
    let fillsItsSquare: Bool
    var monochromeImage: NSImage?

    init(image: NSImage, fillsItsSquare: Bool) {
        self.image = image
        self.fillsItsSquare = fillsItsSquare
    }
}

/// Logins' website icons, drawn once each by their contents (logins for the same site share
/// one) and kept in memory only, bounded by `NSCache`, until Keystead locks. Not `@Observable`:
/// each `LoginTile` holds its own loaded image so one icon arriving doesn't redraw the list.
@MainActor
final class TileImages {
    static let shared = TileImages()
    /// Set while unlocked, to open a login's icon.
    weak var model: AppModel?
    private let cache: NSCache<NSString, CachedTileImage> = {
        let cache = NSCache<NSString, CachedTileImage>()
        cache.countLimit = 1024
        return cache
    }()
    private let greys: NSCache<NSString, NSImage> = {
        let cache = NSCache<NSString, NSImage>()
        cache.countLimit = 256
        return cache
    }()
    private var inFlight: [String: Task<CachedTileImage?, Never>] = [:]

    func cached(_ imageID: String) -> CachedTileImage? {
        cache.object(forKey: imageID as NSString)
    }

    func load(_ imageID: String, of itemID: String) async -> CachedTileImage? {
        if let existing = cached(imageID) { return existing }
        if let running = inFlight[imageID] { return await running.value }
        guard let model else { return nil }
        let task = Task<CachedTileImage?, Never> { @MainActor [weak self, weak model] in
            guard let model, let data = await model.tileImage(of: itemID) else { return nil }
            let decoded = await Task.detached { () -> CachedTileImage? in
                guard let image = NSImage(data: data) else { return nil }
                return CachedTileImage(image: image, fillsItsSquare: image.fillsItsSquare)
            }.value
            if let self, let decoded, !Task.isCancelled {
                self.cache.setObject(decoded, forKey: imageID as NSString)
            }
            return decoded
        }
        inFlight[imageID] = task
        let result = await task.value
        inFlight[imageID] = nil
        return result
    }

    /// Keeps an icon just saved in a login, so its tile shows it without opening the login.
    func keep(_ data: Data, as imageID: String) {
        guard cached(imageID) == nil, let image = NSImage(data: data) else { return }
        cache.setObject(
            CachedTileImage(image: image, fillsItsSquare: image.fillsItsSquare),
            forKey: imageID as NSString)
    }

    func monochrome(_ entry: CachedTileImage) -> NSImage {
        if let grey = entry.monochromeImage { return grey }
        let grey = entry.image.monochrome
        entry.monochromeImage = grey
        return grey
    }

    /// An icon in shades of grey, for an archived login's tile: made once per icon and kept
    /// with it, or made each time for a picture with no id.
    func monochrome(_ image: NSImage, id imageID: String) -> NSImage {
        if imageID.isEmpty { return image.monochrome }
        if let entry = cached(imageID) { return monochrome(entry) }
        if let grey = greys.object(forKey: imageID as NSString) { return grey }
        let grey = image.monochrome
        greys.setObject(grey, forKey: imageID as NSString)
        return grey
    }

    /// An emoji in shades of grey, at a size, for an archived login's tile: drawn once, then
    /// kept.
    func monochrome(emoji: String, size: CGFloat) -> NSImage {
        let key = "emoji:\(emoji):\(size)" as NSString
        if let grey = greys.object(forKey: key) { return grey }
        let renderer = ImageRenderer(content: Text(emoji).font(.system(size: size)))
        renderer.scale = NSScreen.main?.backingScaleFactor ?? 2
        let grey = renderer.nsImage?.monochrome ?? NSImage()
        greys.setObject(grey, forKey: key)
        return grey
    }

    func forget() {
        for task in inFlight.values { task.cancel() }
        inFlight.removeAll()
        cache.removeAllObjects()
        greys.removeAllObjects()
    }
}

extension NSImage {
    private static let imageContext = CIContext()

    /// The same picture in shades of grey, drawn again with Core Image.
    var monochrome: NSImage {
        guard let picture = cgImage(forProposedRect: nil, context: nil, hints: nil) else { return self }
        let filter = CIFilter.colorControls()
        filter.inputImage = CIImage(cgImage: picture)
        filter.saturation = 0
        guard let output = filter.outputImage,
              let grey = Self.imageContext.createCGImage(output, from: output.extent)
        else { return self }
        return NSImage(cgImage: grey, size: size)
    }
}

/// The tile popover's square, an image well as a picture in Contacts or Finder's Get Info
/// is: a picture dropped on it, or pasted (click it, then ⌘V), goes on the tile.
struct PictureWell: View {
    let image: Data?
    let enabled: Bool
    let take: (NSImage?) -> Void

    var body: some View {
        ZStack {
            if let image, let picture = NSImage(data: image) {
                RoundedRectangle(cornerRadius: 7).fill(Color.accentColor.opacity(0.25))
                RoundedRectangle(cornerRadius: 7).strokeBorder(Color.accentColor, lineWidth: 1.5)
                Image(nsImage: picture)
                    .resizable()
                    .aspectRatio(contentMode: .fit)
                    .padding(5)
            } else {
                RoundedRectangle(cornerRadius: 7)
                    .strokeBorder(.quaternary, style: StrokeStyle(lineWidth: 1, dash: [3]))
                Image(systemName: "photo")
                    .foregroundStyle(.tertiary)
            }
            PictureTaker(enabled: enabled, take: take)
        }
        .frame(width: 30, height: 30)
        .help(enabled ? "Drop a picture here, or click and paste one" : "")
    }
}

/// An editable AppKit image view, kept empty: it takes a picture dropped or pasted on it
/// the way an image well does, focus ring and all, and hands it on.
struct PictureTaker: NSViewRepresentable {
    let enabled: Bool
    let take: (NSImage?) -> Void

    final class Coordinator: NSObject {
        var take: (NSImage?) -> Void = { _ in }

        @objc func changed(_ sender: NSImageView) {
            let picture = sender.image
            sender.image = nil
            take(picture)
        }
    }

    func makeCoordinator() -> Coordinator { Coordinator() }

    func makeNSView(context: Context) -> NSImageView {
        let view = NSImageView()
        view.imageFrameStyle = .none
        view.isEditable = enabled
        view.target = context.coordinator
        view.action = #selector(Coordinator.changed(_:))
        view.setAccessibilityLabel("Picture for the tile")
        return view
    }

    func updateNSView(_ view: NSImageView, context: Context) {
        view.isEditable = enabled
        context.coordinator.take = take
    }
}

/// A picture from what's dropped: an image itself (from a web page or Preview), or an
/// image file (from Finder).
enum PictureDrops {
    /// Hands the first picture among `providers` to `use`, on the main thread. Returns
    /// whether there's one to try.
    static func load(_ providers: [NSItemProvider], use: @escaping @MainActor (NSImage) -> Void) -> Bool {
        guard let provider = providers.first else { return false }
        if provider.canLoadObject(ofClass: NSImage.self) {
            _ = provider.loadObject(ofClass: NSImage.self) { object, _ in
                guard let picture = object as? NSImage else { return }
                let box = PictureBox(picture)
                DispatchQueue.main.async { use(box.picture) }
            }
            return true
        }
        if provider.hasItemConformingToTypeIdentifier(UTType.fileURL.identifier) {
            _ = provider.loadObject(ofClass: URL.self) { url, _ in
                guard let url, let picture = NSImage(contentsOf: url) else { return }
                let box = PictureBox(picture)
                DispatchQueue.main.async { use(box.picture) }
            }
            return true
        }
        return false
    }

    /// Carries a picture to the main thread: it's only read there.
    private final class PictureBox: @unchecked Sendable {
        let picture: NSImage
        init(_ picture: NSImage) { self.picture = picture }
    }
}

/// How a tile's chosen colour and icon look on the Mac. A login keeps names that every
/// Keystead app knows (the core's `tile_colors` and `tile_symbols`), not anything of the Mac's
/// own: here each colour is the system's colour of that name, and each symbol an SF Symbol;
/// Windows and Linux map them to Fluent icons. A name this app doesn't know, from a newer
/// one, shows as the automatic colour or the letter.
enum TileLook {
    enum Icon: Equatable {
        case letter
        case symbol(String)
        case emoji(String)
    }

    /// The colours, by name, in the order they're offered.
    static let colors: [(name: String, color: Color)] = tileColors().compactMap { name in
        colorTable[name].map { (name, $0) }
    }

    /// The symbols, by name, in the order they're offered, with their SF Symbol.
    static let symbols: [(name: String, symbol: String)] = tileSymbols().compactMap { name in
        symbolTable[name].map { (name, $0) }
    }

    static func color(named name: String) -> Color? { colorTable[name] }

    static func icon(_ value: String) -> Icon {
        if value.hasPrefix("symbol:"), let symbol = symbolTable[String(value.dropFirst(7))] {
            return .symbol(symbol)
        }
        if value.hasPrefix("emoji:"), !value.dropFirst(6).isEmpty {
            return .emoji(String(value.dropFirst(6)))
        }
        return .letter
    }

    private static let colorTable: [String: Color] = [
        "blue": .blue, "indigo": .indigo, "purple": .purple, "pink": .pink, "red": .red,
        "orange": .orange, "yellow": .yellow, "green": .green, "mint": .mint, "teal": .teal,
        "brown": .brown, "gray": .gray,
    ]

    /// Every name in the core's list has one (checked by the demo's snapshots).
    static let symbolTable: [String: String] = [
        "key": "key.fill", "lock": "lock.fill", "shield": "shield.fill",
        "server": "server.rack", "database": "cylinder.split.1x2.fill",
        "drive": "externaldrive.fill", "cloud": "cloud.fill", "globe": "globe",
        "router": "wifi.router.fill", "wifi": "wifi", "mail": "envelope.fill",
        "chat": "bubble.left.and.bubble.right.fill", "card": "creditcard.fill",
        "bank": "building.columns.fill", "money": "banknote.fill", "cart": "cart.fill",
        "briefcase": "briefcase.fill", "person": "person.fill", "people": "person.2.fill",
        "home": "house.fill", "building": "building.2.fill", "terminal": "terminal.fill",
        "code": "chevron.left.forwardslash.chevron.right", "computer": "desktopcomputer",
        "laptop": "laptopcomputer", "phone": "iphone", "printer": "printer.fill",
        "camera": "camera.fill", "game": "gamecontroller.fill",
        "tools": "wrench.and.screwdriver.fill", "document": "doc.fill",
        "chart": "chart.bar.fill", "calendar": "calendar", "airplane": "airplane",
        "car": "car.fill", "music": "music.note", "video": "play.rectangle.fill",
        "star": "star.fill", "heart": "heart.fill",
    ]
}

/// A person's avatar: their initials on grey, as in Contacts.
struct Avatar: View {
    let name: String
    var size: CGFloat = 28
    /// Their picture, when it's at hand already, as on the lock screen.
    var image: NSImage?
    /// Their picture by its contents, loaded from the vault when shown; empty for none.
    var avatarID = ""
    var userID: Int64?
    @State private var loaded: NSImage?
    @State private var loadedID = ""

    var body: some View {
        if let picture = image
            ?? (!avatarID.isEmpty && loadedID == avatarID ? loaded : nil)
            ?? (avatarID.isEmpty ? nil : Pictures.shared.cached(avatarID))
        {
            Image(nsImage: picture)
                .resizable()
                .aspectRatio(contentMode: .fill)
                .frame(width: size, height: size)
                .clipShape(Circle())
                .overlay { Circle().strokeBorder(.black.opacity(0.1), lineWidth: 0.5) }
                .accessibilityHidden(true)
        } else {
            Circle()
                .fill(Color.gray.gradient)
                .overlay {
                    Text(Self.initials(of: name))
                        .font(.system(size: size * 0.4, weight: .semibold, design: .rounded))
                        .foregroundStyle(.white)
                }
                .frame(width: size, height: size)
                .accessibilityHidden(true)
                .task(id: avatarID) {
                    guard !avatarID.isEmpty, let userID else {
                        loaded = nil
                        loadedID = ""
                        return
                    }
                    if let fetched = await Pictures.shared.load(avatarID, of: userID) {
                        loadedID = avatarID
                        loaded = fetched
                    }
                }
        }
    }

    /// The first letter of the first and last words: "Olivia Park" is "OP", "Mo" is "M".
    static func initials(of name: String) -> String {
        let words = name.split(whereSeparator: \.isWhitespace)
        let letters = [words.first, words.count > 1 ? words.last : nil]
            .compactMap { $0?.first(where: { $0.isLetter || $0.isNumber }) }
        return letters.isEmpty ? "•" : String(letters).uppercased()
    }
}

/// A group's tile: people on indigo.
struct GroupTile: View {
    var size: CGFloat = 28

    var body: some View {
        RoundedRectangle(cornerRadius: size * 0.24, style: .continuous)
            .fill(Color.indigo.gradient)
            .overlay {
                Image(systemName: "person.3.fill")
                    .font(.system(size: size * 0.34, weight: .semibold))
                    .foregroundStyle(.white)
            }
            .frame(width: size, height: size)
            .accessibilityHidden(true)
    }
}

/// A page's header: its picture, its name and a line about it, above its first section.
/// The mark on a login's tile in lists, for one that signs in without a password, as Finder
/// marks an alias: an envelope for an emailed code, a link for an account elsewhere. Put on
/// a tile with `.overlay(alignment: .bottomTrailing)`.
struct SignInBadge: View {
    let item: ItemSummary
    /// The tile's size, which the mark follows.
    let tileSize: CGFloat

    var body: some View {
        if item.signsIn {
            let size = (tileSize * 0.46).rounded()
            Image(systemName: item.signsInByEmail ? "envelope.fill" : "link")
                .font(.system(size: size * 0.5, weight: .bold))
                .foregroundStyle(.white)
                .frame(width: size, height: size)
                .background(Color(nsColor: .systemGray), in: Circle())
                // Set off from the tile under it by the window's own colour.
                .overlay(Circle().strokeBorder(Color(nsColor: .windowBackgroundColor), lineWidth: 1.5))
                .offset(x: tileSize * 0.14, y: tileSize * 0.14)
                .help(item.signsInByEmail
                    ? "Signs in with a code or link sent by email"
                    : "Signs in with \(item.signInName)")
                .accessibilityLabel(item.signsInByEmail
                    ? "Signs in with a code or link sent by email"
                    : "Signs in with \(item.signInName)")
        }
    }
}

struct PageHeader<Picture: View>: View {
    let title: String
    let subtitle: String
    @ViewBuilder let picture: Picture

    var body: some View {
        HStack(spacing: 14) {
            picture
            VStack(alignment: .leading, spacing: 2) {
                Text(title)
                    .font(.title2.weight(.semibold))
                    .foregroundStyle(.primary)
                    .lineLimit(2)
                Text(subtitle)
                    .font(.subheadline)
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
            }
        }
        .textCase(nil)
        .padding(.bottom, 10)
    }
}

/// What a row is about on the left, and the button for it on the right, as System Settings
/// lays out actions.
struct ActionRow: View {
    let title: String
    let button: String
    var role: ButtonRole?
    var disabled = false
    let action: () -> Void

    var body: some View {
        LabeledContent(title) {
            Button(button, role: role, action: action)
                .disabled(disabled)
        }
    }
}

/// Chooses a login's tile, as Reminders' List Info chooses a list's: a colour, Automatic
/// first (picked from its website, as an untouched login's is), then its letter or a
/// symbol, or an emoji from the Mac's emoji picker. Reset goes back to the letter on the
/// automatic colour.
struct TilePicker: View {
    let model: AppModel
    let name: String
    let url: String
    /// The server keeps website icons (0.27.0 and later).
    let canUseWebsiteIcon: Bool
    @Binding var color: String
    @Binding var icon: String
    /// The website's icon, shown in place of the rest while there's one.
    @Binding var image: Data?
    @State private var emoji = ""
    @FocusState private var emojiFocused: Bool
    @State private var fetching = false
    @State private var problem: String?

    private static let columns = 10

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            websiteRow
            Divider()
            HStack(spacing: 8) {
                swatch(name: "", label: "Automatic") {
                    Circle().fill(AngularGradient(
                        colors: [.red, .orange, .yellow, .green, .blue, .purple, .red],
                        center: .center))
                }
                ForEach(TileLook.colors, id: \.name) { choice in
                    swatch(name: choice.name, label: choice.name.capitalized) {
                        Circle().fill(choice.color.gradient)
                    }
                }
            }
            Divider()
            LazyVGrid(
                columns: Array(repeating: GridItem(.fixed(30), spacing: 8), count: Self.columns),
                spacing: 8
            ) {
                iconButton("", label: "Letter") {
                    Text(LoginTile.initial(of: name))
                        .font(.system(size: 15, weight: .semibold, design: .rounded))
                }
                ForEach(TileLook.symbols, id: \.name) { choice in
                    iconButton("symbol:\(choice.name)", label: choice.name.capitalized) {
                        Image(systemName: choice.symbol)
                            .font(.system(size: 14))
                    }
                }
            }
            Divider()
            HStack(spacing: 8) {
                // Typed, pasted or picked from the emoji picker: the last one goes on the tile.
                TextField("Emoji", text: $emoji, prompt: Text("Emoji"))
                    .textFieldStyle(.roundedBorder)
                    .frame(width: 80)
                    .focused($emojiFocused)
                    .onChange(of: emoji) { take(emoji) }
                Button("Emoji\u{2026}") {
                    emojiFocused = true
                    NSApp.orderFrontCharacterPalette(nil)
                }
                .help("Choose an emoji for the tile")
                Spacer()
                Button("Reset") {
                    color = ""
                    icon = ""
                    if image != nil { image = nil }
                }
                .help("The letter on a colour picked from its website")
                .disabled(color.isEmpty && icon.isEmpty && image == nil)
            }
        }
        .padding(14)
        .fixedSize()
        #if DEBUG
        .onChange(of: model.demoUsesWebsiteIcon) {
            if model.demoUsesWebsiteIcon { Task { await fetch(fresh: false) } }
        }
        .onChange(of: model.demoPastesPicture) {
            if model.demoPastesPicture, let picture = NSImage(data: AppModel.demoPicture) {
                Task { await use(picture) }
            }
        }
        #endif
    }

    /// The tile's picture: the site's icon (the one another of your logins keeps for the
    /// site, or else fetched from the site once), or one of your own, dropped or pasted on
    /// the square or chosen from a file. It's kept in the login, so everyone who has it sees
    /// it without fetching. With one, Get from Website fetches a fresh copy of the site's.
    /// Picking a symbol, an emoji or the letter puts it away.
    private var websiteRow: some View {
        HStack(spacing: 10) {
            PictureWell(image: image, enabled: canUseWebsiteIcon && !fetching) { picture in
                Task { await use(picture) }
            }
            VStack(alignment: .leading, spacing: 3) {
                HStack(spacing: 8) {
                    Button(image == nil ? "Use Site Icon" : "Get from Website") {
                        Task { await fetch(fresh: image != nil) }
                    }
                    .disabled(!canUseWebsiteIcon || site == nil || fetching)
                    .help(help)
                    Button("Choose Image\u{2026}") { choose() }
                        .disabled(!canUseWebsiteIcon || fetching)
                        .help(canUseWebsiteIcon
                            ? "Puts a picture from a file on the tile"
                            : "Pictures on tiles need your server on 0.27.0 or later")
                }
                // What went wrong, else how else to give it a picture: one line either way.
                Text(problem ?? (image == nil
                    ? "Or drop or paste a picture on the square."
                    : "Drop or paste another picture on the square to replace it."))
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
            if fetching {
                ProgressView()
                    .controlSize(.small)
            }
            Spacer(minLength: 0)
        }
    }

    /// The login's site, as its URL says; nil without one.
    private var site: String? {
        let trimmed = url.trimmingCharacters(in: .whitespaces)
        guard !trimmed.isEmpty else { return nil }
        return URL(string: trimmed.contains("://") ? trimmed : "https://\(trimmed)")?.host()
    }

    private var help: String {
        if !canUseWebsiteIcon { return "Site icons need your server on 0.27.0 or later" }
        guard let site else { return "Give the login a URL first" }
        return image == nil
            ? "Uses the icon another of your logins keeps for \(site), or else fetches it from "
                + "\(site), and keeps it with this login"
            : "Fetches a fresh copy of \(site)\u{2019}s icon from \(site)"
    }

    /// A picture of your own, dropped or pasted on the square or chosen from a file: drawn
    /// as the login will keep it. Nil, from Delete on the square, takes the picture away.
    private func use(_ picture: NSImage?) async {
        guard let picture else {
            image = nil
            return
        }
        problem = nil
        guard let data = AppModel.pngData(of: picture) else {
            problem = "That picture can\u{2019}t be read."
            return
        }
        fetching = true
        defer { fetching = false }
        do {
            image = try await model.pictureForTile(from: data)
            icon = ""
        } catch {
            problem = "That picture can\u{2019}t be used: \(describe(error))."
        }
    }

    /// Choose Image…: the Open panel, for a picture from a file.
    private func choose() {
        let panel = NSOpenPanel()
        panel.allowedContentTypes = [.image]
        panel.message = "Choose a picture for the tile."
        panel.prompt = "Choose"
        let use = { (picture: NSImage) in _ = Task { await self.use(picture) } }
        panel.begin { response in
            guard response == .OK, let url = panel.url, let picture = NSImage(contentsOf: url) else { return }
            use(picture)
        }
    }

    /// Use Site Icon, or with `fresh`, Get from Website: from the site even if a login
    /// already keeps its icon, this one included.
    private func fetch(fresh: Bool) async {
        fetching = true
        problem = nil
        defer { fetching = false }
        do {
            if fresh {
                image = try await model.freshWebsiteIcon(for: url)
            } else {
                image = try await model.websiteIcon(for: url)
            }
            icon = ""
        } catch {
            problem = describe(error)
        }
    }

    private func swatch<Fill: View>(name: String, label: String, @ViewBuilder fill: () -> Fill) -> some View {
        Button {
            color = name
        } label: {
            ZStack {
                fill()
                if color == name {
                    Circle().strokeBorder(.white, lineWidth: 2).padding(3)
                }
            }
            .frame(width: 22, height: 22)
            .contentShape(Circle())
        }
        .buttonStyle(.plain)
        .help(label)
        .accessibilityLabel(label)
        .accessibilityAddTraits(color == name ? .isSelected : [])
    }

    private func iconButton<Glyph: View>(_ value: String, label: String, @ViewBuilder glyph: () -> Glyph) -> some View {
        let picked = image == nil && icon == value
        return Button {
            icon = value
            if image != nil { image = nil }
        } label: {
            ZStack {
                if picked {
                    RoundedRectangle(cornerRadius: 7).fill(Color.accentColor.opacity(0.25))
                    RoundedRectangle(cornerRadius: 7).strokeBorder(Color.accentColor, lineWidth: 1.5)
                }
                glyph()
                    .foregroundStyle(picked ? .primary : .secondary)
            }
            .frame(width: 30, height: 30)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .help(label)
        .accessibilityLabel(label)
        .accessibilityAddTraits(picked ? .isSelected : [])
    }

    /// The last emoji typed, if any, goes on the tile; the field empties for the next.
    private func take(_ text: String) {
        guard let last = text.last(where: { character in
            character.unicodeScalars.contains { $0.properties.isEmojiPresentation }
                || character.unicodeScalars.count > 1 && character.unicodeScalars.contains { $0.properties.isEmoji }
        }) else { return }
        icon = "emoji:\(last)"
        if image != nil { image = nil }
        DispatchQueue.main.async { emoji = "" }
    }
}
