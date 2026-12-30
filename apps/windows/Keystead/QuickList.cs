using System.ComponentModel;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Documents;
using System.Windows.Input;
using Keystead.Core;

namespace Keystead;

/// What quick search and the panel copy of a login.
internal enum QuickCopy
{
    Password,
    Username,
    OneTimeCode,
    Field,
    /// Ctrl+Shift+Enter: its website's address, as the Mac's ⇧⌘Return copies its URL.
    Website,
}

/// The keys that copy, the same ones in the main window, quick search and the notification-area
/// panel. Enter's are the Mac app's; the others KeePass's, which Windows users of password
/// managers know.
internal static class CopyKeys
{
    public static QuickCopy? Asked(KeyEventArgs e) =>
        Asked(e.Key == Key.System ? e.SystemKey : e.Key, Keyboard.Modifiers);

    internal static QuickCopy? Asked(Key key, ModifierKeys modifiers) => (key, modifiers) switch
    {
        (Key.C, ModifierKeys.Control) => QuickCopy.Password,
        (Key.B, ModifierKeys.Control) => QuickCopy.Username,
        (Key.T, ModifierKeys.Control) => QuickCopy.OneTimeCode,
        (Key.U, ModifierKeys.Control | ModifierKeys.Shift) => QuickCopy.Website,
        (Key.Enter, ModifierKeys.None) => QuickCopy.Password,
        (Key.Enter, ModifierKeys.Shift) => QuickCopy.Username,
        (Key.Enter, ModifierKeys.Alt) => QuickCopy.OneTimeCode,
        (Key.Enter, ModifierKeys.Control) => QuickCopy.Field,
        (Key.Enter, ModifierKeys.Control | ModifierKeys.Shift) => QuickCopy.Website,
        _ => null,
    };

    public static bool IsEnter(KeyEventArgs e) => (e.Key == Key.System ? e.SystemKey : e.Key) == Key.Enter;

    /// Ctrl+C with text selected in the box with the keyboard: it copies the text, as in any app.
    public static bool CopiesText(KeyEventArgs e) =>
        e.Key == Key.C && Keyboard.FocusedElement is TextBox { SelectionLength: > 0 };
}

/// One login in quick search or the panel: its tile, its name and the line under it with the
/// letters typed in bold, under Recent or All logins.
internal sealed class QuickRow(ItemSummary item, LoginRow login, string query, string? header, int index) : INotifyPropertyChanged
{
    private bool picked;
    private string? copied;
    private SearchHighlight? found;

    public ItemSummary Item { get; } = item;
    /// For its tile: its website icon, or its letter on its colour.
    public LoginRow Login { get; } = login;
    public int Index { get; } = index;
    public SearchHighlight Found => found ??= new SearchHighlight(Item, query);
    /// "Recent" over the first of those, "All logins" over the first of the rest.
    public string? Header { get; } = header;
    public Visibility HeaderVisibility => Header is null ? Visibility.Collapsed : Visibility.Visible;

    public override string ToString() => Login.ToString();

    public bool Picked
    {
        get => picked;
        set
        {
            if (picked == value)
            {
                return;
            }
            picked = value;
            Notify(nameof(Picked));
            Notify(nameof(ButtonsVisibility));
        }
    }

    /// The panel's buttons show on the login picked.
    public Visibility ButtonsVisibility => picked ? Visibility.Visible : Visibility.Collapsed;
    public Visibility PasswordVisibility => Item.SignIn.Length == 0 ? Visibility.Visible : Visibility.Collapsed;
    public Visibility CodeVisibility => Item.HasOneTimeCode ? Visibility.Visible : Visibility.Collapsed;
    public Visibility FieldVisibility => Found.Field is null ? Visibility.Collapsed : Visibility.Visible;
    public bool HasUsername => Item.Username.Length > 0;
    public string PasswordTip => $"Copy {PasswordWord(Item)}";
    public string FieldTip => $"Copy {Found.Field}";
    /// A login that signs in another way copies its username with a click or Enter.
    public string CopyTip => Item.SignIn.Length > 0 ? "Copy username" : $"Copy {PasswordWord(Item)}";

    /// "Password copied · clears in 24 s" in place of the line under the name, just after.
    public string? Copied
    {
        get => copied;
        set
        {
            if (copied == value)
            {
                return;
            }
            copied = value;
            Notify(nameof(Copied));
            Notify(nameof(CopiedVisibility));
            Notify(nameof(DetailVisibility));
        }
    }

    public Visibility CopiedVisibility => copied is null ? Visibility.Collapsed : Visibility.Visible;
    public Visibility DetailVisibility => copied is null ? Visibility.Visible : Visibility.Collapsed;

    public static string PasswordWord(ItemSummary item) =>
        item.PasswordLabel.Length > 0 ? item.PasswordLabel.ToLower(System.Globalization.CultureInfo.CurrentCulture) : "password";

    public event PropertyChangedEventHandler? PropertyChanged;

    private void Notify(string name) => PropertyChanged?.Invoke(this, new PropertyChangedEventArgs(name));
}

/// What quick search and the panel show: what's typed, the logins found and which is
/// picked, searched again as you type and when the logins change, as after unlocking from
/// there.
internal sealed class QuickList : INotifyPropertyChanged
{
    private readonly AppModel model;
    private readonly int limit;
    private string query = "";
    private IReadOnlyList<QuickRow> rows = [];
    private int picked;

    public QuickList(AppModel model, int limit)
    {
        this.model = model;
        this.limit = limit;
    }

