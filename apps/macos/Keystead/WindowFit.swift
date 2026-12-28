import AppKit
import SwiftUI

extension View {
    /// Lets the window around this view follow its height smoothly, as AppKit's tabbed
    /// preference windows and sheets do, instead of jumping to it. The view keeps its own
    /// height at the top of the window while the window glides to fit it.
    ///
    /// SwiftUI otherwise sizes a window to its content's size, so a new tab, a sheet's next
    /// step or a shorter list resizes the window in a single frame.
    ///
    /// `screenShare` is the most of its screen's height the window may take, for the menu bar
    /// panel's: SwiftUI cuts it off past a third whenever it resizes it.
    func windowFollowsHeight(screenShare: CGFloat? = nil) -> some View {
        modifier(WindowFollowsHeight(screenShare: screenShare))
    }

    /// Keeps a window's content to the height the window can have, for sheets and the menu
    /// bar panel with something that scrolls in them: that gives way, so what's under it stays
    /// in view. Goes on the whole content, inside `windowFollowsHeight()`.
    func keepsToWindowHeight() -> some View {
        modifier(KeepsToWindowHeight())
    }

    /// The height this asks for, up to a limit, and less where there's less room: for what
    /// scrolls in a sheet. Where it has to scroll, it ends in a line, `margin` above its
    /// bottom edge.
    func scrolls(past height: CGFloat, margin: CGFloat) -> some View {
        AtMostHeight(limit: height, margin: margin) {
            self
            Rectangle().fill(.separator)
        }
    }
}

extension EnvironmentValues {
    /// The most a window can have for its height: macOS keeps a sheet within the window it's
    /// on, and SwiftUI the menu bar panel to a share of its screen. None for others.
    @Entry fileprivate var windowHeightLimit: CGFloat?
}

private struct KeepsToWindowHeight: ViewModifier {
    @Environment(\.windowHeightLimit) private var limit

    func body(content: Content) -> some View {
        AtMostHeight(limit: limit ?? .infinity) { content }
    }
}

/// Gives its first view the height it asks for, up to a limit and to the room there is. A
/// second one is a line under it, there only when it gets less than it asks for.
private struct AtMostHeight: Layout {
    let limit: CGFloat
    /// Left empty under the line.
    var margin: CGFloat = 0

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        guard let view = subviews.first else { return .zero }
        let ideal = view.sizeThatFits(ProposedViewSize(width: proposal.width, height: nil))
        let most = min(limit, proposal.height ?? .infinity)
        guard ideal.height > most else { return ideal }
        let short = view.sizeThatFits(ProposedViewSize(width: proposal.width, height: max(most - margin, 0)))
        return CGSize(width: short.width, height: short.height + margin)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        guard let view = subviews.first else { return }
        let ideal = view.sizeThatFits(ProposedViewSize(width: bounds.width, height: nil))
        // Where it fits, it's asked for the height it likes, not told that height: a stack
        // told one shares it out among its views, and moves them.
        let fits = ideal.height <= bounds.height + 0.5
        let height = max(bounds.height - margin, 0)
        view.place(at: bounds.origin, proposal: ProposedViewSize(width: bounds.width, height: fits ? nil : height))
        subviews.dropFirst().first?.place(
            at: CGPoint(x: bounds.minX, y: bounds.minY + height), anchor: .bottomLeading,
            proposal: ProposedViewSize(width: bounds.width, height: fits ? 0 : 1))
    }
}

private struct WindowFollowsHeight: ViewModifier {
    let screenShare: CGFloat?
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
    /// In a sheet or with a share of the screen, the most its height can be.
    @State private var limit: CGFloat?

    func body(content: Content) -> some View {
        content
            // Before it has a window, for the size that opens with, the screen in use.
            .environment(\.windowHeightLimit, limit ?? share(of: .main))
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
                guard let window, (note.object as? NSWindow) === window else { return }
                if !window.occlusionState.contains(.visible) {
                    hiddenSinceFit = true
                } else if hiddenSinceFit {
                    // Shown again: fitted now, so what changes later glides.
                    fit()
                }
            }
            .onReceive(NotificationCenter.default.publisher(for: NSWindow.didResizeNotification)) { note in
                // The sheet itself, as it appears, or the window it's on.
                guard let window, let resized = note.object as? NSWindow,
                    resized === window || resized === window.sheetParent
                else { return }
                findLimit()
                // Shown again, the menu bar panel's window is fitted to what changed while it
                // was closed, such as unlocking, and SwiftUI then finishes opening it at the
                // height it closed with. Fitted once more after that.
                if resized === window, window.sheetParent == nil, isAppearing, let height,
                    abs(window.frame.height - target(for: height, in: window)) >= 1 {
                    DispatchQueue.main.async { fit() }
                }
            }
    }

    /// Whether the window only just turned up, or was shown again.
    private var isAppearing: Bool {
        appearedAt.map { ContinuousClock.now - $0 < .milliseconds(300) } ?? false
    }

    /// How tall the window is with its content this high.
    private func target(for height: CGFloat, in window: NSWindow) -> CGFloat {
        (height + window.frame.height - window.contentLayoutRect.height).rounded()
    }

    /// AppKit makes a sheet no taller than its window less 40 points, whatever it's asked
    /// for: anything past that is cut off at the bottom.
    private func findLimit() {
        guard let window,
            let found = window.sheetParent.map({ $0.frame.height - 40 }) ?? share(of: window.screen)
        else { return }
        if limit != found { limit = found }
    }

    /// The height `screenShare` gives on a screen, less its menu bar and Dock.
    private func share(of screen: NSScreen?) -> CGFloat? {
        guard let screenShare, let screen else { return nil }
        return (screen.visibleFrame.height * screenShare).rounded(.down)
    }

    /// Resizes the window so its content area is exactly the view's height, keeping its top
    /// edge (AppKit keeps a sheet centred on its window instead): animated once it's on
    /// screen, at once while it's appearing, shown again, or when motion is reduced.
    private func fit() {
        findLimit()
        guard let window, let height, height > 0 else { return }
        generation += 1
        if hiddenSinceFit && window.isVisible {
            // Shown again: as when it first appeared, what follows at once applies at once
            // too, such as a second layout pass settling the height.
            hiddenSinceFit = false
            appearedAt = .now
        }
        let target = target(for: height, in: window)
        guard abs(window.frame.height - target) >= 1 else {
            settled = height
            return
        }
        var frame = window.frame
        frame.origin.y = frame.maxY - target
        frame.size.height = target
        let now = ContinuousClock.now
        let animate = window.isVisible && !isAppearing
            && !NSWorkspace.shared.accessibilityDisplayShouldReduceMotion
        guard animate else {
            window.setFrame(frame, display: true)
            settled = height
            return
        }
        let rapid = lastAnimatedAt.map { now - $0 < .milliseconds(90) } ?? false
        lastAnimatedAt = now
        if rapid {
            // Through the animator, so it takes over from a resize that's still running, which
            // would otherwise go on to the height before this one and leave the window there.
            NSAnimationContext.runAnimationGroup { context in
                context.duration = 0
                window.animator().setFrame(frame, display: true)
            }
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
