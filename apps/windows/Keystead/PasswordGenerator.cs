using System.IO;
using System.Text.Json;
using Keystead.Core;

namespace Keystead;

/// How Generate makes passwords on this PC, kept between uses as the Mac keeps it: the
/// length, and whether digits and symbols go in with the letters. Its menu sets it.
internal static class PasswordGenerator
{
    /// The lengths there are and the symbols used, from the generator itself.
    public static readonly PasswordRules Rules = KeysteadFfiMethods.PasswordRules();
    /// The lengths its menu offers in one click; Other length… takes any other.
    public static readonly int[] CommonLengths = [12, 16, 20, 24, 32];
    private const int DefaultLength = 24;

    private static readonly JsonSerializerOptions Json = new() { PropertyNamingPolicy = JsonNamingPolicy.SnakeCaseLower };
    private static string SavedPath => Path.Combine(AppIdentity.Folder, "generator.json");

    private sealed record Saved(int Length, bool Digits, bool Symbols);

    private static Saved settings = Load();

    public static int Length => Math.Clamp(settings.Length, (int)Rules.MinLength, (int)Rules.MaxLength);
    public static bool Digits => settings.Digits;
    public static bool Symbols => settings.Symbols;

    /// The common lengths, and the one in use if it's another.
    public static IEnumerable<int> Lengths => CommonLengths.Append(Length).Distinct().Order();

    /// "- _ . ! @ # % ^ *", as its menu lists them.
    public static string SymbolList => string.Join(" ", Rules.Symbols.ToCharArray());

    public static string Generate() => KeysteadFfiMethods.GeneratePassword((uint)Length, Digits, Symbols);

    public static void Set(int? length = null, bool? digits = null, bool? symbols = null)
    {
        settings = new Saved(length ?? settings.Length, digits ?? settings.Digits, symbols ?? settings.Symbols);
        try
        {
            Directory.CreateDirectory(AppIdentity.Folder);
            File.WriteAllText(SavedPath, JsonSerializer.Serialize(settings, Json));
        }
        catch (Exception error) when (error is IOException or UnauthorizedAccessException)
        {
            // Kept for this time only.
        }
    }

    private static Saved Load()
    {
        try
        {
            if (File.Exists(SavedPath) && JsonSerializer.Deserialize<Saved>(File.ReadAllText(SavedPath), Json) is { } saved)
            {
                return saved;
            }
        }
        catch (Exception error) when (error is IOException or JsonException or UnauthorizedAccessException)
        {
        }
        return new Saved(DefaultLength, Digits: true, Symbols: true);
    }
}
