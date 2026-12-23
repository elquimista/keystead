import Foundation

/// Matching for the pickers, quick search and the menu bar panel, as MailMate's mailbox
/// search and TextMate's Go to File match: a word's letters in order, not necessarily
/// together, so "gacc" finds Google account. Letters that start words, and letters that run
/// together, count for more than scattered ones.
enum FuzzyMatch {
    /// What a matched letter is worth, and more where it starts a word or follows the last.
    private static let letter = 10
    private static let wordStart = 8
    private static let together = 6
    /// Taken off for each letter skipped between two matched ones, up to this many.
    private static let longestGap = 5

    /// Reusable buffers for scoring a word across many logins without heap allocations.
    struct Scratch {
        var starts: [Int] = []
        var best: [Int] = []
        var row: [Int] = []
        var heads: [Int] = []
        var tails: [Int] = []
    }

    /// How well `word`'s bytes fall in `text`, in order, without allocating a traceback
    /// matrix or position list: used while ranking thousands of candidates.
    static func score(
        _ word: UnsafeBufferPointer<UInt8>, in text: UnsafeBufferPointer<UInt8>,
        scratch: inout Scratch
    ) -> Int? {
        let (m, n) = (word.count, text.count)
        guard m > 0 else { return 0 }
        guard m <= n else { return nil }
        var next = 0
        for i in 0..<n where text[i] == word[next] {
            next += 1
            if next == m { break }
        }
        guard next == m else { return nil }

        let none = Int.min / 4
        if scratch.starts.count < n {
            let capacity = max(n, max(64, scratch.starts.count * 2))
            scratch.starts = [Int](repeating: 0, count: capacity)
            scratch.best = [Int](repeating: none, count: capacity)
            scratch.row = [Int](repeating: none, count: capacity)
        }
        let w0 = word[0]
        for i in 0..<n {
            let startBonus = (i == 0 || isSeparator(text[i - 1])) ? wordStart : 0
            scratch.starts[i] = startBonus
            scratch.best[i] = text[i] == w0 ? (letter + startBonus - min(i, longestGap)) : none
        }
        for k in 1..<m {
            let wk = word[k]
            var far = none
            var hasFar = false
            for i in 0..<n {
                scratch.row[i] = none
                let reach = i - longestGap - 1
                if reach >= 0, scratch.best[reach] > far {
                    far = scratch.best[reach]
                    hasFar = far != none
                }
                guard text[i] == wk else { continue }
                var bestPrev = hasFar ? far - longestGap : none
                var matched = hasFar
                let fromIndex = max(0, reach + 1)
                if fromIndex < i {
                    for j in fromIndex..<i {
                        let prev = scratch.best[j]
                        guard prev != none else { continue }
                        let gap = i - j - 1
                        let candidate = prev - gap + (gap == 0 ? together : 0)
                        if candidate > bestPrev {
                            bestPrev = candidate
                            matched = true
                        }
                    }
                }
                if matched {
                    scratch.row[i] = bestPrev + letter + scratch.starts[i]
                }
            }
            swap(&scratch.best, &scratch.row)
        }
        var maxScore = none
        for i in 0..<n where scratch.best[i] > maxScore {
            maxScore = scratch.best[i]
        }
        return maxScore == none ? nil : maxScore
    }

    /// Fast zero-allocation scoring of `word` in a login's packed UTF-8 places.
    static func scoreInOnePlace(
        _ word: UnsafeBufferPointer<UInt8>,
        bytes: UnsafeBufferPointer<UInt8>,
        places: ArraySlice<(offset: Int, length: Int)>,
        scratch: inout Scratch
    ) -> Int? {
        guard let first = places.first else { return nil }
        let nameSlice = UnsafeBufferPointer(
            rebasing: bytes[first.offset..<(first.offset + first.length)])
        if let found = score(word, in: nameSlice, scratch: &scratch) {
            return found + inName
        }
        var best: Int?
        for range in places.dropFirst() {
            let slice = UnsafeBufferPointer(
                rebasing: bytes[range.offset..<(range.offset + range.length)])
            if let found = score(word, in: slice, scratch: &scratch),
               found > (best ?? Int.min)
            {
                best = found
            }
        }
        return best
    }

