using System.ComponentModel;
using System.Globalization;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Media;
using System.Windows.Threading;
using Keystead.Core;

namespace Keystead;

/// A version in History's list: when it was saved, what it changed, and who saved it.
internal sealed class HistoryEntryRow(HistoryEntry entry)
{
    public HistoryEntry Entry { get; } = entry;
    public ulong Version => Entry.Version;
    public string Title => Entry.Current ? "Now" : Day(Entry);
    public string Detail => Changes(Entry);

    public override string ToString() => Spoken.Join(Title, Entry.Author, Detail);
    public double Opacity => Entry.Readable ? 1 : 0.5;
    public string Initials { get; } = string.Concat(entry.Author
        .Split(' ', StringSplitOptions.RemoveEmptyEntries)
        .Take(2)
        .Select(word => char.ToUpper(word[0], CultureInfo.CurrentCulture)));
    public string Tip => $"Saved by {Entry.Author}";
    /// Their picture, or null for their initials.
    public System.Windows.Media.ImageSource? Picture { get; init; }

    /// "12/11/2026", or its version number when the server didn't say (before 0.7.0).
    private static string Day(HistoryEntry entry) =>
        entry.SavedAt is { } at ? AppModel.Day(at) : $"Version {entry.Version}";

    /// "Mo Chen · 12/11/2026 5:26 PM · Version 4".
    public string Saved => string.Join(" · ", new[]
    {
        Entry.Author,
        Entry.SavedAt is { } at ? $"{DateTimeOffset.FromUnixTimeSeconds(at).LocalDateTime:g}" : null,
        $"Version {Entry.Version}",
    }.OfType<string>());

    /// "Changed the password and notes", as the Mac says it.
    public static string Changes(HistoryEntry entry)
    {
        if (!entry.Readable)
        {
            return "From before it was shared with you";
        }
        if (entry.Changes.SequenceEqual(["created"]))
        {
            return "Created";
        }
        return entry.Changes.Length == 0 ? "Shared or moved" : "Changed the " + AppModel.Joined(entry.Changes);
    }
}

/// A field of the version picked in History, laid out as the login's page lays it out and
/// hidden as there, marked if that version changed it.
internal sealed class HistoryField(string label, string value, bool changed) : INotifyPropertyChanged
{
    public event PropertyChangedEventHandler? PropertyChanged;

    public string Label { get; } = label;
    public string Value { get; } = value;
    public bool Changed { get; } = changed;
    public bool IsSecret { get; init; }

    public override string ToString() => Spoken.Join(Label, IsSecret ? null : Value, Changed ? "changed" : null);
    /// A custom field's name, whole, for its label's tooltip: a long one ends in … on its line.
    public string? LabelTip { get; init; }
    public bool IsMono { get; init; }
    public bool IsMultiline { get; init; }
    /// What a copy says it copied, such as "the password from version 4"; null for no Copy.
    public string? CopyWhat { get; init; }
    public bool First { get; set; }

    private bool shown;
    public bool Shown
    {
        get => shown;
        set
        {
            shown = value;
            foreach (var name in new[] { nameof(ShownValue), nameof(ValueOpacity), nameof(RevealGlyph), nameof(RevealTip) })
            {
                PropertyChanged?.Invoke(this, new PropertyChangedEventArgs(name));
            }
        }
    }

    public string ShownValue => IsSecret && !Shown ? "••••••••••••" : Value.Length == 0 ? "None" : Value;
    /// "None" is greyed, as the Mac greys it.
    public double ValueOpacity => (!IsSecret || Shown) && Value.Length == 0 ? 0.55 : 1;
    public FontFamily ValueFont => IsMono ? MonoFont : SystemFonts.MessageFontFamily;
    public TextWrapping Wrapping => IsMultiline ? TextWrapping.Wrap : TextWrapping.NoWrap;
    public TextTrimming Trimming => IsMultiline ? TextTrimming.None : TextTrimming.CharacterEllipsis;
    public Thickness DividerThickness => First ? new Thickness(0) : new Thickness(0, 1, 0, 0);
    public Visibility ChangedVisibility => Changed ? Visibility.Visible : Visibility.Collapsed;
    public Visibility RevealVisibility => IsSecret ? Visibility.Visible : Visibility.Collapsed;
    public Visibility CopyVisibility => CopyWhat is not null && Value.Length > 0 ? Visibility.Visible : Visibility.Collapsed;
    public string RevealGlyph => Shown ? "" : "";
    public string RevealTip => Shown ? $"Hide {Label.ToLowerInvariant()}" : $"Show {Label.ToLowerInvariant()}";
    public string CopyTip => IsSecret ? "Copy, cleared after 30 seconds" : "Copy";

