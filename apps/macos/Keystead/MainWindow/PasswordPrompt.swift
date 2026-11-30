import AppKit

/// Asks for the Keystead password in a dialog, for what needs this Mac's approval while the
/// window has no field for it, such as exporting or Quick Search unlocking. Like macOS's
/// own password prompts, a wrong password shakes the dialog and clears the field, and the
/// dialog stays up until the password is right or it's cancelled.
@MainActor
enum PasswordPrompt {
    /// Whether a password `check` accepted was given; false if cancelled.
    static func ask(reason: String, check: @escaping (String) -> Bool) -> Bool {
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
        let checker = Checker(field: field, window: alert.window, check: check)
        alert.buttons[0].target = checker
        alert.buttons[0].action = #selector(Checker.confirm)
        NSApp.activate()
        let response = withExtendedLifetime(checker) { alert.runModal() }
        field.stringValue = ""
        return response == .alertFirstButtonReturn
    }

    private final class Checker: NSObject {
        let field: NSSecureTextField
        weak var window: NSWindow?
        let check: (String) -> Bool

        init(field: NSSecureTextField, window: NSWindow, check: @escaping (String) -> Bool) {
            self.field = field
            self.window = window
            self.check = check
        }

        @MainActor @objc func confirm() {
            guard !field.stringValue.isEmpty else { return }
            if check(field.stringValue) {
                NSApp.stopModal(withCode: .alertFirstButtonReturn)
                return
            }
            field.stringValue = ""
            window?.makeFirstResponder(field)
            window?.shake()
            NSAccessibility.post(
                element: field, notification: .announcementRequested,
                userInfo: [.announcement: "Wrong password", .priority: NSAccessibilityPriorityLevel.high.rawValue])
        }
    }
}

extension NSWindow {
    /// The side-to-side shake macOS gives a window for a wrong password.
    func shake() {
        let origin = frame.origin
        let path = CGMutablePath()
        path.move(to: origin)
        for _ in 0..<3 {
            path.addLine(to: CGPoint(x: origin.x - 8, y: origin.y))
            path.addLine(to: CGPoint(x: origin.x + 8, y: origin.y))
        }
        path.addLine(to: origin)
        let animation = CAKeyframeAnimation()
        animation.path = path
        animation.duration = 0.4
        animations = ["frameOrigin": animation]
        animator().setFrameOrigin(origin)
    }
}
