using System.Globalization;
using System.Text;
using Keystead.Core;

namespace Keystead;

/// Matching for quick search and the notification-area panel, as the Mac's FuzzyMatch does
/// it, after MailMate's mailbox search and TextMate's Go to File: a word's letters in order,
/// not necessarily together, so "gacc" finds Google account. Letters that start words, and
/// letters that run together, count for more than scattered ones.
internal static class FuzzyMatch
{
    /// What a matched letter is worth, and more where it starts a word or follows the last.
    private const int Letter = 10;
    private const int WordStart = 8;
    private const int Together = 6;
    /// Taken off for each letter skipped between two matched ones, up to this many.
    private const int LongestGap = 5;
    /// What letters found in the name count for more than the same found elsewhere.
    private const int InName = 20;
    /// The fewest of a word's letters each place takes when it runs on from one into another.
    private const int ShortestPart = 2;
    private const int None = int.MinValue / 4;

    /// Where a typed word's letters are among a login's places (its name, then its website,
    /// username and each field's name), and how well they fall: one place, or two when the
    /// word runs on from one place into another.
    internal sealed record Found(int Score, (int Place, int[] Positions)[] Parts);

    /// Reusable per-thread DP buffers so ranking thousands of logins allocates nothing on
    /// the heap.
    private sealed class Scratch
    {
        public int[] Starts = new int[256];
        public int[] Best = new int[256];
        public int[] Row = new int[256];
        public int[] Heads = new int[16];
        public int[] Tails = new int[16];

        public void EnsureText(int length)
        {
            if (Starts.Length < length)
            {
                var size = Math.Max(length, Starts.Length * 2);
                Starts = new int[size];
                Best = new int[size];
                Row = new int[size];
            }
        }

        public void EnsurePlaces(int count)
        {
            if (Heads.Length < count)
            {
                var size = Math.Max(count, Heads.Length * 2);
                Heads = new int[size];
                Tails = new int[size];
            }
        }
    }

    [ThreadStatic]
    private static Scratch? threadScratch;

    private static Scratch GetScratch() => threadScratch ??= new Scratch();

    /// 64-bit bloom mask of a lowercased string's characters, used to skip logins that lack
    /// any letter of a query word before scanning text or running dynamic programming.
    public static ulong CharMask(ReadOnlySpan<char> text)
    {
        ulong mask = 0;
        foreach (var character in text)
        {
            mask |= 1UL << (character & 63);
        }
        return mask;
    }

    /// Score-only match without allocating a traceback matrix or position array.
    public static int? Score(ReadOnlySpan<char> word, ReadOnlySpan<char> text)
    {
        int m = word.Length, n = text.Length;
        if (m == 0)
        {
            return 0;
        }
        if (m > n)
        {
            return null;
        }
        var next = 0;
        for (var i = 0; i < n; i++)
        {
            if (text[i] == word[next] && ++next == m)
            {
                break;
            }
        }
        if (next < m)
        {
            return null;
        }

        var scratch = GetScratch();
        scratch.EnsureText(n);
        var starts = scratch.Starts;
        var best = scratch.Best;
        var row = scratch.Row;
        for (var i = 0; i < n; i++)
        {
            starts[i] = i == 0 || IsSeparator(text[i - 1]) ? WordStart : 0;
            best[i] = text[i] == word[0] ? Letter + starts[i] - Math.Min(i, LongestGap) : None;
        }
        for (var k = 1; k < m; k++)
        {
            var far = None;
            var target = word[k];
            for (var i = 0; i < n; i++)
            {
                var reach = i - LongestGap - 1;
                if (reach >= 0 && best[reach] > far)
                {
                    far = best[reach];
                }
                if (text[i] != target)
                {
                    row[i] = None;
                    continue;
                }
                var score = far == None ? None : far - LongestGap;
                var hasPrev = far != None;
                for (var j = Math.Max(0, reach + 1); j < i; j++)
                {
                    if (best[j] == None)
                    {
                        continue;
                    }
                    hasPrev = true;
                    var gap = i - j - 1;
                    var candidate = best[j] - gap + (gap == 0 ? Together : 0);
                    if (candidate > score)
                    {
                        score = candidate;
                    }
                }
                row[i] = hasPrev ? score + Letter + starts[i] : None;
            }
            (best, row) = (row, best);
        }
        var bestScore = None;
        for (var i = 0; i < n; i++)
        {
            if (best[i] > bestScore)
            {
                bestScore = best[i];
            }
        }
        return bestScore == None ? null : bestScore;
    }

