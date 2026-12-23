import AppKit
import SwiftUI

extension View {
    /// Lets the window around this view follow its height smoothly, as AppKit's tabbed
    /// preference windows and sheets do, instead of jumping to it. The view keeps its own
    /// height at the top of the window while the window glides to fit it.
    ///
    /// SwiftUI otherwise sizes a window to its content's size, so a new tab, a sheet's next
    /// step or a shorter list resizes the window in a single frame.
    func windowFollowsHeight() -> some View {
        modifier(WindowFollowsHeight())
    }
}

private struct WindowFollowsHeight: ViewModifier {
    @State private var window: NSWindow?
    /// The view's own height: what the window should fit.
    @State private var height: CGFloat?
    /// The height the window has come to rest at. SwiftUI is told it's the ideal height,
    /// so windows that size themselves to their content (like the menu bar panel's) stay
    /// put while the window animates, rather than jumping ahead to the new height.
    @State private var settled: CGFloat?
    /// When the window turned up, if it was appearing then: changes while it's still
    /// appearing, like a sheet whose content was already loaded, apply at once rather than
    /// animate. None when this view came into a window already on screen, like a Settings
    /// tab chosen for the first time, which should glide as it does on later visits.
    @State private var appearedAt: ContinuousClock.Instant?
    /// Counts resizes, so only the last one to finish sets the resting height.
    @State private var generation = 0
    /// Whether the window went off screen since it was last fitted, like the menu bar panel
    /// closed and opened again: what changed meanwhile applies at once, as when it first
    /// appeared, rather than gliding from the height it had when it closed.
    @State private var hiddenSinceFit = false
    /// When the last animated resize started, so rapid typing doesn't stack overlapping
    /// CoreAnimation window resizes.
    @State private var lastAnimatedAt: ContinuousClock.Instant?

    func body(content: Content) -> some View {
        content
            .fixedSize(horizontal: false, vertical: true)
            .background {
                GeometryReader { proxy in
                    Color.clear.preference(key: NaturalHeight.self, value: proxy.size.height)
                }
            }
            .onPreferenceChange(NaturalHeight.self) { newHeight in
                height = newHeight
                fit()
            }
            // Any height is fine to SwiftUI, so the window's size is ours to animate.
            .frame(minHeight: 0, idealHeight: settled, maxHeight: .infinity, alignment: .top)
            .background(WindowReader { found, wasShowing in
                // SwiftUI keeps a tab's views while another tab shows and puts them back
                // in the same window: that's not the window appearing.
                guard window !== found else { return }
                window = found
                appearedAt = wasShowing ? nil : .now
                fit()
            })
            .onReceive(NotificationCenter.default.publisher(for: NSWindow.didChangeOcclusionStateNotification)) { note in
                guard let window, (note.object as? NSWindow) === window,
                    !window.occlusionState.contains(.visible)
                else { return }
                hiddenSinceFit = true
            }
    }

    /// Resizes the window so its content area is exactly the view's height, keeping its top
    /// edge (AppKit keeps a sheet centred on its window instead): animated once it's on
    /// screen, at once while it's appearing, shown again, or when motion is reduced.
    private func fit() {
        guard let window, let height, height > 0 else { return }
        generation += 1
        if hiddenSinceFit && window.isVisible {
            // Shown again: as when it first appeared, what follows at once applies at once
            // too, such as a second layout pass settling the height.
            hiddenSinceFit = false
            appearedAt = .now
        }
        let chrome = window.frame.height - window.contentLayoutRect.height
        let target = (height + chrome).rounded()
        guard abs(window.frame.height - target) >= 1 else {
            settled = height
            return
        }
        var frame = window.frame
        frame.origin.y = frame.maxY - target
        frame.size.height = target
        let now = ContinuousClock.now
        let appearing = appearedAt.map { now - $0 < .milliseconds(300) } ?? false
        let animate = window.isVisible && !appearing
            && !NSWorkspace.shared.accessibilityDisplayShouldReduceMotion
        guard animate else {
            window.setFrame(frame, display: true)
            settled = height
            return
        }
        let rapid = lastAnimatedAt.map { now - $0 < .milliseconds(90) } ?? false
        lastAnimatedAt = now
        if rapid {
            window.setFrame(frame, display: true)
            settled = height
            return
        }
        let resize = generation
        NSAnimationContext.runAnimationGroup { context in
            context.duration = 0.22
            context.timingFunction = CAMediaTimingFunction(name: .easeInEaseOut)
            window.animator().setFrame(frame, display: true)
        } completionHandler: {
            DispatchQueue.main.async {
                if generation == resize { settled = height }
            }
        }
    }
}

private struct NaturalHeight: PreferenceKey {
    static let defaultValue: CGFloat = 0
    static func reduce(value: inout CGFloat, nextValue: () -> CGFloat) {
        value = max(value, nextValue())
    }
}

/// Finds the window a view is in, and whether that window was already on screen when the
/// view came into it.
private struct WindowReader: NSViewRepresentable {
    let found: (NSWindow, Bool) -> Void

    func makeNSView(context: Context) -> ReaderView {
        ReaderView(found: found)
    }

    func updateNSView(_ view: ReaderView, context: Context) {
        view.found = found
    }

    final class ReaderView: NSView {
        var found: (NSWindow, Bool) -> Void

        init(found: @escaping (NSWindow, Bool) -> Void) {
            self.found = found
            super.init(frame: .zero)
        }

        @available(*, unavailable)
        required init?(coder: NSCoder) {
            nil
        }

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            guard let window else { return }
            // Asked now: by the time the callback runs, a window being opened is showing.
            let wasShowing = window.isVisible
            // Not during the layout that put this view in the window.
            DispatchQueue.main.async { [found] in found(window, wasShowing) }
        }
    }
}