    public string Query
    {
        get => query;
        set
        {
            if (query == value)
            {
                return;
            }
            query = value;
            Notify(nameof(Query));
            Refresh(pickFirst: true);
        }
    }

    public IReadOnlyList<QuickRow> Rows => rows;

    public QuickRow? PickedRow => picked < rows.Count ? rows[picked] : null;

    public int Picked
    {
        get => picked;
        set
        {
            var next = rows.Count == 0 ? 0 : Math.Clamp(value, 0, rows.Count - 1);
            if (picked < rows.Count)
            {
                rows[picked].Picked = false;
            }
            picked = next;
            if (picked < rows.Count)
            {
                rows[picked].Picked = true;
            }
            Notify(nameof(Picked));
            Notify(nameof(PickedRow));
        }
    }

    /// What shows when nothing is listed.
    public string EmptyText => model.Phase != Phase.Unlocked ? ""
        : query.Trim().Length == 0 ? "No logins yet."
        : "No logins match.";

    public void Move(int step) => Picked = picked + step;

    /// Starts afresh, as Spotlight does: nothing typed, the first login picked.
    public void Reset()
    {
        query = "";
        Notify(nameof(Query));
        Refresh(pickFirst: true);
    }

    /// Searches again: before anything is typed, the logins copied lately come first, under
    /// Recent, then the rest, so Enter copies the last one again.
    public void Refresh(bool pickFirst = false)
    {
        var keep = PickedRow?.Item.Id;
        var found = model.Phase == Phase.Unlocked ? model.QuickSearch(query, limit) : [];
        var recent = model.Phase == Phase.Unlocked && query.Trim().Length == 0 ? model.RecentItems : [];
        var recentIds = recent.Select(item => item.Id).ToHashSet();
        var listed = recent.Concat(found.Where(item => !recentIds.Contains(item.Id))).ToList();
        var currentQuery = query;
        rows = [.. listed.Select((item, rowIndex) => new QuickRow(item, model.RowFor(item), currentQuery,
            recent.Count == 0 ? null : rowIndex == 0 ? "Recent" : rowIndex == recent.Count ? "All logins" : null, rowIndex))];
        ShowCopied();
        Notify(nameof(Rows));
        Notify(nameof(EmptyText));
        var index = 0;
        if (!pickFirst && keep is not null)
        {
            for (var i = 0; i < rows.Count; i++)
            {
                if (rows[i].Item.Id == keep)
                {
                    index = i;
                    break;
                }
            }
        }
        picked = rows.Count;
        Picked = index;
    }

    /// The row of what was just copied says so, with the seconds until it clears.
    public void ShowCopied()
    {
        foreach (var row in rows)
        {
            row.Copied = model.CopiedText(row.Item);
        }
    }

    public event PropertyChangedEventHandler? PropertyChanged;

    private void Notify(string name) => PropertyChanged?.Invoke(this, new PropertyChangedEventArgs(name));
}

/// Text in runs, some bold, for a TextBlock: `local:Runs.Text="{Binding Found.Name}"`.
internal static class Runs
{
    public static readonly DependencyProperty TextProperty = DependencyProperty.RegisterAttached(
        "Text", typeof(IReadOnlyList<TextRun>), typeof(Runs), new PropertyMetadata(null, TextChanged));

    public static IReadOnlyList<TextRun>? GetText(DependencyObject element) => (IReadOnlyList<TextRun>?)element.GetValue(TextProperty);

    public static void SetText(DependencyObject element, IReadOnlyList<TextRun>? value) => element.SetValue(TextProperty, value);

    private static void TextChanged(DependencyObject element, DependencyPropertyChangedEventArgs e)
    {
        if (element is not TextBlock block)
        {
            return;
        }
        block.Inlines.Clear();
        foreach (var run in (IReadOnlyList<TextRun>?)e.NewValue ?? [])
        {
            block.Inlines.Add(new Run(run.Text) { FontWeight = run.Bold ? FontWeights.Bold : FontWeights.Normal });
        }
    }
}

/// What the keys do, drawn as keycaps, as PowerToys Run and Command Palette show them.
internal static class KeyHints
{
    public static void Show(Panel panel, IEnumerable<(string[] Keys, string Label)> hints, double gap = 14)
    {
        panel.Children.Clear();
        var first = true;
        foreach (var (keys, label) in hints)
        {
            for (var index = 0; index < keys.Length; index++)
            {
                var cap = new Border
                {
                    CornerRadius = new CornerRadius(3),
                    BorderThickness = new Thickness(1),
                    Padding = new Thickness(4, 0, 4, 1),
                    Margin = new Thickness(index == 0 && !first ? gap : index == 0 ? 0 : 3, 0, 0, 0),
                    VerticalAlignment = VerticalAlignment.Center,
                    Child = new TextBlock { Text = keys[index], FontSize = 11 },
                };
                cap.SetResourceReference(Border.BackgroundProperty, "ControlFillColorDefaultBrush");
                cap.SetResourceReference(Border.BorderBrushProperty, "ControlStrokeColorDefaultBrush");
                ((TextBlock)cap.Child).SetResourceReference(TextBlock.ForegroundProperty, "TextFillColorSecondaryBrush");
                panel.Children.Add(cap);
            }
            var text = new TextBlock { Text = label, FontSize = 11, Margin = new Thickness(5, 0, 0, 0), VerticalAlignment = VerticalAlignment.Center };
            text.SetResourceReference(TextBlock.ForegroundProperty, "TextFillColorSecondaryBrush");
            panel.Children.Add(text);
            first = false;
        }
    }
}
