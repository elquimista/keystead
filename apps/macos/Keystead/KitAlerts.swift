import AppKit
import os
@preconcurrency import UserNotifications

/// Tells the person when a device was added to their account with its Recovery Kit, with a
/// notification of macOS, also while Keystead is locked: every minute it asks the server
/// with this Mac's check token, which opens nothing else (see `lockedKitDevices`), and while
/// unlocked it hears at each sync. Each device is told about once on this Mac; while
/// the person is looking at the unlocked window, the notice there says it instead.
@MainActor
final class KitAlerts: NSObject, UNUserNotificationCenterDelegate {
    /// The devices this Mac has told about, by id, so each is told once. Not secret.
    private static let toldKey = "KitDevicesTold"
    private static let interval: Duration = .seconds(60)
    /// What each check found, for Console: counts and failures, nothing secret.
    private static let log = Logger(subsystem: Bundle.main.bundleIdentifier ?? "Keystead", category: "KitAlerts")

    private let model: AppModel
    private var task: Task<Void, Never>?

    init(model: AppModel) {
        self.model = model
        super.init()
        model.onKitDevices = { [weak self] devices in self?.tell(devices) }
        UNUserNotificationCenter.current().delegate = self
    }

    /// Shown while Keystead is the app in front too, as when its locked window is: macOS asks
    /// the app in front whether to show its own notifications, and shows nothing unless it
    /// says so. Keystead posts only when the person isn't looking at the unlocked window,
    /// whose notice says it.
    nonisolated func userNotificationCenter(
        _ center: UNUserNotificationCenter, willPresent notification: UNNotification
    ) async -> UNNotificationPresentationOptions {
        [.banner, .list, .sound]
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
        let answer = await Task.detached { () -> Result<[AccountDevice]?, Error> in
            Result { try lockedKitDevices(profilePath: path) }
        }.value
        switch answer {
        case .success(let devices?):
            Self.log.info("Locked check: \(devices.count, privacy: .public) device(s) added with the kit")
            tell(devices)
        case .success(nil):
            Self.log.info("Locked check: no check token yet, or the server doesn't know it")
        case .failure(let error):
            Self.log.error("Locked check failed: \(error.localizedDescription, privacy: .public)")
        }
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
        guard !new.isEmpty else { return }
        if NSApp.isActive && model.phase == .unlocked {
            Self.log.info("\(new.count, privacy: .public) new: the window's notice says it")
            return
        }
        Self.log.info("\(new.count, privacy: .public) new: posting")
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
            do {
                guard try await center.requestAuthorization(options: [.alert, .sound]) else {
                    Self.log.error("Notifications aren't allowed")
                    return
                }
                try await center.add(request)
            } catch {
                Self.log.error("Couldn't post: \(error.localizedDescription, privacy: .public)")
            }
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
            addedAt: Int64(today.timeIntervalSince1970), current: false, addedWith: "kit",
            passwordOnly: false))
    }
    #endif
}
