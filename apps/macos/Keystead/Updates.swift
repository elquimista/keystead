import AppKit
import Observation
import Sparkle

/// Updates, with Sparkle: whether a newer Keystead is out, from the latest release's signed
/// feed (`updates-macos.xml`), once a day on its own (unless turned off in Settings) or when
/// asked from the app menu or Settings. Install… opens Sparkle's window, with what changed;
/// Sparkle downloads the update, installs it only if it's signed with the release key and
/// by the same team as this app, and relaunches. Keystead lives in the menu bar, so an
/// update found on its own shows as a notice in the menu bar panel and the main window
/// rather than a window over whatever you're doing (Sparkle's gentle reminders). Settings
/// can have Sparkle download and install updates on its own too, when Keystead quits.
@MainActor
@Observable
final class Updates: NSObject, SPUUpdaterDelegate, SPUStandardUserDriverDelegate {
    /// Before Sparkle (0.51.1 and earlier): whether to check once a day on its own. Read once,
    /// for Sparkle's own setting, then forgotten.
    private static let oldAutomaticKey = "CheckForUpdates"
    /// The version a check found that isn't installed yet, kept across launches.
    private static let foundKey = "UpdatesFoundVersion"
    private static let dismissedKey = "UpdatesDismissed"

    /// This app's version, as GitHub's releases number them.
    static let current = Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "0"

    /// The newer version a check found, until it's installed.
    private(set) var available: String?
    /// Whether a check can start now: not while one is under way, or with no feed (Debug
    /// builds, unless pointed at one).
    private(set) var canCheck = false
    private(set) var isChecking = false
    private(set) var lastChecked: Date?
    /// Why the last check failed, as a sentence, until one succeeds.
    private(set) var failure: String?
    /// The version whose notice was closed: it stays closed until a newer one is out.
    private var dismissed: String?
    /// Sparkle's own settings, mirrored for SwiftUI.
    private(set) var checksAutomatically = true
    private(set) var installsAutomatically = false

    @ObservationIgnored private var controller: SPUStandardUpdaterController?
    @ObservationIgnored private var observations: [NSKeyValueObservation] = []

    override init() {
        super.init()
        let defaults = UserDefaults.standard
        dismissed = defaults.string(forKey: Self.dismissedKey)
        if let found = defaults.string(forKey: Self.foundKey), Self.isNewer(found) {
            available = found
        } else {
            defaults.removeObject(forKey: Self.foundKey)
        }
    }

    /// Whether the main window and the menu bar panel mention it.
    var showsNotice: Bool {
        guard let available else { return false }
        return available != dismissed
    }

    /// Starts Sparkle, which checks a little after launch and then once a day, if that's on.
    func start() {
        guard controller == nil, Self.feed != nil else { return }
        let controller = SPUStandardUpdaterController(
            startingUpdater: false, updaterDelegate: self, userDriverDelegate: self)
        self.controller = controller
        let updater = controller.updater
        // Turned off before Sparkle: stays off.
        let defaults = UserDefaults.standard
        if defaults.object(forKey: Self.oldAutomaticKey) as? Bool == false {
            updater.automaticallyChecksForUpdates = false
        }
        defaults.removeObject(forKey: Self.oldAutomaticKey)
        observations = [
            updater.observe(\.canCheckForUpdates, options: [.initial, .new]) { [weak self] updater, _ in
                MainActor.assumeIsolated { self?.canCheck = updater.canCheckForUpdates }
            },
            updater.observe(\.sessionInProgress, options: [.initial, .new]) { [weak self] updater, _ in
                MainActor.assumeIsolated { self?.isChecking = updater.sessionInProgress }
            },
        ]
        controller.startUpdater()
        readSettings()
        #if DEBUG
        if Self.testsInstall {
            updater.automaticallyDownloadsUpdates = true
            updater.checkForUpdatesInBackground()
        }
        #endif
    }

    #if DEBUG
    /// `-updateTestInstall`, with `-updateFeed`: checks at once, downloads what it finds without
    /// asking, and quits to install it, as an update set to install automatically is: for
    /// trying an update end to end without clicking through Sparkle's window.
    private static var testsInstall: Bool { CommandLine.arguments.contains("-updateTestInstall") }
    #endif

    /// The feed to read: the release's, or in a Debug build only the one `-updateFeed` names,
    /// for trying updates with a test server.
    private static var feed: String? {
        #if DEBUG
        let arguments = CommandLine.arguments
        guard let index = arguments.firstIndex(of: "-updateFeed"), arguments.indices.contains(index + 1)
        else { return nil }
        return arguments[index + 1]
        #else
        return Bundle.main.object(forInfoDictionaryKey: "SUFeedURL") as? String
        #endif
    }

