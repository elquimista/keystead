import Foundation

/// What this Mac keeps, in the app's Application Support folder inside its sandbox
/// container:
///
/// - `profile.json`: the shared profile format, written by the Rust client (server, pinned
///   owner keys, and the encrypted copy of folders and items).
/// - `device.json`: this Mac's device id, the handles of its two Secure Enclave keys, and
///   the account secret wrapped to one of them.
///
/// None of it is readable on its own. The handles work only in this Mac's Secure Enclave,
/// after Touch ID or the Mac password, and everything secret is encrypted to them.
struct DeviceStore {
    struct Device: Codable {
        var deviceId: String
        /// Handle of the key that unwraps the account secret with Touch ID or the Mac
        /// password; none while a Keystead password unlocks it instead.
        var agreementKey: Data?
        /// Handle of the key that signs in to the server.
        var signingKey: Data
        /// The account secret wrapped to `agreementKey`.
        var accountSecret: WrappedKey?
        /// The random secret that opens `signingKey`, wrapped to `agreementKey`; none for a
        /// sign-in key from before, which Touch ID or the Mac password opens.
        var signingSecret: WrappedKey?
        /// With a Keystead password (Settings › Security), the account secret wrapped to
        /// keys that Touch ID or that password opens, never the Mac password.
        var passwordUnlock: PasswordUnlock?
        /// While a change of the Recovery Kit started on this Mac waits (0.40.0 and later):
        /// the account's new secret, wrapped to `agreementKey` as `accountSecret` is. It
        /// takes the old one's place once the change is done.
        var newAccountSecret: WrappedKey?
    }

    /// The account secret, wrapped twice: to a key only Touch ID opens, if Touch ID was set
    /// up, and to one only the Keystead password opens.
    struct PasswordUnlock: Codable {
        var touchIDKey: Data?
        var touchIDSecret: WrappedKey?
        var passwordKey: Data
        var passwordSecret: WrappedKey
        /// The random secret that opens the sign-in key, wrapped to each key as well.
        var touchIDSigningSecret: WrappedKey?
        var passwordSigningSecret: WrappedKey?
        /// While a change of the Recovery Kit started on this Mac waits: the new secret,
        /// wrapped to each key as the account secret is.
        var newTouchIDSecret: WrappedKey?
        var newPasswordSecret: WrappedKey?
    }

    private let directory = URL.applicationSupportDirectory
        .appending(path: "Keystead", directoryHint: .isDirectory)
    var profileURL: URL { directory.appending(path: "profile.json") }
    private var deviceURL: URL { directory.appending(path: "device.json") }

    var isEnrolled: Bool {
        FileManager.default.fileExists(atPath: profileURL.path)
            && FileManager.default.fileExists(atPath: deviceURL.path)
    }

    func save(_ device: Device) throws {
        try FileManager.default.createDirectory(
            at: directory, withIntermediateDirectories: true,
            attributes: [.posixPermissions: 0o700])
        try JSONEncoder().encode(device).write(to: deviceURL, options: .atomic)
        try FileManager.default.setAttributes(
            [.posixPermissions: 0o600], ofItemAtPath: deviceURL.path)
    }

    func load() throws -> Device {
        try JSONDecoder().decode(Device.self, from: Data(contentsOf: deviceURL))
    }

    /// Forgets a device whose enrollment didn't finish.
    func removeDevice() {
        try? FileManager.default.removeItem(at: deviceURL)
    }

    /// Forgets the account on this Mac, for signing out: the profile and the device file.
    /// The Secure Enclave keys are gone with their handles; nothing else can use them.
    func forgetAccount() {
        try? FileManager.default.removeItem(at: profileURL)
        try? FileManager.default.removeItem(at: deviceURL)
    }
}