    private static readonly FontFamily MonoFont = new("Consolas");
}

/// History…: a login's versions on the left, newest first, and every field of the one picked
/// on the right, as the Mac's History sheet shows them. Restore this version… brings the one
/// picked back as a new version.
public partial class MainWindow
{
    private ItemSummary? historyItem;
    private HistoryEntryRow[] historyRows = [];
    private bool historyRestoring;

    private async void HistoryClicked(object sender, RoutedEventArgs e) => await ShowHistoryAsync();

    private async Task ShowHistoryAsync()
    {
        if (model.IsEditing || model.Selected?.Item is not { } item || !AppModel.CanSeeHistory(item)
            || asking is not null || model.Phase != Phase.Unlocked)
        {
            return;
        }
        historyItem = item;
        historyRows = [];
        historyRestoring = false;
        HistoryTitle.Text = $"History of “{item.Name}”";
        HistoryList.ItemsSource = null;
        ClearHistoryVersion();
        HistoryProblem.Visibility = Visibility.Collapsed;
        HistoryLoadProblem.Visibility = Visibility.Collapsed;
        HistoryBody.Visibility = Visibility.Collapsed;
        HistoryLoading.Visibility = Visibility.Visible;
        HistoryOverlay.Visibility = Visibility.Visible;
        ShowHistoryButtons();
        _ = Dispatcher.BeginInvoke(DispatcherPriority.Input, () => HistoryDoneButton.Focus());
        HistoryEntry[] entries;
        try
        {
            entries = await model.HistoryAsync(item);
        }
        catch (Exception error)
        {
            if (historyItem == item)
            {
                HistoryLoading.Visibility = Visibility.Collapsed;
                HistoryLoadProblem.Text = AppModel.Describe(error);
                HistoryLoadProblem.Visibility = Visibility.Visible;
            }
            return;
        }
        if (historyItem != item)
        {
            return;
        }
        historyRows = entries.Select(entry => new HistoryEntryRow(entry) { Picture = model.PictureNamed(entry.Author) }).ToArray();
        HistoryLoading.Visibility = Visibility.Collapsed;
        HistoryBody.Visibility = Visibility.Visible;
        HistoryList.ItemsSource = historyRows;
        // The version before the current one, the likeliest to look at; or the only one.
        HistoryList.SelectedItem = historyRows.FirstOrDefault(row => !row.Entry.Current && row.Entry.Readable)
            ?? historyRows.FirstOrDefault();
        _ = Dispatcher.BeginInvoke(DispatcherPriority.Input, () =>
        {
            if (HistoryList.ItemContainerGenerator.ContainerFromItem(HistoryList.SelectedItem) is ListViewItem picked)
            {
                picked.Focus();
            }
        });
    }

    private HistoryEntryRow? PickedVersion => HistoryList.SelectedItem as HistoryEntryRow;

    private void ShowHistoryButtons()
    {
        var picked = PickedVersion?.Entry;
        HistoryRestoreButton.IsEnabled = !historyRestoring && picked is { Readable: true, Current: false };
        HistoryBar.Visibility = Visible(historyRestoring);
        HistoryStatus.Visibility = Visible(historyRestoring);
    }