    /// From the app menu, Settings, or a notice's Install…: Sparkle's window, with what it
    /// finds, or the update a check found already and what changed in it.
    func checkForUpdates() {
        NSApp.activate()
        controller?.checkForUpdates(nil)
    }

    func setChecksAutomatically(_ on: Bool) {
        controller?.updater.automaticallyChecksForUpdates = on
        readSettings()
    }

    func setInstallsAutomatically(_ on: Bool) {
        controller?.updater.automaticallyDownloadsUpdates = on
        readSettings()
    }

    private func readSettings() {
        guard let updater = controller?.updater else { return }
        checksAutomatically = updater.automaticallyChecksForUpdates
        installsAutomatically = updater.automaticallyDownloadsUpdates
        lastChecked = updater.lastUpdateCheckDate
    }

    /// Closes the notice until a newer version than this one is out.
    func dismiss() {
        guard let available else { return }
        dismissed = available
        UserDefaults.standard.set(available, forKey: Self.dismissedKey)
    }

    private func found(_ version: String?) {
        available = version
        if let version {
            UserDefaults.standard.set(version, forKey: Self.foundKey)
        } else {
            UserDefaults.standard.removeObject(forKey: Self.foundKey)
        }
    }

    // MARK: SPUUpdaterDelegate

    func feedURLString(for updater: SPUUpdater) -> String? {
        Self.feed
    }

    func updater(_ updater: SPUUpdater, didFindValidUpdate item: SUAppcastItem) {
        failure = nil
        found(item.displayVersionString)
    }

    func updaterDidNotFindUpdate(_ updater: SPUUpdater) {
        failure = nil
        found(nil)
    }

    func updater(
        _ updater: SPUUpdater, didFinishUpdateCycleFor updateCheck: SPUUpdateCheck, error: (any Error)?
    ) {
        readSettings()
        // "No update" comes as an error too; it's not a failure.
        if let error = error as NSError?, error.domain == SUSparkleErrorDomain,
            ![SUError.noUpdateError, .installationCanceledError, .installationAuthorizeLaterError]
                .map({ Int($0.rawValue) }).contains(error.code)
        {
            failure = Self.sentence(error)
        }
    }

    func updater(
        _ updater: SPUUpdater, willInstallUpdateOnQuit item: SUAppcastItem,
        immediateInstallationBlock immediateInstallHandler: @escaping () -> Void
    ) -> Bool {
        #if DEBUG
        if Self.testsInstall {
            print("update test: downloaded \(item.displayVersionString) (\(item.versionString)); quitting to install it")
            NSApp.terminate(nil)
            return true
        }
        #endif
        return false
    }

    func updater(_ updater: SPUUpdater, didAbortWithError error: any Error) {
        #if DEBUG
        if Self.testsInstall { print("update test: stopped: \(error)") }
        #endif
    }

    /// Skip This Version closes the notice too, until a newer one is out; Later leaves it.
    func updater(
        _ updater: SPUUpdater, userDidMake choice: SPUUserUpdateChoice, forUpdate updateItem: SUAppcastItem,
        state: SPUUserUpdateState
    ) {
        if choice == .skip {
            dismiss()
        }
    }

    // MARK: SPUStandardUserDriverDelegate

    var supportsGentleScheduledUpdateReminders: Bool { true }

    /// Sparkle's window only when Keystead is in front; otherwise the notices say so.
    func standardUserDriverShouldHandleShowingScheduledUpdate(
        _ update: SUAppcastItem, andInImmediateFocus immediateFocus: Bool
    ) -> Bool {
        immediateFocus
    }

    func standardUserDriverWillHandleShowingUpdate(
        _ handleShowingUpdate: Bool, forUpdate update: SUAppcastItem, state: SPUUserUpdateState
    ) {
        found(update.displayVersionString)
    }

    /// "The update is improperly signed…" as it is; Sparkle's own words end in a full stop.
    private static func sentence(_ error: Error) -> String {
        let reason = (error as NSError).localizedDescription
        return reason.hasSuffix(".") ? reason : reason + "."
    }

    /// Whether `version` is newer than this app's, comparing the numbers ("0.13.10" is newer
    /// than "0.13.9").
    private static func isNewer(_ version: String) -> Bool {
        version.compare(current, options: .numeric) == .orderedDescending
    }

    #if DEBUG
    enum DemoState {
        case available, upToDate, failed, checking, unchecked
    }

    /// Demo snapshots: what a check might have found, without asking GitHub.
    func showDemo(_ state: DemoState = .available) {
        available = state == .available ? "0.14.0" : nil
        failure = state == .failed ? "An error occurred in retrieving update information. Please try again later." : nil
        isChecking = state == .checking
        canCheck = state != .checking
        dismissed = nil
        lastChecked = state == .unchecked ? nil : .now.addingTimeInterval(-5 * 60)
    }
    #endif
}
