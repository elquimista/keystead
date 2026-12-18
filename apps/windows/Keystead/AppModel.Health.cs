using Keystead.Core;

namespace Keystead;

/// To change and Password health, as on the Mac: the passwords that people who lost access
/// may still know, and those of the logins you can change that are weak, reused or over a
/// year old. Each login on them says so on its page, with Change password, Keep it (To
/// change) and Ignore (Password health).
internal sealed partial class AppModel
{
    /// Who lost access to which logins you can change, by login, from the last sync.
    private Dictionary<string, ToChange[]> toChangeByItem = [];
    /// The last check, run after unlocking and each reload; null until the first is done.
    private PasswordHealth? health;
    private Dictionary<string, HealthLogin> healthByItem = [];
    /// The source a check is running on, if one is.
    private ILoginSource? checkingFrom;
    /// Something changed what the check running would find, so it runs again when it's done.
    private bool healthAgain;
    /// The only check so far failed, so Password health can't say it's checking.
    private bool healthFailed;

    /// The navigation pane's counts, the same objects across syncs.
    private readonly NavCount toChangeCount = new();
    private readonly NavCount healthCount = new();

    public bool IsToChangePage => section?.Kind == NavKind.ToChange;
    public bool IsHealthPage => section?.Kind == NavKind.Health;
    /// How many logins are on To change, and how many on Password health with something
    /// wrong you don't ignore: their counts in the navigation pane.
    public int ToChangeCount => toChangeCount.Value;
    public int HealthCount => healthCount.Value;

    private bool showsIgnoredHealth;
    /// Whether Password health shows the logins whose every problem you ignore, in their
    /// folded group at the end of its list.
    public bool ShowsIgnoredHealth
    {
        get => showsIgnoredHealth;
        set
        {
            if (showsIgnoredHealth != value)
            {
                Set(ref showsIgnoredHealth, value);
                ShowListRows();
            }
        }
    }

    private PasswordWarning? warning;
    /// What's wrong with the selected login's password, if anything you don't ignore.
    public PasswordWarning? Warning
    {
        get => warning;
        private set => Set(ref warning, value);
    }

    private string ignoredHealthNote = "";
    /// The grey note while you ignore what Password health found wrong with the selected
    /// login's password.
    public string IgnoredHealthNote
    {
        get => ignoredHealthNote;
        private set => Set(ref ignoredHealthNote, value);
    }

    private string listAbout = "";
    /// What To change and Password health are for, under the list's title while it has
    /// logins; each login's page says what's wrong with it.
    public string ListAbout
    {
        get => listAbout;
        private set => Set(ref listAbout, value);
    }

    /// Who lost access to this login while its password stayed the same, most recent first.
    public ToChange[] ToChangeFor(ItemSummary item) => toChangeByItem.GetValueOrDefault(item.Id, []);

    /// What's wrong with this login's password, from the last check, ignored or not.
    public HealthLogin? HealthFor(ItemSummary item) => healthByItem.GetValueOrDefault(item.Id);

    private void SetToChange(ToChange[] rows)
    {
        toChangeByItem = rows.GroupBy(row => row.ItemId).ToDictionary(group => group.Key, group => group.ToArray());
        toChangeCount.Value = toChangeByItem.Count;
        Notify(nameof(ToChangeCount));
    }

    private void SetHealth(PasswordHealth? found)
    {
        health = found;
        healthByItem = [];
        foreach (var login in found?.Logins ?? [])
        {
            healthByItem.TryAdd(login.ItemId, login);
        }
        healthCount.Value = found?.Logins.Count(login => Unignored(login).Length > 0) ?? 0;
        Notify(nameof(HealthCount));
        if (IsHealthPage)
        {
            Refilter();
        }
        ShowWarning();
    }

    /// Checks the passwords of the logins you can change: weak, reused or over a year old.
    /// They're opened in memory on this PC, and nothing about them is kept. `quietly`, as
    /// after unlocking or a sync, a failure (such as being offline) keeps the last check
    /// without saying so; Password health says. With one running already, it runs again
    /// once that's done, as what it read may have changed: the task returned ends then.
    public Task CheckHealthAsync(bool quietly)
    {
        if (source is not { } from)
        {
            return Task.CompletedTask;
        }
        if (checkingFrom == from && healthCheck is { } running)
        {
            healthAgain = true;
            return running;
        }
        checkingFrom = from;
        healthCheck = RunHealthChecksAsync(from, quietly);
        return healthCheck;
    }