    public static int? ScoreInOnePlace(string word, string[] places)
    {
        if (places.Length == 0)
        {
            return null;
        }
        var span = word.AsSpan();
        if (Score(span, places[0]) is { } inName)
        {
            return inName + InName;
        }
        int? best = null;
        for (var place = 1; place < places.Length; place++)
        {
            if (Score(span, places[place]) is { } found && found > (best ?? int.MinValue))
            {
                best = found;
            }
        }
        return best;
    }

    public static int? ScoreRunningOn(string word, string[] places)
    {
        var count = word.Length;
        if (count < 2 * ShortestPart || places.Length < 2)
        {
            return null;
        }
        var scratch = GetScratch();
        scratch.EnsurePlaces(places.Length);
        var heads = scratch.Heads;
        var tails = scratch.Tails;
        for (var p = 0; p < places.Length; p++)
        {
            var place = places[p];
            var head = 0;
            for (var i = 0; i < place.Length && head < count; i++)
            {
                if (place[i] == word[head])
                {
                    head++;
                }
            }
            heads[p] = head;

            var tail = 0;
            for (var i = place.Length - 1; i >= 0 && tail < count; i--)
            {
                if (place[i] == word[count - 1 - tail])
                {
                    tail++;
                }
            }
            tails[p] = tail;
        }
        var span = word.AsSpan();
        int? best = null;
        for (var first = 0; first < places.Length; first++)
        {
            if (heads[first] < ShortestPart)
            {
                continue;
            }
            for (var second = 0; second < places.Length; second++)
            {
                if (second == first || tails[second] < ShortestPart)
                {
                    continue;
                }
                var lowest = Math.Max(ShortestPart, count - tails[second]);
                var highest = Math.Min(heads[first], count - ShortestPart);
                for (var cut = lowest; cut <= highest; cut++)
                {
                    if (Score(span[..cut], places[first]) is not { } headScore
                        || Score(span[cut..], places[second]) is not { } tailScore)
                    {
                        continue;
                    }
                    var total = headScore + tailScore + (first == 0 || second == 0 ? InName : 0);
                    if (total > (best ?? int.MinValue))
                    {
                        best = total;
                    }
                }
            }
        }
        return best;
    }

