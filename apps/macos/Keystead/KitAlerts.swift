import AppKit
@preconcurrency import UserNotifications

/// Tells the person when a device was added to their account with its Recovery Kit, with a
/// notification of macOS, also while Keystead is locked: every minute it asks the server
/// with this Mac's check token, which opens nothing else (see `lockedKitDevices`), and while
/// unlocked it hears at each sync. Each device is told about once on this Mac; while
/// the person is looking at the unlocked window, the notice there says it instead.
@MainActor
final class KitAlerts {
    /// The devices this Mac has told about, by id, so each is told once. Not secret.
    private static let toldKey = "KitDevicesTold"
    private static let interval: Duration = .seconds(60)

    private let model: AppModel
    private var task: Task<Void, Never>?

    init(model: AppModel) {
        self.model = model
        model.onKitDevices = { [weak self] devices in self?.tell(devices) }
    }

    /// Asks soon after launch, then every minute while locked.
    func start() {
        task?.cancel()
        task = Task { [weak self] in
            try? await Task.sleep(for: .seconds(20))
            while !Task.isCancelled {
                await self?.check()
                try? await Task.sleep(for: Self.interval)
            }
        }
    }

    /// Asks the server, without unlocking, which devices the kit added. Not while unlocked:
    /// the syncs say it then, as soon as the server has it.
    private func check() async {
        guard model.phase != .unlocked, let path = model.profilePath else { return }
        let devices = await Task.detached { try? lockedKitDevices(profilePath: path) }.value
        guard let devices = devices ?? nil else { return }
        tell(devices)
    }

    /// Tells about each device not told about yet: in a notification, unless the person is
    /// looking at the unlocked window, whose notice says it. Ones the server no longer lists
    /// are forgotten.
    private func tell(_ devices: [AccountDevice]) {
        let defaults = UserDefaults.standard
        let listed = Set(devices.map(\.deviceId))
        var told = Set(defaults.stringArray(forKey: Self.toldKey) ?? []).intersection(listed)
        let new = devices.filter { !told.contains($0.deviceId) }
        told.formUnion(new.map(\.deviceId))
        defaults.set(Array(told).sorted(), forKey: Self.toldKey)
        guard !new.isEmpty, !(NSApp.isActive && model.phase == .unlocked) else { return }
        for device in new {
            post(device)
        }
    }

    private func post(_ device: AccountDevice) {
        let content = UNMutableNotificationContent()
        content.title = "A device was added with your Recovery Kit"
        let name = device.name.isEmpty ? "A device" : "\u{201C}\(device.name)\u{201D}"
        content.body = "\(name) was added to your account\(Self.when(device)). If it wasn\u{2019}t you, "
            + "open \(appName) to remove it: whoever added it has your kit\u{2019}s words."
        content.sound = .default
        content.threadIdentifier = "kit-devices"
        let request = UNNotificationRequest(identifier: "kit-\(device.deviceId)", content: content, trigger: nil)
        // Asked the first time there's something to tell, not before.
        Task {
            let center = UNUserNotificationCenter.current()
            guard (try? await center.requestAuthorization(options: [.alert, .sound])) == true else { return }
            try? await center.add(request)
        }
    }

    /// " today at 2:02 PM", " yesterday at 9:15 AM", " on Dec 3 at 6:40 PM".
    static func when(_ device: AccountDevice) -> String {
        guard let added = device.addedAt else { return "" }
        let date = Date(timeIntervalSince1970: TimeInterval(added))
        let time = date.formatted(date: .omitted, time: .shortened)
        if Calendar.current.isDateInToday(date) { return " today at \(time)" }
        if Calendar.current.isDateInYesterday(date) { return " yesterday at \(time)" }
        return " on \(date.formatted(.dateTime.day().month(.abbreviated))) at \(time)"
    }

    #if DEBUG
    /// `-kitAlertTest`, in Debug builds: posts a made-up notice right away, to see it.
    static var testRequested: Bool { CommandLine.arguments.contains("-kitAlertTest") }

    func postTest() {
        let today = Calendar.current.date(bySettingHour: 14, minute: 2, second: 0, of: .now) ?? .now
        post(AccountDevice(
            deviceId: "00000000-0000-4000-8000-0000000000d3", name: "MacBook Pro",
            addedAt: Int64(today.timeIntervalSince1970), current: false, addedWith: "kit"))
    }
    #endif
}