    /// The check running, if one is.
    private Task? healthCheck;

    private async Task RunHealthChecksAsync(ILoginSource from, bool quietly)
    {
        try
        {
            do
            {
                healthAgain = false;
                PasswordHealth found;
                try
                {
                    found = await Task.Run(from.PasswordHealth);
                }
                catch (Exception error)
                {
                    if (source == from)
                    {
                        healthFailed = health is null;
                        if (!quietly)
                        {
                            Message = $"Couldn't check the passwords ({Describe(error)}).";
                        }
                        if (IsHealthPage)
                        {
                            Refilter();
                        }
                    }
                    return;
                }
                if (source != from)
                {
                    return;
                }
                healthFailed = false;
                SetHealth(found);
            }
            while (healthAgain);
        }
        finally
        {
            if (checkingFrom == from)
            {
                checkingFrom = null;
                healthCheck = null;
            }
        }
    }

    /// Ignores what Password health finds wrong with the selected login's password now, on
    /// each of your devices, whatever its password is from then on: it goes to Ignored at
    /// the end of the list, out of the count. A new kind of problem brings it back.
    public async Task IgnoreHealthAsync()
    {
        if (selected?.Item is not { } item || !healthByItem.TryGetValue(item.Id, out var entry))
        {
            return;
        }
        var problems = Unignored(entry);
        if (problems.Length > 0)
        {
            await ChangeIgnoredAsync(item, [.. entry.Ignored, .. problems], from => from.IgnoreHealth(item.Id, problems));
        }
    }

    /// Warns about the selected login's password in Password health again.
    public async Task StopIgnoringHealthAsync()
    {
        if (selected?.Item is { } item)
        {
            await ChangeIgnoredAsync(item, [], from => from.StopIgnoringHealth(item.Id));
        }
    }

    /// Shows the login's findings as ignored or not at once, then saves that; puts them back
    /// if it can't be saved.
    private async Task ChangeIgnoredAsync(ItemSummary item, HealthProblem[] ignored, Func<ILoginSource, SettingsSaved> save)
    {
        if (source is not { } from || !healthByItem.TryGetValue(item.Id, out var entry))
        {
            return;
        }
        var before = entry.Ignored;
        ShowIgnored(item.Id, ignored);
        try
        {
            var saved = await Task.Run(() => save(from));
            if (source != from)
            {
                return;
            }
            if (health is { } now && saved != SettingsSaved.Later)
            {
                health = now with { IgnoredOnlyHere = saved == SettingsSaved.OnlyHere };
                ShowWarning();
            }
        }
        catch (Exception error)
        {
            if (source == from)
            {
                ShowIgnored(item.Id, before);
                Message = Describe(error);
            }
            return;
        }
        // A check that ran meanwhile may have found what was there before.
        if (checkingFrom == from)
        {
            healthAgain = true;
        }
    }

    private void ShowIgnored(string itemId, HealthProblem[] ignored)
    {
        if (health is { } now)
        {
            SetHealth(now with
            {
                Logins = [.. now.Logins.Select(login => login.ItemId == itemId ? login with { Ignored = ignored } : login)],
            });
        }
    }

    /// Takes the selected login off To change without changing its password, for everyone
    /// listed on it.
    public async Task KeepPasswordAsync()
    {
        if (selected?.Item is not { } item || source is not { } from
            || !toChangeByItem.TryGetValue(item.Id, out var entries))
        {
            return;
        }
        try
        {
            var left = await Task.Run(() =>
            {
                foreach (var entry in entries)
                {
                    from.DismissToChange(entry.ItemId, entry.UserId);
                }
                return from.ToChange();
            });
            if (source != from)
            {
                return;
            }
            SetToChange(left);
            if (IsToChangePage)
            {
                Refilter();
            }
            ShowWarning();
        }
        catch (Exception error)
        {
            Message = Describe(error);
        }
    }

    /// Edits the selected login in place, its password ready to type over or generate.
    public Task ChangePasswordAsync() => EditAsync(focusPassword: true);