    /// How well `word`'s letters fall in `text`, in order, and where: the best of the ways
    /// they can. Null if they don't all. Both lowercased the same way.
    public static (int Score, int[] Positions)? Match(string word, string text)
    {
        int m = word.Length, n = text.Length;
        if (m == 0)
        {
            return (0, []);
        }
        if (m > n)
        {
            return null;
        }
        // Most texts don't have the letters at all: said quickly, before working out how well.
        var next = 0;
        foreach (var character in text)
        {
            if (character == word[next] && ++next == m)
            {
                break;
            }
        }
        if (next < m)
        {
            return null;
        }

        var starts = new int[n];
        for (var i = 0; i < n; i++)
        {
            starts[i] = i == 0 || IsSeparator(text[i - 1]) ? WordStart : 0;
        }
        // The best score with word's letters up to k matched and letter k at i, and where
        // letter k - 1 was then.
        var best = new int[n];
        Array.Fill(best, None);
        var from = new int[m, n];
        for (var i = 0; i < n; i++)
        {
            if (text[i] == word[0])
            {
                best[i] = Letter + starts[i] - Math.Min(i, LongestGap);
            }
        }
        for (var k = 1; k < m; k++)
        {
            var row = new int[n];
            Array.Fill(row, None);
            // The best letter k - 1 far enough back to be skipped the most, as i moves on.
            var far = None;
            var farAt = -1;
            for (var i = 0; i < n; i++)
            {
                var reach = i - LongestGap - 1;
                if (reach >= 0 && best[reach] > far)
                {
                    far = best[reach];
                    farAt = reach;
                }
                if (text[i] != word[k])
                {
                    continue;
                }
                var score = far == None ? None : far - LongestGap;
                var at = farAt;
                for (var j = Math.Max(0, reach + 1); j < i; j++)
                {
                    if (best[j] == None)
                    {
                        continue;
                    }
                    var gap = i - j - 1;
                    var candidate = best[j] - gap + (gap == 0 ? Together : 0);
                    if (candidate > score)
                    {
                        score = candidate;
                        at = j;
                    }
                }
                if (at < 0)
                {
                    continue;
                }
                row[i] = score + Letter + starts[i];
                from[k, i] = at;
            }
            best = row;
        }
        var last = -1;
        for (var i = 0; i < n; i++)
        {
            if (best[i] != None && (last < 0 || best[i] > best[last]))
            {
                last = i;
            }
        }
        if (last < 0)
        {
            return null;
        }
        var positions = new int[m];
        var position = last;
        for (var k = m - 1; k >= 0; k--)
        {
            positions[k] = position;
            position = k > 0 ? from[k, position] : -1;
        }
        return (best[last], positions);
    }

    /// The word's letters all in one place: in the name, the first place, if they are there,
    /// as the name is what people go by; otherwise where they fall best. Null if no place
    /// has them all.
    public static Found? InOnePlace(string word, IReadOnlyList<string> places)
    {
        if (places.Count == 0)
        {
            return null;
        }
        if (Match(word, places[0]) is { } inName)
        {
            return new Found(inName.Score + InName, [(0, inName.Positions)]);
        }
        Found? best = null;
        for (var place = 1; place < places.Count; place++)
        {
            if (Match(word, places[place]) is { } found && found.Score > (best?.Score ?? int.MinValue))
            {
                best = new Found(found.Score, [(place, found.Positions)]);
            }
        }
        return best;
    }

    /// The word's first letters in one place and the rest in another, at least two in each,
    /// either way round: "payoneer007" in login.payoneer.com and payo-007, as people type a
    /// site and then which account. Asked only when no one place has them all.
    public static Found? RunningOn(string word, IReadOnlyList<string> places)
    {
        var count = word.Length;
        if (count < 2 * ShortestPart || places.Count < 2)
        {
            return null;
        }
        // How many of the word's first letters each place has in order, and of its last: taken
        // greedily, the most there can be. Most places rule themselves out here.
        var heads = places.Select(place =>
        {
            var next = 0;
            foreach (var character in place)
            {
                if (next < count && character == word[next])
                {
                    next++;
                }
            }
            return next;
        }).ToArray();
        var tails = places.Select(place =>
        {
            var next = 0;
            for (var i = place.Length - 1; i >= 0; i--)
            {
                if (next < count && place[i] == word[count - 1 - next])
                {
                    next++;
                }
            }
            return next;
        }).ToArray();
        Found? best = null;
        for (var first = 0; first < places.Count; first++)
        {
            if (heads[first] < ShortestPart)
            {
                continue;
            }
            for (var second = 0; second < places.Count; second++)
            {
                if (second == first || tails[second] < ShortestPart)
                {
                    continue;
                }
                var lowest = Math.Max(ShortestPart, count - tails[second]);
                var highest = Math.Min(heads[first], count - ShortestPart);
                for (var cut = lowest; cut <= highest; cut++)
                {
                    if (Match(word[..cut], places[first]) is not { } head || Match(word[cut..], places[second]) is not { } tail)
                    {
                        continue;
                    }
                    var score = head.Score + tail.Score + (first == 0 || second == 0 ? InName : 0);
                    if (score > (best?.Score ?? int.MinValue))
                    {
                        best = new Found(score, [(first, head.Positions), (second, tail.Positions)]);
                    }
                }
            }
        }
        return best;
    }

