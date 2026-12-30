import CryptoKit
import Foundation
import LocalAuthentication
import OSLog
import Security

enum DeviceKeyError: Error {
    case accessControlUnavailable
    case authenticationFailed
}

/// A key that works only on this Mac while it's unlocked, and only after `flags`.
private func accessControl(_ flags: SecAccessControlCreateFlags) throws -> SecAccessControl {
    var error: Unmanaged<CFError>?
    guard
        let accessControl = SecAccessControlCreateWithFlags(
            kCFAllocatorDefault,
            kSecAttrAccessibleWhenUnlockedThisDeviceOnly,
            flags.union(.privateKeyUsage),
            &error)
    else {
        if let error { throw error.takeRetainedValue() }
        throw DeviceKeyError.accessControlUnavailable
    }
    return accessControl
}

/// Every use of a device key needs Touch ID or the Mac's login password.
private func userPresenceAccessControl() throws -> SecAccessControl {
    try accessControl(.userPresence)
}

/// The Secure Enclave key that unwraps the account secret. The private key never leaves
/// the chip.
struct SecureEnclaveDeviceKey {
    let privateKey: SecureEnclave.P256.KeyAgreement.PrivateKey

    var publicKey: P256.KeyAgreement.PublicKey { privateKey.publicKey }

    /// An encrypted handle that only this Mac's Secure Enclave can use.
    var dataRepresentation: Data { privateKey.dataRepresentation }

    static func create() throws -> SecureEnclaveDeviceKey {
        let key = try SecureEnclave.P256.KeyAgreement.PrivateKey(
            compactRepresentable: false, accessControl: userPresenceAccessControl())
        return SecureEnclaveDeviceKey(privateKey: key)
    }

    /// A key only Touch ID opens, with any finger enrolled now or later: not the Mac
    /// password, which remote-access apps can type for you. Nil if Touch ID isn't set up on
    /// this Mac now, as with a Touch ID keyboard that isn't paired.
    static func createForTouchID() -> SecureEnclaveDeviceKey? {
        guard
            let control = try? accessControl(.biometryAny),
            let key = try? SecureEnclave.P256.KeyAgreement.PrivateKey(
                compactRepresentable: false, accessControl: control)
        else { return nil }
        return SecureEnclaveDeviceKey(privateKey: key)
    }

    /// A key only a Keystead password opens: Apple's application password, which the
    /// Secure Enclave itself checks. Neither Touch ID nor the Mac password opens it.
    static func create(password: String) throws -> SecureEnclaveDeviceKey {
        guard DeviceAuthentication.canBePassword(password) else {
            throw AppError("That password is too long for macOS to check. Use up to "
                + "\(DeviceAuthentication.longestPassword) characters; accented ones and emoji count "
                + "as more than one.")
        }
        let key = try SecureEnclave.P256.KeyAgreement.PrivateKey(
            compactRepresentable: false, accessControl: accessControl(.applicationPassword),
            authenticationContext: DeviceAuthentication.context(password: password))
        return SecureEnclaveDeviceKey(privateKey: key)
    }

    /// The public half of a key, from its handle, asking nothing: only the private half
    /// needs Touch ID or a password.
    static func publicKey(of handle: Data) throws -> P256.KeyAgreement.PublicKey {
        let quiet = LAContext()
        quiet.interactionNotAllowed = true
        return try SecureEnclave.P256.KeyAgreement.PrivateKey(
            dataRepresentation: handle, authenticationContext: quiet
        ).publicKey
    }

    /// Restores the key from its handle. Pass an already authenticated `context` so that
    /// using the key doesn't prompt a second time.
    static func restore(from handle: Data, context: LAContext) throws -> SecureEnclaveDeviceKey {
        let key = try SecureEnclave.P256.KeyAgreement.PrivateKey(
            dataRepresentation: handle, authenticationContext: context)
        return SecureEnclaveDeviceKey(privateKey: key)
    }
}

/// The Secure Enclave key this Mac signs in to the server with.
struct SecureEnclaveSigningKey {
    let privateKey: SecureEnclave.P256.Signing.PrivateKey

    var dataRepresentation: Data { privateKey.dataRepresentation }

    static func create() throws -> SecureEnclaveSigningKey {
        let key = try SecureEnclave.P256.Signing.PrivateKey(
            compactRepresentable: false, accessControl: userPresenceAccessControl())
        return SecureEnclaveSigningKey(privateKey: key)
    }

    /// A sign-in key only `credential` opens: a random secret kept wrapped next to the
    /// account secret, so whatever unlocks Keystead opens this key too, and macOS never asks
    /// for the Mac password to sign in.
    static func create(credential: Data) throws -> SecureEnclaveSigningKey {
        let key = try SecureEnclave.P256.Signing.PrivateKey(
            compactRepresentable: false, accessControl: accessControl(.applicationPassword),
            authenticationContext: DeviceAuthentication.context(credential: credential))
        return SecureEnclaveSigningKey(privateKey: key)
    }