    /// Fast zero-allocation scoring of `word` running on across two of a login's places.
    static func scoreRunningOn(
        _ word: UnsafeBufferPointer<UInt8>,
        bytes: UnsafeBufferPointer<UInt8>,
        places: ArraySlice<(offset: Int, length: Int)>,
        scratch: inout Scratch
    ) -> Int? {
        let count = word.count
        let placeCount = places.count
        guard count >= 2 * shortestPart, placeCount > 1 else { return nil }
        if scratch.heads.count < placeCount {
            let capacity = max(placeCount, max(16, scratch.heads.count * 2))
            scratch.heads = [Int](repeating: 0, count: capacity)
            scratch.tails = [Int](repeating: 0, count: capacity)
        }
        let base = places.startIndex
        for idx in 0..<placeCount {
            let range = places[base + idx]
            let end = range.offset + range.length
            var headNext = 0
            for pos in range.offset..<end where headNext < count && bytes[pos] == word[headNext] {
                headNext += 1
            }
            scratch.heads[idx] = headNext

            var tailNext = 0
            var pos = end - 1
            while pos >= range.offset && tailNext < count {
                if bytes[pos] == word[count - 1 - tailNext] {
                    tailNext += 1
                }
                pos -= 1
            }
            scratch.tails[idx] = tailNext
        }
        var best: Int?
        for first in 0..<placeCount where scratch.heads[first] >= shortestPart {
            let firstRange = places[base + first]
            let firstSlice = UnsafeBufferPointer(
                rebasing: bytes[firstRange.offset..<(firstRange.offset + firstRange.length)])
            for second in 0..<placeCount where second != first && scratch.tails[second] >= shortestPart {
                let lowest = max(shortestPart, count - scratch.tails[second])
                let highest = min(scratch.heads[first], count - shortestPart)
                guard lowest <= highest else { continue }
                let secondRange = places[base + second]
                let secondSlice = UnsafeBufferPointer(
                    rebasing: bytes[secondRange.offset..<(secondRange.offset + secondRange.length)])
                let bonus = (first == 0 || second == 0) ? inName : 0
                for cut in lowest...highest {
                    let headWord = UnsafeBufferPointer(rebasing: word[0..<cut])
                    guard let head = score(headWord, in: firstSlice, scratch: &scratch) else { continue }
                    let tailWord = UnsafeBufferPointer(rebasing: word[cut..<count])
                    guard let tail = score(tailWord, in: secondSlice, scratch: &scratch) else { continue }
                    let total = head + tail + bonus
                    if total > (best ?? Int.min) {
                        best = total
                    }
                }
            }
        }
        return best
    }

    /// How well `word`'s letters fall in `text`, in order, and where: the best of the ways
    /// they can, by the score above. Nil if they don't all. Both lowercased the same way.
    static func match<Element: Equatable>(
        _ word: [Element], in text: [Element], isSeparator: (Element) -> Bool
    ) -> (score: Int, positions: [Int])? {
        let (m, n) = (word.count, text.count)
        guard m > 0 else { return (0, []) }
        guard m <= n else { return nil }
        // Most texts don't have the letters at all: said quickly, before working out how well.
        var next = 0
        for element in text where element == word[next] {
            next += 1
            if next == m { break }
        }
        guard next == m else { return nil }

        let starts = (0..<n).map { $0 == 0 || isSeparator(text[$0 - 1]) ? wordStart : 0 }
        let none = Int.min / 4
        // The best score with word's letters up to k matched and letter k at i, and where
        // letter k - 1 was then.
        var best = [Int](repeating: none, count: n)
        var from = [[Int]](repeating: [Int](repeating: -1, count: n), count: m)
        for i in 0..<n where text[i] == word[0] {
            best[i] = letter + starts[i] - min(i, longestGap)
        }
        for k in 1..<m {
            var row = [Int](repeating: none, count: n)
            // The best letter k - 1 far enough back to be skipped the most, as i moves on.
            var far = none
            var farAt = -1
            // From the start, so far back counts every letter before; i before k can't match.
            for i in 0..<n {
                let reach = i - longestGap - 1
                if reach >= 0, best[reach] > far {
                    far = best[reach]
                    farAt = reach
                }
                guard text[i] == word[k] else { continue }
                var score = far == none ? none : far - longestGap
                var at = farAt
                for j in max(0, reach + 1)..<i where best[j] != none {
                    let gap = i - j - 1
                    let candidate = best[j] - gap + (gap == 0 ? together : 0)
                    if candidate > score {
                        score = candidate
                        at = j
                    }
                }
                guard at >= 0 else { continue }
                row[i] = score + letter + starts[i]
                from[k][i] = at
            }
            best = row
        }
        guard let last = best.indices.max(by: { best[$0] < best[$1] }), best[last] != none
        else { return nil }
        var positions = [Int](repeating: 0, count: m)
        var at = last
        for k in stride(from: m - 1, through: 0, by: -1) {
            positions[k] = at
            at = from[k][at]
        }
        return (best[last], positions)
    }