    /// Opens the version picked, forgetting what was shown of the one before.
    private async void HistoryVersionPicked(object sender, SelectionChangedEventArgs e)
    {
        ClearHistoryVersion();
        HistoryProblem.Visibility = Visibility.Collapsed;
        ShowHistoryButtons();
        if (PickedVersion is not { } row || historyItem is not { } item)
        {
            return;
        }
        if (!row.Entry.Readable)
        {
            HistoryLocked.Visibility = Visibility.Visible;
            return;
        }
        HistoryOpening.Visibility = Visibility.Visible;
        HistoryVersion version;
        try
        {
            version = await model.HistoryVersionAsync(item, row.Version);
        }
        catch (Exception error)
        {
            if (PickedVersion == row && historyItem == item)
            {
                HistoryOpening.Visibility = Visibility.Collapsed;
                HistoryOpenProblem.Text = AppModel.Describe(error);
                HistoryOpenProblem.Visibility = Visibility.Visible;
            }
            return;
        }
        if (PickedVersion != row || historyItem != item)
        {
            return;
        }
        HistoryOpening.Visibility = Visibility.Collapsed;
        HistoryHeading.Text = row.Entry.Current ? "As it is now" : HistoryEntryRow.Changes(row.Entry);
        HistorySaved.Text = row.Saved;
        var fields = Fields(row.Entry, version);
        HistoryFields.ItemsSource = fields;
        HistoryFieldsScroll.Visibility = Visibility.Visible;
        HistoryFieldsScroll.ScrollToTop();
        // What this version changed in view, wherever it is on the page.
        var first = fields.FindIndex(field => field.Changed);
        if (first > 0)
        {
            _ = Dispatcher.BeginInvoke(DispatcherPriority.Loaded, () =>
                (HistoryFields.ItemContainerGenerator.ContainerFromIndex(first) as FrameworkElement)?.BringIntoView());
        }
    }

    /// Nothing on the right: the version shown before, and its secrets, are forgotten.
    private void ClearHistoryVersion()
    {
        HistoryFields.ItemsSource = null;
        HistoryOpenProblem.Visibility = Visibility.Collapsed;
        HistoryLocked.Visibility = Visibility.Collapsed;
        HistoryFieldsScroll.Visibility = Visibility.Collapsed;
        HistoryOpening.Visibility = Visibility.Collapsed;
    }

    /// The version's fields in the order the login's page shows them. A field empty in this
    /// version shows only if this version emptied it.
    private static List<HistoryField> Fields(HistoryEntry entry, HistoryVersion version)
    {
        var changed = entry.Changes.ToHashSet();
        var of = $"from version {entry.Version}";
        var fields = new List<HistoryField> { new("Name", version.Name, changed.Contains("name")) };
        if (version.Archived || changed.Contains("archived"))
        {
            fields.Add(new("Archived",
                version.Archived ? (version.ArchiveReason.Length > 0 ? version.ArchiveReason : "Yes") : "No",
                changed.Contains("archived")));
        }
        if (version.SignIn.Length > 0 || changed.Contains("sign-in"))
        {
            fields.Add(new("Signs in with", version.SignIn.Length > 0 ? version.SignInName : "Password",
                changed.Contains("sign-in")));
        }
        if (version.Username.Length > 0 || changed.Contains("username"))
        {
            var label = version.SignIn.Length == 0 ? "Username" : version.SignIn == "email" ? "Email" : "Account";
            fields.Add(new(label, version.Username, changed.Contains("username"))
            {
                CopyWhat = $"the {label.ToLower(CultureInfo.CurrentCulture)} {of}",
            });
        }
        if (version.SignIn.Length == 0)
        {
            var word = version.PasswordLabel.Length > 0 ? version.PasswordLabel : "Password";
            fields.Add(new(word, version.Password, changed.Contains("password") || changed.Contains("password's name"))
            {
                IsSecret = true,
                IsMono = true,
                CopyWhat = $"the {word.ToLower(CultureInfo.CurrentCulture)} {of}",
            });
        }
        if (version.HasOneTimeCode || changed.Contains("one-time code"))
        {
            fields.Add(new("One-time code", version.HasOneTimeCode ? "Set up" : "None", changed.Contains("one-time code")));
        }
        if (version.Url.Length > 0 || changed.Contains("website"))
        {
            fields.Add(new("Website", version.Url, changed.Contains("website")));
        }
        // Each as it was then: hidden, in the password's typewriter font, or shown as the
        // username is.
        foreach (var field in version.Fields)
        {
            fields.Add(new(field.Name, field.Value, changed.Contains("custom fields"))
            {
                IsSecret = field.Hidden,
                IsMono = field.Hidden,
                LabelTip = field.Name,
                CopyWhat = $"{field.Name} {of}",
            });
        }
        if (version.Description.Length > 0 || changed.Contains("description"))
        {
            fields.Add(new("Description", version.Description, changed.Contains("description")) { IsMultiline = true });
        }
        fields.Add(new("Notes", version.Notes, changed.Contains("notes")) { IsSecret = true, IsMultiline = true });
        fields[0].First = true;
        return fields;
    }