    static func restore(from handle: Data, context: LAContext) throws -> SecureEnclaveSigningKey {
        let key = try SecureEnclave.P256.Signing.PrivateKey(
            dataRepresentation: handle, authenticationContext: context)
        return SecureEnclaveSigningKey(privateKey: key)
    }
}

/// Hands the signing key to the Rust client, which signs in with it. The format matches
/// the `ecdsa-p256-sha256` device key scheme in docs/format.md.
final class SecureEnclaveSigner: DeviceSigner, @unchecked Sendable {
    /// What lets the key sign.
    private enum Access {
        /// Nothing: a key used only for its public half.
        case none
        /// The approval the key was restored with.
        case approval(LAContext)
        /// The random secret that opens a key made with one. macOS forgets a secret about
        /// five minutes after it's handed over, so it's kept here, as long as Keystead is
        /// unlocked, and handed over again for each signature.
        case secret(SymmetricKey)
    }

    private var key: SecureEnclaveSigningKey
    private var access: Access
    private let state = NSLock()
    private var neededApproval = false

    /// A key used only for its public half.
    init(key: SecureEnclaveSigningKey) {
        self.key = key
        access = .none
    }

    /// A key restored with an approval just given, `context`.
    init(key: SecureEnclaveSigningKey, context: LAContext) {
        self.key = key
        access = .approval(context)
    }

    /// A key that `secret` opens: it signs without asking, for as long as this is kept.
    init(key: SecureEnclaveSigningKey, secret: SymmetricKey) {
        self.key = key
        access = .secret(secret)
    }

    /// From now on, a signature that needs Touch ID or the Mac password again fails at once
    /// instead of macOS asking out of the blue (see `neededYou`). macOS checks this on every
    /// use of the key. A key with a secret never asks.
    func stopAsking() {
        if case .approval(let context) = state.withLock({ access }) {
            context.interactionNotAllowed = true
        }
    }

    /// Takes the key as an approval just given opens it, in place of the approval from
    /// unlocking, which stopped signing minutes after it (see `stopAsking`).
    func approveAgain(as approved: SecureEnclaveSigner) {
        let (key, access) = approved.state.withLock { (approved.key, approved.access) }
        state.withLock {
            self.key = key
            self.access = access
            neededApproval = false
        }
    }

    /// Whether a signature failed because macOS would have had to ask.
    var neededYou: Bool {
        state.withLock { neededApproval }
    }

    func publicKey() -> Data {
        state.withLock { key }.privateKey.publicKey.x963Representation
    }

    func sign(message: Data) throws -> Data {
        let (key, access) = state.withLock { (self.key, self.access) }
        do {
            guard case .secret(let secret) = access else {
                return try key.privateKey.signature(for: message).rawRepresentation
            }
            return try DeviceAuthentication.open(secret: secret) { context in
                try SecureEnclaveSigningKey.restore(from: key.dataRepresentation, context: context)
                    .privateKey.signature(for: message).rawRepresentation
            }
        } catch let error as LAError where error.code == .notInteractive {
            state.withLock { neededApproval = true }
            throw CoreError.Failed(message: "this Mac's key needs Touch ID or your Mac password")
        }
    }
}

enum DeviceAuthentication {
    /// A context that opens a key made with `SecureEnclaveDeviceKey.create(password:)`, if
    /// `password` is the one it was made with. It never asks: a key it can't open fails.
    static func context(password: String) -> LAContext {
        context(credential: Data(password.utf8))
    }

    /// The same, for a key made with a random secret rather than a password.
    static func context(credential: Data) -> LAContext {
        let context = LAContext()
        context.interactionNotAllowed = true
        _ = context.setCredential(credential, type: .applicationPassword)
        return context
    }

    /// The longest application password macOS takes, in bytes: a longer one is ignored, and
    /// using a key then fails as if none had been given.
    static let longestPassword = 128

    /// Whether a key can have been made with `password`.
    static func canBePassword(_ password: String) -> Bool {
        (1...longestPassword).contains(password.utf8.count)
    }

    /// What `open` gets from a key made with a Keystead password, using a context that holds
    /// `password`; nil if that isn't the key's password.
    ///
    /// macOS can lose the context on its way to the Secure Enclave, with an error of its own
    /// ("LAContext.externalizedContext failed") that says nothing about the password. So any
    /// failure but a wrong password is tried once more with a fresh context, and if it stays,
    /// this Mac is asked how it turns down a password known to be wrong.
    static func open<T>(password: String, _ open: (LAContext) throws -> T) throws -> T? {
        guard canBePassword(password) else { return nil }
        do {
            return try open(context(password: password))
        } catch where isWrongPassword(error) {
            return nil
        } catch where isFromMacOS(error) {
            note(error, "Checking a password failed, trying again")
        }
        do {
            return try open(context(password: password))
        } catch where isWrongPassword(error) || isAnswerToWrongPassword(error) {
            return nil
        } catch where isFromMacOS(error) {
            note(error, "Checking a password failed again")
            throw AppError("macOS couldn't check your \(appName) password. Try again, and if it still "
                + "can't, restart this Mac.")
        }
    }