    /// Bytes of lowercased text, matched with the bytes of a typed word.
    static func match(_ word: [UInt8], in text: [UInt8]) -> (score: Int, positions: [Int])? {
        match(word, in: text, isSeparator: isSeparator)
    }

    /// Where a typed word's letters are among a login's places (its name, then its website,
    /// username and each field's name), and how well they fall.
    struct Found {
        var score: Int
        /// Each place with some of the letters, by its index, and where in it they are: one,
        /// or two when the word runs on from one place into another.
        var parts: [(place: Int, positions: [Int])]
    }

    /// What letters found in the name count for more than the same found elsewhere.
    private static let inName = 20
    /// The fewest of a word's letters each place takes when it runs on from one into another.
    private static let shortestPart = 2

    /// The word's letters all in one place: in the name, the first place, if they are there,
    /// as the name is what people go by; otherwise where they fall best. Nil if no place
    /// has them all.
    static func inOnePlace<Element: Equatable>(
        _ word: [Element], in places: [[Element]], isSeparator: (Element) -> Bool
    ) -> Found? {
        guard let name = places.first else { return nil }
        if let found = match(word, in: name, isSeparator: isSeparator) {
            return Found(score: found.score + inName, parts: [(0, found.positions)])
        }
        var best: Found?
        for place in places.indices.dropFirst() {
            if let found = match(word, in: places[place], isSeparator: isSeparator),
               found.score > best?.score ?? Int.min
            {
                best = Found(score: found.score, parts: [(place, found.positions)])
            }
        }
        return best
    }

    /// The word's first letters in one place and the rest in another, at least two in each,
    /// either way round: "payoneer007" in login.payoneer.com and payo-007, as people type a
    /// site and then which account. Asked only when no one place has them all.
    static func runningOn<Element: Equatable>(
        _ word: [Element], in places: [[Element]], isSeparator: (Element) -> Bool
    ) -> Found? {
        let count = word.count
        guard count >= 2 * shortestPart, places.count > 1 else { return nil }
        // How many of the word's first letters each place has in order, and of its last: taken
        // greedily, the most there can be. Most places rule themselves out here.
        let heads = places.map { place in
            var next = 0
            for element in place where next < count && element == word[next] { next += 1 }
            return next
        }
        let tails = places.map { place in
            var next = 0
            for element in place.reversed() where next < count && element == word[count - 1 - next] {
                next += 1
            }
            return next
        }
        var best: Found?
        for first in places.indices where heads[first] >= shortestPart {
            for second in places.indices where second != first && tails[second] >= shortestPart {
                let lowest = max(shortestPart, count - tails[second])
                let highest = min(heads[first], count - shortestPart)
                guard lowest <= highest else { continue }
                for cut in lowest...highest {
                    guard let head = match(Array(word[..<cut]), in: places[first], isSeparator: isSeparator),
                          let tail = match(Array(word[cut...]), in: places[second], isSeparator: isSeparator)
                    else { continue }
                    let score = head.score + tail.score + (first == 0 || second == 0 ? inName : 0)
                    if score > best?.score ?? Int.min {
                        best = Found(score: score, parts: [(first, head.positions), (second, tail.positions)])
                    }
                }
            }
        }
        return best
    }

    /// A login's places as bytes of lowercased text, matched with the bytes of a typed word.
    static func inOnePlace(_ word: [UInt8], in places: [[UInt8]]) -> Found? {
        inOnePlace(word, in: places, isSeparator: isSeparator)
    }

    static func runningOn(_ word: [UInt8], in places: [[UInt8]]) -> Found? {
        runningOn(word, in: places, isSeparator: isSeparator)
    }

    /// As `inOnePlace` and `runningOn` find a word, for showing where: in characters, so the
    /// positions are the text's own.
    static func find(_ word: [Character], in places: [[Character]], orElsewhere elsewhere: Bool) -> Found? {
        if let found = inOnePlace(word, in: places, isSeparator: isSeparator) { return found }
        // As typed, somewhere not shown (its folder, owner or description).
        if elsewhere { return nil }
        return runningOn(word, in: places, isSeparator: isSeparator)
    }