    private void HistoryRevealClicked(object sender, RoutedEventArgs e)
    {
        if ((sender as FrameworkElement)?.DataContext is HistoryField { IsSecret: true } field)
        {
            field.Shown = !field.Shown;
        }
    }

    private async void HistoryCopyClicked(object sender, RoutedEventArgs e)
    {
        if ((sender as FrameworkElement)?.DataContext is HistoryField { CopyWhat: { } what } field && historyItem is { } item)
        {
            var problem = await model.CopyFromHistoryAsync(field.Value, what, item, field.IsSecret);
            if (historyItem == item && !historyRestoring)
            {
                HistoryProblem.Text = problem ?? "";
                HistoryProblem.Visibility = Visible(!string.IsNullOrEmpty(problem));
            }
        }
    }

    /// Asks first, then restores the version picked and closes, as the Mac's sheet does: the
    /// login's page shows it. If someone saved another version first, nothing was saved, and
    /// the window says so. If it fails, the dialog stays, saying why.
    private async void HistoryRestoreClicked(object sender, RoutedEventArgs e) => await RestorePickedAsync();

    private async Task RestorePickedAsync()
    {
        if (PickedVersion is not { Entry: { Readable: true, Current: false } } row || historyItem is not { } item
            || historyRestoring)
        {
            return;
        }
        var answer = await AskAsync(
            $"Restore version {row.Version}?",
            "Everything in it, from its name to its notes, becomes the login's current fields, as a new version. "
                + "Who has the login stays the same.",
            ["Restore", "Cancel"]);
        if (answer != 0 || historyItem != item || PickedVersion != row)
        {
            return;
        }
        historyRestoring = true;
        HistoryStatus.Text = $"Restoring version {row.Version}…";
        HistoryProblem.Visibility = Visibility.Collapsed;
        ShowHistoryButtons();
        try
        {
            var conflict = await model.RestoreVersionAsync(item, row.Version);
            if (historyItem == item)
            {
                CloseHistory();
            }
            if (conflict is not null)
            {
                model.Message = conflict;
            }
        }
        catch (Exception error)
        {
            if (historyItem == item)
            {
                HistoryProblem.Text = AppModel.Describe(error);
                HistoryProblem.Visibility = Visibility.Visible;
            }
        }
        finally
        {
            historyRestoring = false;
            if (historyItem == item)
            {
                ShowHistoryButtons();
            }
        }
    }

    private void HistoryDoneClicked(object sender, RoutedEventArgs e) => CloseHistory();

    /// Closes History, forgetting the version shown and its secrets.
    private void CloseHistory()
    {
        if (HistoryOverlay.Visibility != Visibility.Visible)
        {
            return;
        }
        historyItem = null;
        historyRows = [];
        HistoryOverlay.Visibility = Visibility.Collapsed;
        HistoryList.ItemsSource = null;
        HistoryFields.ItemsSource = null;
        LoginList.Focus();
    }

    /// Escape and Enter close it, as Done does; nothing behind it acts.
    private bool HistoryKeyPressed(KeyEventArgs e)
    {
        if (HistoryOverlay.Visibility != Visibility.Visible)
        {
            return false;
        }
        if (e.Key == Key.Escape || (e.Key == Key.Enter && Keyboard.FocusedElement is not Button))
        {
            CloseHistory();
            e.Handled = true;
        }
        return true;
    }

#if DEBUG
    /// History for `--snapshot`: `history` (with `select=<login>`), and with it `pick=<version>`,
    /// `historyreveal` (its secrets shown) or `ask=restore`.
    internal async Task ShowDemoHistoryAsync(string[] options)
    {
        await ShowHistoryAsync();
        if (options.FirstOrDefault(option => option.StartsWith("pick=", StringComparison.Ordinal)) is { } pick)
        {
            HistoryList.SelectedItem = historyRows.FirstOrDefault(row => row.Version.ToString(CultureInfo.InvariantCulture) == pick[5..]);
        }
        await Task.Delay(200);
        if (options.Contains("historyreveal") && HistoryFields.ItemsSource is List<HistoryField> fields)
        {
            foreach (var field in fields.Where(field => field.IsSecret))
            {
                field.Shown = true;
            }
        }
        if (options.Contains("ask=restore"))
        {
            _ = RestorePickedAsync();
        }
        await Task.Delay(200);
        UpdateLayout();
    }
#endif
}
