using System.Text;
using System.Windows.Media;
using Keystead.Core;

namespace Keystead;

/// A login's tile, drawn here, never fetched, so no server learns which sites you have
/// logins for: its website's icon when it keeps one, else the colour and symbol or emoji
/// chosen for it, else the first letter of its name on a colour picked from its website.
/// The automatic colour is picked as the Mac picks it, so a login looks alike on both; the
/// colours themselves are Windows' own.
internal static class Tiles
{
    /// The core's colour names (`tile_colors`), as Windows' accent colours.
    private static readonly Dictionary<string, Color> Named = new()
    {
        ["blue"] = Rgb(0x00, 0x67, 0xC0),
        ["indigo"] = Rgb(0x4F, 0x52, 0xB2),
        ["purple"] = Rgb(0x88, 0x17, 0x98),
        ["pink"] = Rgb(0xBF, 0x00, 0x77),
        ["red"] = Rgb(0xC4, 0x2B, 0x1C),
        ["orange"] = Rgb(0xCA, 0x50, 0x10),
        ["yellow"] = Rgb(0xC1, 0x9C, 0x00),
        ["green"] = Rgb(0x10, 0x7C, 0x10),
        ["mint"] = Rgb(0x00, 0x8A, 0x73),
        ["teal"] = Rgb(0x03, 0x83, 0x87),
        ["brown"] = Rgb(0x8E, 0x56, 0x2E),
        ["gray"] = Rgb(0x69, 0x79, 0x7E),
    };

    /// The automatic colours, in the Mac's order: the same login gets the same one.
    private static readonly string[] Automatic =
        ["blue", "indigo", "purple", "pink", "red", "orange", "green", "teal", "brown", "gray"];

    /// The core's symbols (`tile_symbols`) that Segoe Fluent Icons has. One missing here, or
    /// from a newer app, shows as the letter, as the format says.
    private static readonly Dictionary<string, string> Symbols = new()
    {
        ["key"] = "\uE8D7",
        ["lock"] = "\uE72E",
        ["shield"] = "\uEA18",
        ["server"] = "\uE968",
        ["database"] = "\uEE94",
        ["drive"] = "\uEDA2",
        ["cloud"] = "\uE753",
        ["globe"] = "\uE774",
        ["router"] = "\uEB77",
        ["wifi"] = "\uE701",
        ["mail"] = "\uE715",
        ["chat"] = "\uE8BD",
        ["card"] = "\uE8C7",
        ["bank"] = "\uE825",
        ["money"] = "\uEC59",
        ["cart"] = "\uE7BF",
        ["briefcase"] = "\uE821",
        ["person"] = "\uE77B",
        ["people"] = "\uE716",
        ["home"] = "\uE80F",
        ["building"] = "\uE731",
        ["terminal"] = "\uE756",
        ["code"] = "\uE943",
        ["computer"] = "\uE7F4",
        ["laptop"] = "\uE7F8",
        ["phone"] = "\uE717",
        ["printer"] = "\uE749",
        ["camera"] = "\uE722",
        ["game"] = "\uE7FC",
        ["tools"] = "\uE90F",
        ["document"] = "\uE8A5",
        ["chart"] = "\uE9D2",
        ["calendar"] = "\uE787",
        ["airplane"] = "\uE709",
        ["car"] = "\uE804",
        ["music"] = "\uE8D6",
        ["video"] = "\uE714",
        ["star"] = "\uE734",
        ["heart"] = "\uEB51",
    };

    /// The colours a tile can be, in the core's order, as the picker offers them.
    public static IReadOnlyList<string> ColorNames { get; } =
        KeysteadFfiMethods.TileColors().Where(Named.ContainsKey).ToArray();

    /// The symbols a tile can show that this PC can draw, in the core's order.
    public static IReadOnlyList<string> SymbolNames { get; } =
        KeysteadFfiMethods.TileSymbols().Where(Symbols.ContainsKey).ToArray();

    public static Brush ColorBrush(string name) => Brush(Named[name]);

    public static string SymbolGlyph(string name) => Symbols[name];

    public static readonly FontFamily IconFont = new("Segoe Fluent Icons, Segoe MDL2 Assets");
    public static readonly FontFamily EmojiFont = new("Segoe UI Emoji");
    public static readonly FontFamily LetterFont = new("Segoe UI");

    private static readonly Dictionary<Color, Brush> Brushes = [];

    /// The tile's colour: grey for an archived login, which isn't in use.
    public static Brush Fill(ItemSummary item)
    {
        var color = item.ArchivedAt is not null ? Named["gray"]
            : Named.TryGetValue(item.TileColor, out var chosen) ? chosen
            : Named[Automatic[Index(ColorKey(item.Name, item.Url))]];
        return Brush(color);
    }

    /// An archived or deleted login's grey.
    public static Brush Gray => Brush(Named["gray"]);

    private static Brush Brush(Color color)
    {
        if (!Brushes.TryGetValue(color, out var brush))
        {
            brush = new SolidColorBrush(color);
            brush.Freeze();
            Brushes[color] = brush;
        }
        return brush;
    }

    /// What the tile shows, and in which font: a symbol, an emoji or the letter.
    public static (string Text, FontFamily Font) Face(ItemSummary item)
    {
        if (item.TileIcon.StartsWith("symbol:", StringComparison.Ordinal)
            && Symbols.TryGetValue(item.TileIcon["symbol:".Length..], out var glyph))
        {
            return (glyph, IconFont);
        }
        if (item.TileIcon.StartsWith("emoji:", StringComparison.Ordinal) && item.TileIcon.Length > "emoji:".Length)
        {
            return (item.TileIcon["emoji:".Length..], EmojiFont);
        }
        return (Initial(item.Name), LetterFont);
    }

    /// The first letter or digit of the name, capitalised.
    /// "SR" for "Sam Rivera": a person's first two initials, for their circle.
    public static string Initials(string name) => string.Concat(name
        .Split(' ', StringSplitOptions.RemoveEmptyEntries)
        .Take(2)
        .Select(word => char.ToUpper(word[0], System.Globalization.CultureInfo.CurrentCulture)));

    public static string Initial(string name)
    {
        foreach (var rune in name.EnumerateRunes())
        {
            if (Rune.IsLetterOrDigit(rune))
            {
                return rune.ToString().ToUpperInvariant();
            }
        }
        return "•";
    }

    /// The site's whole host name without a leading "www.", or the name without one: as
    /// the Mac's `LoginTile.colorKey`.
    public static string ColorKey(string name, string url)
    {
        var trimmed = url.Trim();
        if (trimmed.Length > 0
            && Uri.TryCreate(trimmed.Contains("://") ? trimmed : "https://" + trimmed, UriKind.Absolute, out var uri)
            && uri.Host.Length > 0)
        {
            var host = uri.Host.ToLowerInvariant();
            return host.StartsWith("www.", StringComparison.Ordinal) ? host[4..] : host;
        }
        return name.ToLowerInvariant();
    }

    /// FNV-1a over the key's UTF-8, as the Mac hashes it.
    private static int Index(string key)
    {
        var hash = 0xcbf29ce484222325UL;
        foreach (var b in Encoding.UTF8.GetBytes(key))
        {
            hash = unchecked((hash ^ b) * 0x100000001b3UL);
        }
        return (int)(hash % (ulong)Automatic.Length);
    }

    private static Color Rgb(byte r, byte g, byte b) => Color.FromRgb(r, g, b);
}