    static func lowercased(_ character: Character) -> Character {
        let lower = String(character).lowercased()
        return lower.count == 1 ? Character(lower) : character
    }

    /// What starts a word after it: a space or punctuation, as in "aws-root" or ops@example.
    private static func isSeparator(_ byte: UInt8) -> Bool {
        switch byte {
        case UInt8(ascii: " "), UInt8(ascii: "-"), UInt8(ascii: "_"), UInt8(ascii: "."),
             UInt8(ascii: "/"), UInt8(ascii: "@"), UInt8(ascii: ":"), UInt8(ascii: "("),
             UInt8(ascii: "+"), UInt8(ascii: "\n"):
            true
        default:
            false
        }
    }

    private static func isSeparator(_ character: Character) -> Bool {
        character.isWhitespace || (character.isPunctuation && character != "'") || character.isSymbol
    }
}

extension ItemSummary {
    /// Its website as a result row shows it, and as search looks for letters spread out in
    /// it: without "https://" in front or a slash at the end.
    var websiteShown: String {
        var shown = Substring(url.trimmingCharacters(in: .whitespaces))
        if let scheme = shown.range(of: "://"), shown[..<scheme.lowerBound].allSatisfy(\.isLetter) {
            shown = shown[scheme.upperBound...]
        }
        if shown.hasSuffix("/") { shown = shown.dropLast() }
        return String(shown)
    }

    /// Where search looks for letters spread out: its name first, then its website, username
    /// and each field's name. Never a field's value: those stay encrypted until the login is
    /// opened, and some are secret.
    var searchPlaces: [String] { [name, websiteShown, username] + fields }

    /// The value of a custom field shown rather than hidden, by name; nil for a hidden one.
    func shownField(_ name: String) -> String? {
        shownFields.first { $0.name == name }?.value
    }
}

/// Why a login came up for what's typed, as quick search and the menu bar panel show it, as
/// MailMate shows why a mailbox did: the letters typed in bold in its name; and, on the line
/// under it, where else they are first (its website, a field's name), then what's always
/// there, its username with the letters typed in bold too.
struct SearchHighlight {
    var name: AttributedString
    var detail: AttributedString
    /// The field it came up by, if it did: the first whose name has letters typed, which
    /// ⌘Return copies.
    var field: String?

    init(_ item: ItemSummary, query: String) {
        let words = query.lowercased().precomposedStringWithCanonicalMapping
            .split(whereSeparator: \.isWhitespace)
        if words.isEmpty {
            name = AttributedString(item.name)
            field = nil
            detail = AttributedString(item.subtitle(place: item.place))
            return
        }
        let texts = item.searchPlaces
        var bold = [Set<Int>](repeating: [], count: texts.count)
        if !words.isEmpty {
            let places = texts.map { $0.map(FuzzyMatch.lowercased) }
            let typedIn = AppModel.searchText(item)
            for word in words {
                // As quick search finds it, so what's in bold is why it came up.
                let found = FuzzyMatch.find(Array(word), in: places, orElsewhere: typedIn.contains(word))
                for part in found?.parts ?? [] {
                    bold[part.place].formUnion(part.positions)
                }
            }
        }
        name = Self.bolded(texts[0], bold[0])
        field = texts.indices.dropFirst(3).first { !bold[$0].isEmpty }.map { texts[$0] }
        var line: [AttributedString] = []
        if !bold[1].isEmpty { line.append(Self.bolded(texts[1], bold[1])) }
        for place in texts.indices.dropFirst(3) where !bold[place].isEmpty {
            line.append(AttributedString("Field: ") + Self.bolded(texts[place], bold[place]))
        }
        // Then as `ItemSummary.subtitle(place:)` has it.
        if !item.signInName.isEmpty { line.append(AttributedString(item.signInName)) }
        if !item.username.isEmpty { line.append(Self.bolded(texts[2], bold[2])) }
        if !item.place.isEmpty { line.append(AttributedString(item.place)) }
        detail = line.dropFirst().reduce(line.first ?? AttributedString()) {
            $0 + AttributedString(" \u{00B7} ") + $1
        }
    }

    private static func bolded(_ text: String, _ positions: Set<Int>) -> AttributedString {
        var result = AttributedString(text)
        guard !positions.isEmpty else { return result }
        var index = result.characters.startIndex
        for position in 0..<text.count {
            let after = result.characters.index(after: index)
            if positions.contains(position) {
                result[index..<after].inlinePresentationIntent = .stronglyEmphasized
            }
            index = after
        }
        return result
    }
}
