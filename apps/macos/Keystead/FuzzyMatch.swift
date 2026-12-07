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

    /// `name` with the letters each typed word matches in bold, as MailMate shows why a
    /// mailbox came up. Unchanged without a match.
    static func highlighted(_ name: String, query: String) -> AttributedString {
        var result = AttributedString(name)
        let words = query.lowercased().precomposedStringWithCanonicalMapping
            .split(whereSeparator: \.isWhitespace)
        guard !words.isEmpty else { return result }
        let letters = name.map(lowercased)
        var bold = Set<Int>()
        for word in words {
            if let found = match(Array(word), in: letters, isSeparator: isSeparator) {
                bold.formUnion(found.positions)
            }
        }
        guard !bold.isEmpty else { return result }
        var index = result.characters.startIndex
        for position in 0..<letters.count {
            let after = result.characters.index(after: index)
            if bold.contains(position) {
                result[index..<after].inlinePresentationIntent = .stronglyEmphasized
            }
            index = after
        }
        return result
    }

    private static func lowercased(_ character: Character) -> Character {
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
