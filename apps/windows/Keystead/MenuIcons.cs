using System.Windows.Controls;

namespace Keystead;

/// A menu command's icon, as Windows 11's own menus show one beside each command: the
/// same glyph as the command's button, where it has one. Commands that choose a value (a
/// role, a length) keep their checkmarks instead.
internal static class MenuIcons
{
    public const string Copy = "";
    public const string Username = "";
    public const string Code = "";
    public const string OpenWebsite = "";
    public const string Link = "";
    public const string Edit = "";
    public const string Duplicate = "\uF413";
    public const string Share = "";
    public const string Access = "";
    public const string History = "";
    public const string Move = "";
    public const string Archive = "";
    public const string Delete = "";
    public const string Recover = "";
    public const string NewFolder = "";
    public const string Rename = "";
    public const string Icon = "";
    public const string SiteIcons = "";
    public const string Paste = "";
    public const string Reset = "";
    public const string Approve = "\uE930";
    public const string RemovePerson = "\uE8F8";
    public const string Leave = "\uF3B1";
    public const string Manager = "\uE7EF";
    public const string Browse = "\uE838";

    /// The glyph at the menu's icon size.
    public static TextBlock Of(string glyph) => new() { Text = glyph, FontFamily = Tiles.IconFont, FontSize = 16 };
}