    /// What the selected login's page says about its password, under its name.
    private void ShowWarning()
    {
        if (selected?.Item is not { } item || item.Id == LoginEditor.NewLoginId)
        {
            Warning = null;
            IgnoredHealthNote = "";
            return;
        }
        var word = PasswordWord(item);
        var exposures = ToChangeFor(item);
        var entry = HealthFor(item);
        var problems = entry is null ? [] : Unignored(entry);
        if (exposures.Length > 0 || problems.Length > 0)
        {
            var names = Joined([.. exposures.Select(exposure => exposure.UserName)]);
            var parts = new List<WarningPart>();
            void Sentence(string text) => parts.Add(new((parts.Count > 0 ? " " : "") + text));
            if (exposures.Length > 0)
            {
                Sentence($"{names} could see it until losing access on {Day(exposures[0].Since)}.");
            }
            if (entry is not null && problems.Length > 0)
            {
                if (exposures.Length > 0)
                {
                    Sentence($"It's also {Adjectives(problems)}.");
                }
                if (problems.Contains(HealthProblem.Reused))
                {
                    // Each login sharing it links to it.
                    Sentence("Same password as ");
                    var count = Math.Min(entry.ReusedWith.Length, entry.ReusedIds.Length);
                    for (var index = 0; index < count; index++)
                    {
                        if (index > 0)
                        {
                            parts.Add(new(index == count - 1 ? " and " : ", "));
                        }
                        parts.Add(new(entry.ReusedWith[index], entry.ReusedIds[index]));
                    }
                    parts.Add(new("."));
                }
                if (problems.Contains(HealthProblem.Old) && entry.OldSince is { } since)
                {
                    Sentence($"Set on {Day(since)}.");
                }
            }
            Sentence("Change it at the website, then save it here.");
            Warning = new(
                exposures.Length > 0 ? $"{names} may still know this {word}" : $"This {word} is {Adjectives(problems)}",
                parts, CanKeep: exposures.Length > 0, CanIgnore: problems.Length > 0,
                IgnoreTip: $"Stop warning that this {word} is {Adjectives(problems)}, on each of your devices");
        }
        else
        {
            Warning = null;
        }
        IgnoredHealthNote = entry is { Ignored.Length: > 0 }
            ? $"You’re ignoring that this {word} is {Adjectives(entry.Ignored)}."
                + (health?.IgnoredOnlyHere == true ? " Only on this PC until your server is on 0.24.0." : "")
            : "";
    }

    /// What the list says about a login on To change or Password health, and the rest: who
    /// lost access, under its name; or what's wrong with its password, beside it.
    private void ShowRowFor(LoginRow row, NavKind kind)
    {
        if (kind == NavKind.ToChange && toChangeByItem.TryGetValue(row.Id, out var entries))
        {
            row.ShowFor($"{Joined([.. entries.Select(entry => entry.UserName)])} lost access on {Day(entries[0].Since)}",
                "", null, ignored: false);
        }
        else if (kind == NavKind.Health && healthByItem.TryGetValue(row.Id, out var entry))
        {
            var unignored = Unignored(entry);
            var ignored = unignored.Length == 0;
            row.ShowFor(RowDetail(row.Item, kind),
                ignored ? "Ignored: " + Short(entry.Ignored).ToLowerInvariant() : Short(unignored),
                HealthTip(entry, ignored ? entry.Ignored : unignored), ignored);
        }
        else
        {
            row.ShowFor(RowDetail(row.Item, kind), "", null, ignored: false);
        }
    }

    /// A row's second line, as the Mac's lists have it: an archived login's why and when;
    /// otherwise how it signs in, if not with a password, its username and, outside a
    /// folder's own list, where it lives. Null for the row's own line, as in a folder.
    private string? RowDetail(ItemSummary item, NavKind kind)
    {
        if (kind == NavKind.Archive || item.ArchivedAt is not null)
        {
            var when = item.ArchivedAt is { } at ? $"Archived {Day(at)}" : "";
            return string.Join(" · ", new[] { item.ArchiveReason, when }.Where(part => part.Length > 0));
        }
        if (kind == NavKind.Folder && severalFolders.Count < 2)
        {
            return null;
        }
        return string.Join(" · ", new[] { item.SignInName, item.Username, SearchHighlight.Place(item) }.Where(part => part.Length > 0));
    }