    /// What `open` gets from a key made with `secret`, using a fresh context that holds it;
    /// with another one if macOS loses the first (see `open(password:)`).
    static func open<T>(secret: SymmetricKey, _ open: (LAContext) throws -> T) throws -> T {
        let credential = secret.withUnsafeBytes { Data($0) }
        do {
            return try open(context(credential: credential))
        } catch where isFromMacOS(error) {
            note(error, "Using the sign-in key failed, trying again")
            return try open(context(credential: credential))
        }
    }

    /// Whether `error` is the Secure Enclave turning down a Keystead password.
    private static func isWrongPassword(_ error: Error) -> Bool {
        let error = error as NSError
        return error.domain == "CryptoTokenKit" && (error.code == -3 || error.code == -5)
    }

    /// Whether `error` comes from macOS using a key, rather than from what the key opens.
    private static func isFromMacOS(_ error: Error) -> Bool {
        ["CryptoTokenKit", LAErrorDomain].contains((error as NSError).domain)
    }

    /// Whether this Mac gives the same `error` for a password known to be wrong: that of a
    /// key made for this and then forgotten, which its right password does open.
    private static func isAnswerToWrongPassword(_ error: Error) -> Bool {
        guard isFromMacOS(error), let key = try? SecureEnclaveDeviceKey.create(password: "right") else {
            return false
        }
        let peer = P256.KeyAgreement.PrivateKey().publicKey
        let use = { (password: String) in
            _ = try SecureEnclaveDeviceKey.restore(
                from: key.dataRepresentation, context: context(password: password)
            ).privateKey.sharedSecretFromKeyAgreement(with: peer)
        }
        do {
            try use("right")
        } catch {
            return false
        }
        do {
            try use("wrong")
            return false
        } catch let answer {
            let (answer, error) = (answer as NSError, error as NSError)
            return answer.domain == error.domain && answer.code == error.code
        }
    }

    /// Notes which error macOS gave in the system log. It holds nothing secret.
    private static func note(_ error: Error, _ what: String) {
        let error = error as NSError
        Logger(subsystem: "io.github.elquimista.Keystead", category: "unlock")
            .error("\(what, privacy: .public): \(error.domain, privacy: .public) \(error.code)")
    }

    /// Whether Touch ID can be asked for now. Not over most remote connections, or with a
    /// Touch ID keyboard that isn't paired.
    static var touchIDAvailable: Bool {
        LAContext().canEvaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, error: nil)
    }

    /// Asks for Touch ID only, offering the Keystead password instead: choosing that throws
    /// `LAError.userFallback`. The context it returns also lets this Mac's sign-in key sign
    /// right after, as Touch ID satisfies it.
    @MainActor
    static func authenticateWithTouchID(reason: String) async throws -> LAContext {
        let context = LAContext()
        context.localizedFallbackTitle = "Use Keystead Password"
        try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<Void, Error>) in
            context.evaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, localizedReason: reason) {
                success, error in
                if success {
                    continuation.resume()
                } else {
                    continuation.resume(throwing: error ?? DeviceKeyError.authenticationFailed)
                }
            }
        }
        context.localizedReason = "sign in to your team's server again"
        return context
    }

    /// Asks for Touch ID, or the Mac password as a fallback, and returns the
    /// authenticated context. Its approval covers using both keys right after, but not for
    /// as long as Keystead stays unlocked: macOS would ask again for a use minutes later,
    /// which is why sessions are renewed without the key, and why Keystead locks instead
    /// once unlocked (`SecureEnclaveSigner.stopAsking`).
    @MainActor
    static func authenticate(reason: String) async throws -> LAContext {
        let context = LAContext()
        try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<Void, Error>) in
            context.evaluatePolicy(.deviceOwnerAuthentication, localizedReason: reason) {
                success, error in
                if success {
                    continuation.resume()
                } else {
                    continuation.resume(throwing: error ?? DeviceKeyError.authenticationFailed)
                }
            }
        }
        // macOS may ask again before a later use of a key: signing in afresh when the
        // server has forgotten the session (as after a restart), 24 hours after the last
        // sign-in, or each time with a server too old to renew sessions. Say why instead
        // of "needs to authenticate to continue".
        context.localizedReason = "sign in to your team's server again"
        return context
    }
}
