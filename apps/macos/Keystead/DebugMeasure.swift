#if DEBUG
import AppKit
import Darwin

/// Debug builds only: with `-measure`, times what the main window's list does on each
/// keystroke with the demo's logins (`-demo big` has 5,000), prints it with the app's memory
/// footprint, and quits. Build with `SWIFT_OPTIMIZATION_LEVEL=-O` for meaningful numbers:
///
///   Keystead.app/Contents/MacOS/Keystead -demo big -measure
enum DebugMeasure {
    @MainActor
    static func runIfRequested(_ model: AppModel) async {
        guard CommandLine.arguments.contains("-measure") else { return }
        // Let the window draw its list first.
        try? await Task.sleep(for: .seconds(2))
        var lines = ["\(model.items.count) logins, memory \(footprint() / 1_000_000) MB"]
        let sections: [(String, AppModel.Section)] = [
            ("all", .allLogins), ("to change", .toChange), ("health", .health),
        ]
        for (label, section) in sections {
            // Then letters spread out, as quick search finds them too.
            for query in ["", "l", "lo", "login 4", "user42 prod", "lgn4", "usr42 prd", "xq"] {
                let time = median(of: 15) { _ = model.items(matching: query, in: section) }
                lines.append(String(format: "%@ %@: %.2f ms", label, "\"\(query)\"", time))
            }
        }
        // Quick search: the first time ranks every login by name; then per keystroke.
        let first = median(of: 1) { _ = model.quickSearch("l") }
        lines.append(String(format: "quick search, first: %.2f ms", first))
        // Then letters spread out, as MailMate's mailbox search takes them.
        for query in ["l", "lo", "login 4", "user42 prod", "lgn4", "usr42 prd", "xq"] {
            let time = median(of: 15) { _ = model.quickSearch(query) }
            lines.append(String(format: "quick search %@: %.2f ms", "\"\(query)\"", time))
        }
        lines += await following(model)
        print(lines.joined(separator: "\n"))
        NSApp.terminate(nil)
    }

    /// How long a click takes, until the window has updated: picking another login, in All
    /// Logins' long list and in a short one, and following a related login, in All Logins
    /// and from Archive to All Logins and back, as from an old, archived account to the one
    /// that replaced it.
    @MainActor
    private static func following(_ model: AppModel) async -> [String] {
        var items = model.items
        guard items.count > 4 else { return [] }
        let (bank, voip, old) = (items[1].id, items[2].id, items[3].id)
        items[1].related = [RelatedLogin(login: voip, label: "Phone number")]
        items[3].archivedAt = 1_796_000_000
        items[3].related = [RelatedLogin(login: bank, label: "Replaced by")]
        items[4].archivedAt = 1_796_000_000
        model.showDemoItems(items)
        let (other, fifth) = (items[4].id, items[5].id)
        let trips: [(String, AppModel.Section, ItemSummary.ID, ItemSummary.ID)] = [
            ("pick in All Logins", .allLogins, voip, fifth),
            ("pick in Archive (2 logins)", .archive, old, other),
            ("follow in All Logins", .allLogins, bank, voip),
            ("follow from Archive to All Logins", .archive, old, bank),
            ("follow from All Logins to Archive", .allLogins, bank, old),
        ]
        var lines: [String] = []
        for (label, section, from, to) in trips {
            var times: [Double] = []
            for _ in 0..<7 {
                model.selectInSidebar([section])
                model.selectInList([from])
                await settle()
                let clock = ContinuousClock()
                let start = clock.now
                model.showLogin(to)
                await settle()
                let elapsed = clock.now - start
                times.append(Double(elapsed.components.attoseconds) / 1e15
                    + Double(elapsed.components.seconds) * 1000)
            }
            lines.append(String(format: "%@: %.1f ms", label, times.sorted()[times.count / 2]))
        }
        return lines
    }

    /// Until the window has taken what's changed: a few turns of the main run loop, past
    /// SwiftUI's update and the drawing it commits.
    @MainActor
    private static func settle() async {
        for _ in 0..<3 {
            await withCheckedContinuation { done in DispatchQueue.main.async { done.resume() } }
        }
    }

    /// The median time of `runs` runs, in milliseconds.
    @MainActor
    private static func median(of runs: Int, _ work: () -> Void) -> Double {
        let clock = ContinuousClock()
        let times = (0..<runs).map { _ in
            let elapsed = clock.measure(work)
            return Double(elapsed.components.attoseconds) / 1e15
                + Double(elapsed.components.seconds) * 1000
        }.sorted()
        return times[runs / 2]
    }

    /// Memory the system charges this app for, in bytes.
    private static func footprint() -> UInt64 {
        var info = task_vm_info_data_t()
        var count = mach_msg_type_number_t(
            MemoryLayout<task_vm_info_data_t>.size / MemoryLayout<integer_t>.size)
        let result = withUnsafeMutablePointer(to: &info) {
            $0.withMemoryRebound(to: integer_t.self, capacity: Int(count)) {
                task_info(mach_task_self_, task_flavor_t(TASK_VM_INFO), $0, &count)
            }
        }
        return result == KERN_SUCCESS ? info.phys_footprint : 0
    }
}
#endif