    /// As quick search finds a word, for showing where: in one place, or, if it isn't as
    /// typed somewhere not shown (its folder, owner or description), running on.
    public static Found? Find(string word, IReadOnlyList<string> places, bool orElsewhere) =>
        InOnePlace(word, places) ?? (orElsewhere ? null : RunningOn(word, places));

    /// What starts a word after it: a space or punctuation, as in "aws-root" or ops@example.
    public static bool IsSeparator(char character) =>
        char.IsWhiteSpace(character) || (char.IsPunctuation(character) && character != '\'') || char.IsSymbol(character);

    /// Lowercased, with accents composed, so the same text always has the same letters.
    public static string Normalized(string text) => text.Normalize(NormalizationForm.FormC).ToLowerInvariant();

    /// Lowercased letter by letter, so positions in it are the text's own.
    public static string Lowered(string text) => string.Create(text.Length, text, (letters, source) =>
    {
        for (var i = 0; i < source.Length; i++)
        {
            letters[i] = char.ToLowerInvariant(source[i]);
        }
    });

    /// The words typed, each normalized.
    public static string[] Words(string query) =>
        Normalized(query).Split((char[]?)null, StringSplitOptions.RemoveEmptyEntries);
}

/// A login as quick search looks at it: its text, where to look for letters spread out, and
/// where its name comes in the list by name.
internal sealed class SearchEntry
{
    public ItemSummary Item { get; }
    public int Rank { get; }
    public bool IsArchived { get; }
    /// Everything that's searched for words as typed: its name first, then its username,
    /// website, folder, owner, description and fields' names.
    public string Text { get; }
    /// Where letters spread out are looked for, lowercased: its name, website, username and
    /// each field's name. Never a field's value: those stay encrypted until the login is
    /// opened, and some are secret.
    public string[] Places { get; }
    public ulong CharMask { get; }

    public SearchEntry(ItemSummary item, int rank)
    {
        Item = item;
        Rank = rank;
        IsArchived = item.ArchivedAt is not null;
        Text = SearchText(item);
        var rawPlaces = PlacesOf(item);
        Places = new string[rawPlaces.Length];
        var mask = FuzzyMatch.CharMask(Text);
        for (var i = 0; i < rawPlaces.Length; i++)
        {
            var lowered = FuzzyMatch.Lowered(rawPlaces[i]);
            Places[i] = lowered;
            mask |= FuzzyMatch.CharMask(lowered);
        }
        CharMask = mask;
    }

    public static string SearchText(ItemSummary item) => FuzzyMatch.Normalized(
        $"{item.Name} {item.Username} {item.Url} {item.Folder ?? ""} {item.Owner ?? ""} {item.Description} "
            + string.Join(" ", item.Fields) + " " + string.Join(" ", item.ShownFields.Select(field => field.Value)));

    public static string[] PlacesOf(ItemSummary item) => [item.Name, WebsiteShown(item.Url), item.Username, .. item.Fields];

    /// A website as a result row shows it, and as search looks for letters spread out in
    /// it: without "https://" in front or a slash at the end.
    public static string WebsiteShown(string url)
    {
        var shown = url.Trim();
        var scheme = shown.IndexOf("://", StringComparison.Ordinal);
        if (scheme > 0 && shown[..scheme].All(char.IsLetter))
        {
            shown = shown[(scheme + 3)..];
        }
        return shown.EndsWith('/') ? shown[..^1] : shown;
    }
}

/// Quick search's results, and the panel's: logins with every word typed, those whose name
/// starts with the first word first, then by name; then, below them, those with each word's
/// letters in order but spread out ("gacc" for Google account): in the name above the
/// website, username or a field's name, letters starting words or running together above
/// scattered ones; then, last, those where a word runs on from one of those into another, as
/// "payoneer007" finds payo-007 at login.payoneer.com.
internal sealed class SearchIndex
{
    private readonly SearchEntry[] entries;

