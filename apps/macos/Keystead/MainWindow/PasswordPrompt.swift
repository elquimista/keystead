import AppKit

/// Asks for the Keystead password in a dialog, for what needs this Mac's approval while the
/// window has no field for it, such as exporting or Quick Search unlocking.
@MainActor
enum PasswordPrompt {
    /// The password typed, or nil if cancelled.
    static func ask(reason: String) -> String? {
        let alert = NSAlert()
        alert.messageText = "Enter Your \(appName) Password"
        alert.informativeText = "\(appName) needs it to \(reason)."
        alert.icon = NSApp.applicationIconImage
        alert.addButton(withTitle: "OK")
        alert.addButton(withTitle: "Cancel")
        let field = NSSecureTextField(frame: NSRect(x: 0, y: 0, width: 240, height: 22))
        field.placeholderString = "\(appName) password"
        alert.accessoryView = field
        alert.window.initialFirstResponder = field
        NSApp.activate()
        guard alert.runModal() == .alertFirstButtonReturn else { return nil }
        let password = field.stringValue
        field.stringValue = ""
        return password.isEmpty ? nil : password
    }
}
