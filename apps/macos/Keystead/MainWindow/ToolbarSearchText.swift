import AppKit
import SwiftUI

/// Edit › Find (⌘F), as in Reminders: the keyboard focus goes to the main window's toolbar
/// search field, whichever list's it is. SwiftUI's own way, `searchFocused`, needs macOS 15.
enum ToolbarSearch {
    @MainActor
    static func begin() {
        // The main window, even with Settings in front; not under a sheet.
        let windows = [NSApp.keyWindow, NSApp.mainWindow].compactMap { $0 }
            + NSApp.orderedWindows.filter(\.isVisible)
        guard let window = windows.first(where: { searchItem(in: $0) != nil }),
              window.attachedSheet == nil, let item = searchItem(in: window)
        else { return }
        window.makeKeyAndOrderFront(nil)
        item.beginSearchInteraction()
        // Pressed again in the field: what's there is selected, to type over.
        item.searchField.currentEditor()?.selectAll(nil)
    }

    @MainActor
    static func searchItem(in window: NSWindow) -> NSSearchToolbarItem? {
        window.toolbar?.items.lazy.compactMap { $0 as? NSSearchToolbarItem }.first
    }
}

/// Lines the toolbar search field's text up with its magnifier and the middle of the field.
/// AppKit draws a toolbar search field's text a point low, placeholder and all, in any app,
/// and SwiftUI's search field has no setting for it; its text is drawn by a layer of its
/// own, out of reach of the cell. So the placeholder, what's typed while the field is
/// edited, and what's left in it after are each drawn a point higher, with a baseline
/// offset. Put behind the main window's content; it watches that window's toolbar.
struct RaisesToolbarSearchText: NSViewRepresentable {
    func makeNSView(context: Context) -> Watcher {
        Watcher()
    }

    func updateNSView(_ watcher: Watcher, context: Context) {
        watcher.raiseFields()
    }

    final class Watcher: NSView {
        /// How far up: the capitals' middle then sits level with the magnifier's.
        static let points: CGFloat = 1
        private var observers: [NSObjectProtocol] = []
        /// Each toolbar field's watch on its placeholder and text, which SwiftUI sets again as
        /// it updates: raised again at once, before it's drawn.
        private var watching: [ObjectIdentifier: [NSKeyValueObservation]] = [:]

        deinit {
            observers.forEach(NotificationCenter.default.removeObserver)
        }

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            observers.forEach(NotificationCenter.default.removeObserver)
            observers = []
            guard let window else { return }
            let center = NotificationCenter.default
            // SwiftUI makes a new field as the list shown changes: looked for after each
            // event, only in the title bar's few views.
            observers.append(center.addObserver(
                forName: NSWindow.didUpdateNotification, object: window, queue: .main
            ) { [weak self] _ in
                MainActor.assumeIsolated { self?.raiseFields() }
            })
            // A list with search of its own brings a new search item: raised before it shows.
            observers.append(center.addObserver(
                forName: NSToolbar.willAddItemNotification, object: nil, queue: .main
            ) { [weak self] note in
                MainActor.assumeIsolated {
                    guard let self, let toolbar = note.object as? NSToolbar,
                          toolbar === self.window?.toolbar,
                          let field = (note.userInfo?["item"] as? NSSearchToolbarItem)?.searchField
                    else { return }
                    self.raisePlaceholder(of: field)
                    self.raiseText(of: field)
                    self.watch(field)
                }
            })
            // What's typed, as it's typed.
            for name in [NSControl.textDidBeginEditingNotification, NSControl.textDidChangeNotification] {
                observers.append(center.addObserver(forName: name, object: nil, queue: .main) {
                    [weak self] note in
                    MainActor.assumeIsolated {
                        guard let self, let field = note.object as? NSSearchField,
                              self.inToolbar(field),
                              let editor = note.userInfo?["NSFieldEditor"] as? NSTextView
                        else { return }
                        Self.raise(editor)
                    }
                })
            }
            // What's left in it once typing's done.
            observers.append(center.addObserver(
                forName: NSControl.textDidEndEditingNotification, object: nil, queue: .main
            ) { [weak self] note in
                MainActor.assumeIsolated {
                    guard let self, let field = note.object as? NSSearchField, self.inToolbar(field)
                    else { return }
                    self.raiseText(of: field)
                }
            })
            raiseFields()
        }

        /// The toolbar's search fields: in the title bar, not in the window's content, where
        /// sheets' and forms' fields are centred already.
        private func toolbarFields() -> [NSSearchField] {
            guard let titlebar = window?.standardWindowButton(.closeButton)?.superview else { return [] }
            func fields(in view: NSView) -> [NSSearchField] {
                ((view as? NSSearchField).map { [$0] } ?? []) + view.subviews.flatMap(fields)
            }
            return fields(in: titlebar)
        }

        private func inToolbar(_ field: NSSearchField) -> Bool {
            toolbarFields().contains { $0 === field }
        }

        func raiseFields() {
            let fields = toolbarFields()
            for field in fields {
                raisePlaceholder(of: field)
                raiseText(of: field)
                watch(field)
            }
            // Fields that are gone.
            let present = Set(fields.map(ObjectIdentifier.init))
            watching = watching.filter { present.contains($0.key) }
        }

        private func watch(_ field: NSSearchField) {
            let id = ObjectIdentifier(field)
            guard watching[id] == nil else { return }
            watching[id] = [
                field.observe(\.placeholderString) { [weak self] field, _ in
                    MainActor.assumeIsolated { self?.raisePlaceholder(of: field) }
                },
                field.observe(\.placeholderAttributedString) { [weak self] field, _ in
                    MainActor.assumeIsolated { self?.raisePlaceholder(of: field) }
                },
                field.observe(\.stringValue) { [weak self] field, _ in
                    MainActor.assumeIsolated { self?.raiseText(of: field) }
                },
            ]
        }

        private func raisePlaceholder(of field: NSSearchField) {
            guard !Self.isRaised(field.placeholderAttributedString),
                  let prompt = field.placeholderAttributedString?.string ?? field.placeholderString,
                  !prompt.isEmpty
            else { return }
            field.placeholderAttributedString = NSAttributedString(string: prompt, attributes: [
                .font: field.font ?? .systemFont(ofSize: NSFont.systemFontSize),
                .foregroundColor: NSColor.placeholderTextColor,
                .baselineOffset: Self.points,
            ])
        }

        /// What's left in the field once it's no longer being typed in.
        private func raiseText(of field: NSSearchField) {
            guard field.currentEditor() == nil, !field.stringValue.isEmpty,
                  !Self.isRaised(field.attributedStringValue)
            else { return }
            field.attributedStringValue = NSAttributedString(string: field.stringValue, attributes: [
                .font: field.font ?? .systemFont(ofSize: NSFont.systemFontSize),
                .foregroundColor: field.textColor ?? .controlTextColor,
                .baselineOffset: Self.points,
            ])
        }

        private static func raise(_ editor: NSTextView) {
            editor.typingAttributes[.baselineOffset] = points
            if let storage = editor.textStorage, storage.length > 0 {
                storage.addAttribute(
                    .baselineOffset, value: points, range: NSRange(location: 0, length: storage.length))
            }
        }

        private static func isRaised(_ text: NSAttributedString?) -> Bool {
            guard let text, text.length > 0 else { return false }
            return text.attribute(.baselineOffset, at: 0, effectiveRange: nil) != nil
        }
    }
}