    /// What To change and Password health say with nothing on them, and above their logins.
    private (string Empty, string About) HealthTexts(NavKind kind) => kind switch
    {
        NavKind.ToChange => (
            "All clear. When someone loses access, the passwords they could see show up here.",
            "People who lost access may still know these passwords."),
        NavKind.Health => (
            health is null ? (healthFailed ? "Couldn't check the passwords." : "Checking passwords…")
                : health.Logins.Length == 0 ? "All healthy. " + Checked(health.Checked)
                : "All healthy. " + CheckedIgnoring(health.Checked),
            "These logins you can change have a password that's easy to guess, used for other logins too, "
                + "or unchanged for over a year."
                + (health?.AgesKnown == false ? " Old ones show once your server is on 0.13.0." : "")),
        _ => ("", ""),
    };

    /// What Password health checked, when it found nothing.
    private static string Checked(uint count) => count switch
    {
        0 => "You have no logins you can change yet.",
        1 => "Checked the login you can change: its password isn't weak, reused or old.",
        _ => $"Checked the {count:N0} logins you can change: none has a weak, reused or old password.",
    };

    /// What Password health checked, when all it found is what you ignore.
    private static string CheckedIgnoring(uint count) => count == 1
        ? "Checked the login you can change: you ignore what's wrong with its password."
        : $"Checked the {count:N0} logins you can change: the only problems are ones you ignore.";

    private void ForgetHealth()
    {
        SetToChange([]);
        health = null;
        healthByItem = [];
        healthCount.Value = 0;
        healthAgain = false;
        healthFailed = false;
        ShowsIgnoredHealth = false;
        Warning = null;
        IgnoredHealthNote = "";
        ListAbout = "";
    }

    /// What Password health found wrong with this login's password, ignored or not.
    internal static HealthProblem[] Problems(HealthLogin entry)
    {
        var problems = new List<HealthProblem>();
        if (entry.Weak)
        {
            problems.Add(HealthProblem.Weak);
        }
        if (entry.ReusedWith.Length > 0)
        {
            problems.Add(HealthProblem.Reused);
        }
        if (entry.OldSince is not null)
        {
            problems.Add(HealthProblem.Old);
        }
        return [.. problems];
    }

    /// What it found that you don't ignore.
    internal static HealthProblem[] Unignored(HealthLogin entry) =>
        [.. Problems(entry).Where(problem => !entry.Ignored.Contains(problem))];

    /// "weak, reused and over a year old"
    internal static string Adjectives(IEnumerable<HealthProblem> problems) => Joined([.. problems.Select(problem => problem switch
    {
        HealthProblem.Weak => "weak",
        HealthProblem.Reused => "reused",
        _ => "over a year old",
    })]);

    /// "Weak, reused, old", beside a row's name.
    internal static string Short(IEnumerable<HealthProblem> problems)
    {
        var words = string.Join(", ", problems.Select(problem => problem switch
        {
            HealthProblem.Weak => "weak",
            HealthProblem.Reused => "reused",
            _ => "old",
        }));
        return words.Length == 0 ? "" : char.ToUpperInvariant(words[0]) + words[1..];
    }

    /// The row's tooltip, for some of what was found: "Easy to guess. Same as GitHub (Work)
    /// and Mail. Set on 3/3/2025."
    private static string HealthTip(HealthLogin entry, HealthProblem[] problems)
    {
        var sentences = new List<string>();
        if (problems.Contains(HealthProblem.Weak))
        {
            sentences.Add("Easy to guess.");
        }
        if (problems.Contains(HealthProblem.Reused))
        {
            sentences.Add($"Same as {Joined(entry.ReusedWith)}.");
        }
        if (problems.Contains(HealthProblem.Old) && entry.OldSince is { } since)
        {
            sentences.Add($"Set on {Day(since)}.");
        }
        return string.Join(" ", sentences);
    }
}

/// What's wrong with a login's password: who may still know it, and what Password health
/// found, in sentences in which the logins sharing it link to them.
internal sealed record PasswordWarning(
    string Title, IReadOnlyList<WarningPart> Details, bool CanKeep, bool CanIgnore, string IgnoreTip);

/// A piece of a warning's text; with a login's id, a link that shows that login.
internal sealed record WarningPart(string Text, string? Login = null);