    /// Archived logins aren't searched, as their accounts are no longer in use, unless
    /// `withArchived`: a login can be related to an archived one.
    public SearchIndex(IEnumerable<ItemSummary> items, bool withArchived = false)
    {
        var comparer = StringComparer.Create(CultureInfo.CurrentCulture,
            CompareOptions.IgnoreCase | CompareOptions.NumericOrdering);
        entries = [.. items.Where(item => withArchived || item.ArchivedAt is null)
            .OrderBy(item => item.Name, comparer)
            .Select((item, rank) => new SearchEntry(item, rank))];
    }

    public IReadOnlyList<ItemSummary> Search(string query, int limit = 50, bool includeArchived = true)
    {
        if (limit <= 0)
        {
            return [];
        }
        var words = FuzzyMatch.Words(query);
        if (words.Length == 0)
        {
            var top = new List<ItemSummary>(Math.Min(limit, entries.Length));
            foreach (var entry in entries)
            {
                if (!includeArchived && entry.IsArchived)
                {
                    continue;
                }
                top.Add(entry.Item);
                if (top.Count == limit)
                {
                    break;
                }
            }
            return top;
        }
        return [.. Hits(words, includeArchived)
            .OrderBy(hit => hit.Tier)
            .ThenBy(hit => hit.Score)
            .ThenBy(hit => hit.Rank)
            .Take(limit)
            .Select(hit => hit.Item)];
    }

    /// Every login that matches what's typed, unordered, with where it comes: its tier (0 with
    /// every word as typed and its name starting with the first, 1 with every word as typed,
    /// 2 with letters spread out, 3 running on from one place into another), how well its
    /// letters fall within that, the lower the better, and its place by name.
    public List<(int Tier, int Score, int Rank, ItemSummary Item)> Hits(string query, bool includeArchived = true) =>
        Hits(FuzzyMatch.Words(query), includeArchived);

    private List<(int Tier, int Score, int Rank, ItemSummary Item)> Hits(string[] words, bool includeArchived)
    {
        var first = words.Length > 0 ? words[0] : null;
        ulong queryMask = 0;
        foreach (var word in words)
        {
            queryMask |= FuzzyMatch.CharMask(word);
        }
        var hits = new List<(int Tier, int Score, int Rank, ItemSummary Item)>();
        Span<bool> stackTyped = stackalloc bool[32];
        var heapTyped = words.Length > 32 ? new bool[words.Length] : null;
        var typedIn = words.Length <= 32 ? stackTyped[..words.Length] : heapTyped.AsSpan();

        foreach (var entry in entries)
        {
            if (!includeArchived && entry.IsArchived)
            {
                continue;
            }
            if ((queryMask & ~entry.CharMask) != 0)
            {
                continue;
            }
            var allTyped = true;
            for (var i = 0; i < words.Length; i++)
            {
                var has = entry.Text.Contains(words[i], StringComparison.Ordinal);
                typedIn[i] = has;
                allTyped &= has;
            }
            if (allTyped)
            {
                // The name comes first in the search text.
                var starts = first is not null && entry.Text.StartsWith(first, StringComparison.Ordinal);
                hits.Add((starts ? 0 : 1, 0, entry.Rank, entry.Item));
                continue;
            }
            var score = 0;
            var runsOn = false;
            var found = true;
            for (var i = 0; i < words.Length; i++)
            {
                if (FuzzyMatch.ScoreInOnePlace(words[i], entry.Places) is { } inOne)
                {
                    score += inOne;
                }
                else if (typedIn[i])
                {
                    // As typed, in its folder, owner or description.
                }
                else if (FuzzyMatch.ScoreRunningOn(words[i], entry.Places) is { } across)
                {
                    score += across;
                    runsOn = true;
                }
                else
                {
                    found = false;
                    break;
                }
            }
            if (found)
            {
                hits.Add((runsOn ? 3 : 2, -score, entry.Rank, entry.Item));
            }
        }
        return hits;
    }
}

/// A piece of text, in bold or not.
internal readonly record struct TextRun(string Text, bool Bold);

/// Why a login came up for what's typed, as the Mac's SearchHighlight shows it: the letters
/// typed in bold in its name; and, on the line under it, where else they are first (its
/// website, a field's name), then what's always there, its username with the letters typed
/// in bold too, and where it is.
internal sealed class SearchHighlight
{
    public IReadOnlyList<TextRun> Name { get; }
    public IReadOnlyList<TextRun> Detail { get; }
    /// The field it came up by, if it did: the first whose name has letters typed, which
    /// Ctrl+Enter copies.
    public string? Field { get; }

    public SearchHighlight(ItemSummary item, string query)
    {
        var words = query.Length == 0 ? [] : FuzzyMatch.Words(query);
        if (words.Length == 0)
        {
            Name = item.Name.Length == 0 ? [] : [new TextRun(item.Name, false)];
            Field = null;
            var plain = new List<TextRun>(5);
            void AddPlain(string part)
            {
                if (part.Length == 0)
                {
                    return;
                }
                if (plain.Count > 0)
                {
                    plain.Add(new TextRun(" · ", false));
                }
                plain.Add(new TextRun(part, false));
            }
            AddPlain(item.SignInName);
            AddPlain(item.Username);
            AddPlain(Place(item));
            Detail = plain;
            return;
        }
        var texts = SearchEntry.PlacesOf(item);
        var bold = texts.Select(_ => new HashSet<int>()).ToArray();
        var places = texts.Select(FuzzyMatch.Lowered).ToArray();
        var typedIn = SearchEntry.SearchText(item);
        foreach (var word in words)
        {
            // As quick search finds it, so what's in bold is why it came up.
            var found = FuzzyMatch.Find(word, places, orElsewhere: typedIn.Contains(word, StringComparison.Ordinal));
            foreach (var (place, positions) in found?.Parts ?? [])
            {
                bold[place].UnionWith(positions);
            }
        }
        Name = Bolded(texts[0], bold[0]);
        Field = Enumerable.Range(3, texts.Length - 3).Where(place => bold[place].Count > 0).Select(place => texts[place]).FirstOrDefault();
        var line = new List<List<TextRun>>();
        if (bold[1].Count > 0)
        {
            line.Add(Bolded(texts[1], bold[1]));
        }
        for (var place = 3; place < texts.Length; place++)
        {
            if (bold[place].Count > 0)
            {
                line.Add([new TextRun("Field: ", false), .. Bolded(texts[place], bold[place])]);
            }
        }
        if (item.SignInName.Length > 0)
        {
            line.Add([new TextRun(item.SignInName, false)]);
        }
        if (item.Username.Length > 0)
        {
            line.Add(Bolded(texts[2], bold[2]));
        }
        if (Place(item) is { Length: > 0 } where)
        {
            line.Add([new TextRun(where, false)]);
        }
        Detail = [.. line.SelectMany((part, index) => index == 0 ? part : [new TextRun(" · ", false), .. part])];
    }

    /// Where it is: its folder, whose it is, or who it's shared with, as the Mac says it.
    public static string Place(ItemSummary item) =>
        item.Folder is { } folder ? folder
        : item.Owner is { } owner ? $"From {owner}"
        : item.SharedWithMe ? "Shared with you"
        : item.SharedWith.Length + item.SharedWithGroups.Length == 0 ? "Only you"
        : $"Shared with {string.Join(", ", item.SharedWith.Concat(item.SharedWithGroups))}";

    /// The text in runs, the letters at `positions` in bold.
    private static List<TextRun> Bolded(string text, HashSet<int> positions)
    {
        var runs = new List<TextRun>();
        var start = 0;
        for (var i = 1; i <= text.Length; i++)
        {
            if (i == text.Length || positions.Contains(i) != positions.Contains(start))
            {
                runs.Add(new TextRun(text[start..i], positions.Contains(start)));
                start = i;
            }
        }
        return runs;
    }
}
