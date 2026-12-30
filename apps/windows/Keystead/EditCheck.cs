#if DEBUG
using System.IO;
using System.Runtime.InteropServices;
using System.Windows;
using System.Windows.Input;
using System.Windows.Threading;
using Keystead.Core;

namespace Keystead;

/// `Keystead.exe --editcheck` (Debug builds): drives the window's model through To change
/// and Password health, then adding, editing, moving, archiving and deleting logins on the
/// demo's made-up ones, recovering one and deleting the rest for good in Recently deleted,
/// restoring an earlier version from a login's history, and changing several selected at
/// once, as clicks would, and says what each step did. No window, server or Windows Hello.
internal static class EditCheck
{
    public static async Task<bool> RunAsync(Action<string> report)
    {
        var model = new AppModel();
        await model.ShowDemoAsync();
        var failed = false;
        void Check(bool passed, string what)
        {
            report((passed ? "ok      " : "FAILED  ") + what);
            failed |= !passed;
        }
        LoginRow Row(string name) => model.Rows.First(row => row.Name == name);
        NavEntry Place(NavKind kind) => model.Sections.First(entry => entry.Kind == kind);
        string Said(PasswordWarning? warning) => string.Concat(warning?.Details.Select(part => part.Text) ?? []);

        // To change: Pat Morgan, removed from the team, could see AWS root and Postgres primary.
        await model.CheckHealthAsync(quietly: true);
        Check(model.ToChangeCount == 2 && model.HealthCount == 3, "To change counts 2 logins and Password health 3, beside their names");
        model.Section = Place(NavKind.ToChange);
        Check(model.Rows.Select(row => row.Name).SequenceEqual(["AWS root", "Postgres primary"])
            && model.Rows.All(row => row.Detail.StartsWith("Pat Morgan lost access on ", StringComparison.Ordinal))
            && model.ListAbout == "People who lost access may still know these passwords.",
            "To change lists the logins Pat Morgan could see, saying when they lost access");
        model.Selected = Row("AWS root");
        Check(model.Warning is { Title: "Pat Morgan may still know this password", CanKeep: true, CanIgnore: true }
            && Said(model.Warning).StartsWith("Pat Morgan could see it until losing access on ", StringComparison.Ordinal)
            && Said(model.Warning).Contains("It's also reused and over a year old. Same password as Bank of Example. Set on ")
            && Said(model.Warning).EndsWith("Change it at the website, then save it here.", StringComparison.Ordinal),
            "its page says who may still know the password, and what else is wrong with it");
        var link = model.Warning?.Details.FirstOrDefault(part => part.Login is not null);
        Check(link is { Text: "Bank of Example", Login: "7" }, "the login sharing its password is a link");
        model.ShowLogin(link!.Login!);
        Check(model.Section is { Kind: NavKind.Folder, Folder: "Finance" } && model.Selected?.Name == "Bank of Example",
            "which shows that login where it lives, in Finance, as it isn't on To change");
        model.Section = Place(NavKind.ToChange);
        model.Selected = Row("AWS root");
        await model.KeepPasswordAsync();
        Check(model.Rows.All(row => row.Name != "AWS root") && model.ToChangeCount == 1 && model.Selected?.Name == "Postgres primary",
            "Keep it takes it off To change");
        await model.ChangePasswordAsync();
        Check(model.Editor is { FocusPassword: true, IsNew: false }, "Change password edits it, ready for a new password");
        model.Editor!.Password = PasswordGenerator.Generate();
        Check(await model.SaveAsync() && model.ToChangeCount == 0 && model.ListIsEmpty
            && model.EmptyText.StartsWith("All clear.", StringComparison.Ordinal),
            "a new password takes it off, and To change is all clear");

        // Password health: what's wrong, beside each login; Cloudflare's ignored, folded at the end.
        model.Section = Place(NavKind.Health);
        await model.CheckHealthAsync(quietly: true);
        Check(model.Rows.Select(row => (row.Name, row.Note, row.IsIgnored)).SequenceEqual(
            [("AWS root", "Reused, old", false), ("Bank of Example", "Weak, reused", false), ("Redis", "Weak", false),
             ("Cloudflare", "Ignored: old", true)])
            && model.CountText == "3 logins" && !model.ShowsIgnoredHealth,
            "Password health says what's wrong beside each login, the ignored one folded at the end");
        Check(Row("AWS root").NoteTip?.StartsWith("Same as Bank of Example. Set on ", StringComparison.Ordinal) == true,
            "its tooltip says more");
        model.Selected = Row("AWS root");
        Check(model.Warning is { Title: "This password is reused and over a year old", CanKeep: false, CanIgnore: true }
            && model.IgnoredHealthNote.Length == 0, "AWS root's page says its password is reused and old");
        await model.IgnoreHealthAsync();
        Check(model.HealthCount == 2 && Row("AWS root").IsIgnored && model.Warning is null && model.Selected?.Name == "AWS root"
            && model.IgnoredHealthNote == "You’re ignoring that this password is reused and over a year old."
            && model.Rows.Select(row => row.Name).SequenceEqual(["Bank of Example", "Redis", "AWS root", "Cloudflare"]),
            "Ignore folds it away with Cloudflare, and its page says you ignore it");
        await model.StopIgnoringHealthAsync();
        Check(model.HealthCount == 3 && !Row("AWS root").IsIgnored && model.Warning is not null && model.IgnoredHealthNote.Length == 0,
            "Stop ignoring brings the warning back");
        model.Selected = Row("Redis");
        await model.ChangePasswordAsync();
        model.Editor!.Password = PasswordGenerator.Generate();
        await model.SaveAsync();
        await model.CheckHealthAsync(quietly: true);
        Check(model.HealthCount == 2 && model.Rows.All(row => row.Name != "Redis"), "a new password takes Redis off Password health");
        model.Section = model.Sections.First();

        // A new login: at the top, selected, edited in place; Save adds it, selected.
        var count = model.Rows.Count;
        model.NewLogin();
        await Settle();
        Check(model.Editor is { IsNew: true } && model.Rows[0].Id == LoginEditor.NewLoginId && model.Selected == model.Rows[0],
            "New login: a row at the top, selected and edited");
        Check(model.Editor?.CanSave == false && model.Editor.Footnote is null, "an empty new login can't be saved, and says nothing yet");
        var editor = model.Editor!;
        editor.Name = "Office router";
        editor.Url = "192.168.1.1";
        editor.Password = PasswordGenerator.Generate();
        editor.AddField(new EditedField("Wi-Fi password", "orange-kettle-42"));
        Check(model.Rows[0].Name == "Office router", "its row follows the name typed");
        Check(editor.CanSave, "with a name, it can be saved");
        Check(await model.SaveAsync() && model.Editor is null, "Save adds it");
        Check(model.Rows.Count == count + 1 && model.Selected?.Name == "Office router", "it's listed and selected");

        // Editing: nothing changed can't be saved; a field with a value needs a name.
        model.Selected = Row("Bank of Example");
        await model.EditAsync();
        editor = model.Editor!;
        Check(editor is { IsNew: false, CanSave: false } && editor.Fields.Count == 1, "Edit opens Bank of Example, unchanged");
        editor.AddField(new EditedField("", "1234"));
        Check(!editor.CanSave && editor.Footnote == "Each custom field needs a name.", "an unnamed field with a value stops Save, saying so");
        editor.Fields[^1].Name = "Card PIN";
        editor.Password = "a-better-password-1";
        Check(editor.CanSave && editor.Footnote == "Change it on the website or service too, if you haven't already.",
            "a new password says to change it on the website too");
        editor.SignIn = "email";
        Check(editor.UsernameLabel == "Code or link sent to" && editor.SignInLoginLabel == "Mailbox login",
            "signing in by email asks where the code goes, and for the mailbox's login");
        editor.SignIn = "";
        Check(await model.SaveAsync(), "Save");
        var bank = model.Selected!.Item;
        Check(bank.Fields.SequenceEqual(["PIN", "Card PIN"]), "the new field is saved after the old");

        // A part a login hasn't got takes no room until it's asked for, and then stays, emptied
        // or not; one that says something is there from the start, the notes still hidden.
        model.Selected = Row("AWS root");
        await model.EditAsync();
        var parts = model.Editor!;
        Check(parts is { DescriptionOpen: true, NotesOpen: true, NotesShown: false }, "a description and notes open with their login, the notes hidden");
        parts.Description = "";
        Check(parts.DescriptionOpen, "an emptied description keeps its box");
        model.StopEditing();
        model.NewLogin();
        parts = model.Editor!;
        Check(parts is { DescriptionOpen: false, NotesOpen: false, Related.Count: 0 }, "a new login starts without a description, notes or related logins");
        parts.OpenNotes();
        Check(parts is { NotesOpen: true, NotesShown: true, Changed: false }, "notes asked for are ready to type, and nothing has changed yet");
        model.StopEditing();
        model.Selected = Row("Bank of Example");

        // Leaving with changes asks; Cancel stays, Don't save goes.
        await model.EditAsync();
        model.Editor!.Description = "Changed";
        var other = Row("GitHub");
        model.Selected = other;
        Check(model.LeavingAsked is not null && model.Selected?.Name == "Bank of Example",
            "clicking another login with changes asks first, and stays");
        await model.AnswerLeavingAsync(model.LeavingAsked!, LeavingAnswer.Cancel);
        Check(model.Editor is { Changed: true } && model.Selected?.Name == "Bank of Example", "Cancel keeps editing");
        model.Selected = Row("GitHub");
        await model.AnswerLeavingAsync(model.LeavingAsked!, LeavingAnswer.DontSave);
        Check(model.Editor is null && model.Selected?.Name == "GitHub", "Don't save goes to the login clicked");
        Check(Row("Bank of Example").Item.Description == "", "and nothing was saved");

        // Leaving with changes and Save: saved, then the click goes through.
        model.Selected = Row("Bank of Example");
        await model.EditAsync();
        model.Editor!.Description = "Joint account";
        model.Selected = Row("Cloudflare");
        await model.AnswerLeavingAsync(model.LeavingAsked!, LeavingAnswer.Save);
        Check(model.Selected?.Name == "Cloudflare" && Row("Bank of Example").Item.Description == "Joint account",
            "Save saves, then goes to the login clicked");

        // While a save is under way, Cancel and clicks elsewhere wait for it.
        model.Selected = Row("Bank of Example");
        await model.EditAsync();
        model.Editor!.Description = "Saved while clicked away";
        var saving = model.SaveAsync();
        model.StopEditing();
        model.Selected = Row("GitHub");
        Check(model.Editor is { Saving: true } && model.LeavingAsked is null && model.Selected?.Name == "Bank of Example",
            "while saving, Cancel and another login wait, without asking");
        await saving;
        Check(model.Editor is null && Row("Bank of Example").Item.Description == "Saved while clicked away",
            "then it's saved and shown");

        // A second reason to leave doesn't replace the question already asked.
        await model.EditAsync();
        model.Editor!.Description = "Asked once";
        model.Selected = Row("GitHub");
        var first = model.LeavingAsked;
        model.AfterEditing(() => { });
        Check(first is not null && model.LeavingAsked == first, "a second reason to leave doesn't replace the question");
        await model.AnswerLeavingAsync(first!, LeavingAnswer.DontSave);

        // While a login is archived, a new login waits, so the list's "next" can't end it.
        model.Selected = Row("Payroll");
        var archiving = model.ArchiveSelectedAsync("");
        model.NewLogin();
        Check(model.Editor is null, "New login waits while a login is archived");
        await archiving;
        Check(model.Rows.All(row => row.Name != "Payroll"), "and the archive finishes");

        // A new login dropped unchanged: what was selected comes back.
        var before = model.Selected?.Name;
        model.NewLogin();
        await Settle();
        model.StopEditing();
        Check(before is not null && model.Selected?.Name == before && model.Rows.All(row => row.Id != LoginEditor.NewLoginId),
            "Cancel on a new login drops it and selects what was selected");

        // None selected, as a click below the last login leaves it.
        void Reload() => model.RefilterForMeasure();
        model.Deselect();
        Reload();
        Check(model.Selected is null && model.Rows.Count > 0, "a click below the last login selects none, and none stays so as the list reloads");
        model.NewLogin();
        await Settle();
        model.StopEditing();
        Check(model.Selected is null, "also after a new login is started and dropped");
        model.Selected = Row("GitHub");
        Reload();
        Check(model.Selected?.Name == "GitHub", "one picked after it stays selected");
        await model.EditAsync();
        model.Deselect();
        Check(model.Editor is null && model.Selected is null, "with one edited but not changed, editing ends");
        model.Selected = Row("GitHub");
        await model.EditAsync();
        model.Editor!.Description = "Changed";
        model.Deselect();
        Check(model.LeavingAsked is not null && model.Selected?.Name == "GitHub", "with changes, it asks first");
        await model.AnswerLeavingAsync(model.LeavingAsked!, LeavingAnswer.Cancel);
        Check(model.Editor is { Changed: true } && model.Selected?.Name == "GitHub", "Cancel keeps editing");
        model.Deselect();
        await model.AnswerLeavingAsync(model.LeavingAsked!, LeavingAnswer.DontSave);
        Reload();
        Check(model.Editor is null && model.Selected is null, "Don't save goes on to none");
        model.SelectRows([.. model.Rows.Take(3)]);
        model.Deselect();
        Reload();
        Check(!model.HasSeveral && model.Selected is null, "several selected are let go too");
        model.Search = "github";
        Check(model.Selected?.Name == "GitHub", "a search then picks its first login, as before");
        model.Search = "";

        // The same in People and Groups, which a sync reloads too.
        model.Section = Place(NavKind.People);
        await model.ReloadPeopleAsync();
        var picked = model.SelectedPerson;
        model.Deselect();
        await model.ReloadPeopleAsync();
        Check(picked is not null && model.SelectedPerson is null && model.PeopleRows.Count > 1,
            "a click below the last person selects none, and none stays so as People reloads");
        model.Section = Place(NavKind.Groups);
        await model.ReloadPeopleAsync();
        var group = model.SelectedGroup;
        model.Deselect();
        await model.ReloadPeopleAsync();
        Check(group is not null && model.SelectedGroup is null && model.SelectedPerson is not null,
            "in Groups too, leaving who's selected in People");
        model.Section = Place(NavKind.People);
        model.Section = Place(NavKind.Groups);
        await model.ReloadPeopleAsync();
        Check(model.SelectedGroup is not null, "coming back to it picks its first, as before");

        // A search started in People goes to All logins, those it finds above the logins, and
        // back once it's cleared, as it was.
        model.Section = Place(NavKind.People);
        await model.ReloadPeopleAsync();
        List<string> Found() => [.. model.ListRows.OfType<FoundRow>().Select(row => row.Person?.Name ?? row.Group!.Name)];
        List<string> Headings() => [.. model.ListRows.OfType<FoundHeading>().Select(row => row.Text)];
        Check(model.SearchHint == "Search logins and people", "People's search says it finds both");
        var someone = model.PeopleRows[1];
        model.SelectedPerson = model.PeopleRows[2];
        model.Search = "github";
        Check(model.Section?.Kind == NavKind.AllLogins && model.Selected?.Name == "GitHub" && !model.HasFound
            && Headings().Count == 0, "a search started in People finds a login, chosen at once");
        model.Search = "";
        Check(model.Section?.Kind == NavKind.People && model.SelectedPerson == model.PeopleRows[2], "cleared, it goes back to who was selected");
        model.Search = someone.Name;
        Check(Found().FirstOrDefault() == someone.Name && Headings()[0] == "People" && model.ListRows[0] is FoundHeading,
            "and finds someone by name, above the logins");
        await model.ReloadPeopleAsync();
        Check(Found().FirstOrDefault() == someone.Name, "still once People reloads");
        var foundRow = model.ListRows.OfType<FoundRow>().First();
        model.PickFound(foundRow);
        Check(model.PickedFound == foundRow && model.Selected is null, "the arrow keys go to them, with no login selected");
        model.OpenFound(foundRow);
        Check(model.Section?.Kind == NavKind.People && model.SelectedPerson?.Name == someone.Name && model.Search == ""
            && model.PickedFound is null, "opening them goes to their page, the search over");
        model.Search = "approve";
        var part = Found();
        model.Search = "approved";
        Check(part.Count == 0 && Found().Count == model.PeopleRows.Count(row => row.Status == "Approved") && Found().Count > 0,
            "a status finds people by its whole word, not part of one");
        model.Search = "zzzz";
        Check(model.ListIsEmpty && model.EmptyText.StartsWith("No logins or people match", StringComparison.Ordinal), "nothing found says so of both");
        model.Search = "";
        // Groups alike; another place picked meanwhile keeps the search, but for People.
        model.Section = Place(NavKind.Groups);
        await model.ReloadPeopleAsync();
        var lastGroup = model.GroupRows[^1];
        model.Search = lastGroup.Name;
        Check(Headings()[0] == "Groups" && Found().Contains(lastGroup.Name), "a search started in Groups finds groups");
        model.OpenFound(model.ListRows.OfType<FoundRow>().First(row => row.Group!.Name == lastGroup.Name));
        Check(model.Section?.Kind == NavKind.Groups && model.SelectedGroup?.Name == lastGroup.Name, "and opens one on its page");
        model.Search = "github";
        model.Section = Place(NavKind.NoFolder);
        var stayed = model.Search;
        model.Search = "";
        Check(stayed == "github" && model.Section?.Kind == NavKind.NoFolder, "a place picked while searching keeps the search, and stays once it's cleared");
        model.Section = model.Sections.First();
        model.Search = "github";
        model.Section = Place(NavKind.People);
        Check(model.Search == "" && model.Section?.Kind == NavKind.People, "People, picked while searching, ends it");
        // From a folder: all the logins, then back to the folder and the login that was selected.
        var folderPlace = model.Sections.First(entry => entry is { Kind: NavKind.Folder, IsLevel: false, Archived: false }
            && model.FolderNames.Contains(entry.Folder!));
        model.Section = folderPlace;
        var lastThere = model.Rows[^1].Name;
        model.Selected = model.Rows[^1];
        var elsewhereInSearch = model.Rows.Any(row => row.Name == "GitHub") ? "Payroll" : "GitHub";
        model.Search = elsewhereInSearch;
        Check(model.Section?.Kind == NavKind.AllLogins && model.Selected?.Name == elsewhereInSearch, "a search started in a folder looks in all logins");
        model.Search = "";
        Check(model.Section == folderPlace && model.Selected?.Name == lastThere, "and goes back to the folder, and the login selected there");
        model.Section = Place(NavKind.Groups);
        await model.ReloadPeopleAsync();

        // In a folder: a new login goes in it.
        model.Section = model.Sections.First(entry => entry.Folder == "Databases");
        model.NewLogin();
        await Settle();
        model.Editor!.Name = "Replica";
        await model.SaveAsync();
        Check(model.Selected?.Item.Folder == "Databases", "a login added in a folder goes in it");

        // Moving, archiving, deleting: the next login is selected once one leaves the list.
        model.Section = model.Sections.First();
        model.Selected = Row("Office router");
        Check(model.MoveTargets().Select(target => target.Name).SequenceEqual(["Databases", "Finance", "Production"]),
            "it can move to each folder you can change");
        Check(await model.MoveQuestionAsync("Finance") is null, "moving it into Finance changes no one else's access: no question");
        var asked = await model.MoveQuestionAsync("Production");
        Check(asked?.StartsWith("Everyone in “Production” gets it.") == true, "into Production, shared with Mo: asked first");
        await model.MoveSelectedAsync("Finance");
        Check(Row("Office router").Item.Folder == "Finance", "moved to Finance");
        model.Section = model.Sections.First(entry => entry.Folder == "Finance");
        model.Selected = Row("Office router");
        // The one after it, or the one before when it's last.
        var at = model.Rows.ToList().FindIndex(row => row.Name == "Office router");
        var after = at + 1 < model.Rows.Count ? model.Rows[at + 1].Name : at > 0 ? model.Rows[at - 1].Name : null;
        await model.ArchiveSelectedAsync("Replaced");
        Check(model.Rows.All(row => row.Name != "Office router") && model.Selected?.Name == after,
            "archived: it leaves the folder's list, and the next is selected");
        model.Section = model.Sections.First(entry => entry.Kind == NavKind.Archive);
        model.Selected = Row("Office router");
        Check(model.Selected.Item.ArchiveReason == "Replaced", "it's in the Archive, with why");
        await model.UnarchiveSelectedAsync();
        Check(model.Rows.All(row => row.Name != "Office router"), "unarchived: it leaves the Archive");
        model.Section = model.Sections.First();
        model.Selected = Row("Office router");
        Check(AppModel.DeleteConsequence(model.Selected.Item, keeps: true)
            == "It's deleted for everyone in “Finance”. Recently deleted can bring it back for 30 days.",
            "deleting asks, saying who loses it");
        await model.DeleteSelectedAsync();
        Check(model.Rows.All(row => row.Name != "Office router") && model.Selected is not null, "deleted, and another selected");

        // Recently deleted lists it; Recover brings it back where it was; Delete… deletes one
        // for good, and Delete all… the rest.
        model.Section = model.Sections.First(entry => entry.Kind == NavKind.RecentlyDeleted);
        await model.ReloadDeletedAsync();
        Check(model.IsDeletedPage && !model.ShowsLogins && model.DeletedRows.FirstOrDefault()?.Name == "Office router"
            && model.SelectedDeleted == model.DeletedRows[0], "Recently deleted lists it first, selected");
        Check(model.DeletedDetails.Any(row => row.Label == "Folder" && row.Value == "Finance")
            && model.SelectedDeleted!.Deleted.StartsWith($"Deleted by {DemoLogins.Me.Name} on ", StringComparison.Ordinal),
            "with its folder, and who deleted it when");
        model.DeletedSearch = "vpn";
        Check(model.DeletedRows.Count == 1 && model.DeletedRows[0].Name == "Old VPN", "it searches its own list");
        model.DeletedSearch = "";
        model.Deselect();
        await model.ReloadDeletedAsync();
        Check(model.SelectedDeleted is null && model.DeletedRows.Count > 1,
            "a click below its last login selects none, and none stays so as it reloads");
        // Recently deleted then offers the rest.
        model.DeletedSearch = "github";
        var noneDeleted = model.DeletedRows.Count;
        model.SearchAllLogins();
        Check(noneDeleted == 0 && model.Section?.Kind == NavKind.AllLogins && model.Search == "github" && model.Selected?.Name == "GitHub",
            "nothing deleted found, Search all logins looks there for the same");
        model.Search = "";
        Check(model.Section?.Kind == NavKind.RecentlyDeleted && model.DeletedSearch == "" && model.DeletedRows.Count > 0, "and back in Recently deleted, all of it shows");
        model.SelectedDeleted = model.DeletedRows.First(row => row.Name == "Office router");
        await model.RecoverSelectedAsync();
        Check(model.ShowsLogins && model.Selected?.Name == "Office router" && model.Selected.Item.Folder == "Finance",
            "Recover brings it back to its folder, and shows it");
        model.Section = model.Sections.First(entry => entry.Kind == NavKind.RecentlyDeleted);
        await model.ReloadDeletedAsync();
        var left = model.DeletedRows.Count;
        model.SelectedDeleted = model.DeletedRows.First(row => row.Name == "Old VPN");
        await model.PurgeSelectedAsync();
        Check(model.DeletedRows.Count == left - 1 && model.DeletedRows.All(row => row.Name != "Old VPN")
            && model.SelectedDeleted?.Name == "Staging database", "Delete… deletes one for good, and the next is selected");
        await model.PurgeAllAsync(model.AllDeleted);
        Check(model.DeletedRows.Count == 0 && model.Job is null && !model.HasDeleted
            && model.DeletedEmptyText.StartsWith("Logins deleted in the last 30 days", StringComparison.Ordinal),
            "Delete all… deletes the rest, and the list says what it's for");
        model.Section = model.Sections.First();

        // One you can only view can't be changed.
        model.Selected = Row("Analytics");
        Check(!model.CanEditSelected && !AppModel.CanMove(model.Selected.Item), "a login you can only view can't be edited or moved");

        // Related logins and the one it signs in with show, and open.
        model.Selected = Row("Domain registrar");
        Check(model.RelatedRows.Count == 1 && model.RelatedRows[0].Title == "Google"
            && model.RelatedRows[0].Detail == "Recovery email · sam@example.com",
            "Related shows the login it goes with, with its label and username");
        model.Selected = Row("Google");
        Check(model.RelatedRows.Any(row => row.Title == "Domain registrar"), "and the other way round, as linking to it");
        model.ShowLogin(model.RelatedRows.First(row => row.Title == "Domain registrar").Id);
        Check(model.Selected?.Name == "Domain registrar", "a click shows it");

        // Back and forward: through the logins shown, each in the place it was shown in.
        // Each is noted once what a click selects has settled. Finance lists Bank of Example
        // and Office router by now; Payroll is archived.
        static async Task Settled() => await Dispatcher.Yield(DispatcherPriority.ContextIdle);
        await Settled();
        model.Section = model.Sections.First(entry => entry.Kind == NavKind.Folder && entry.Folder == "Finance");
        Check(model.Selected?.Name == "Office router", $"Finance shows the login it last had, Office router ({model.Selected?.Name})");
        model.Selected = Row("Bank of Example");
        await Settled();
        model.Selected = Row("Office router");
        await Settled();
        Check(model.CanGoBack && !model.CanGoForward, "Back is there once another login is shown, Forward not yet");
        model.GoBack();
        await Settled();
        var backTo = model.Selected?.Name;
        model.GoBack();
        await Settled();
        Check(backTo == "Bank of Example" && model.Selected?.Name == "Domain registrar"
            && model.Section?.Kind == NavKind.AllLogins && model.CanGoForward,
            "Back goes through the logins shown, back to the list each was in");
        model.GoForward();
        await Settled();
        model.GoForward();
        await Settled();
        Check(model.Selected?.Name == "Office router" && model.Section?.Folder == "Finance" && !model.CanGoForward,
            "Forward goes on again, to the folder it was in");
        model.Selected = Row("Bank of Example");
        await Settled();
        model.GoBack();
        await Settled();
        Check(model.Selected?.Name == "Office router" && model.CanGoForward, "Back from Bank of Example to Office router");
        model.Section = model.Sections.First();
        await Settled();
        model.Selected = Row("Redis");
        await Settled();
        Check(model.CanGoBack && !model.CanGoForward, "a login shown after going back drops those ahead");
        await model.EditAsync();
        Check(!model.CanGoBack && !model.CanGoForward, "they wait while a login is edited");
        model.StopEditing();
        await Settled();
        Check(model.CanGoBack, "and come back once it's done");

        // A click on the folder in its page goes there, found by a search or not, with the
        // login still selected.
        model.Section = model.Sections.First();
        model.Search = "office";
        await Settled();
        model.Selected = Row("Office router");
        await Settled();
        Check(model.Sharing[0] is { GoesToFolder: true, Value: "Finance", ValueGlyph.Length: > 0 },
            "a login's page has its folder, with the folder's symbol, to click");
        model.ShowFolderOf(model.Selected!.Id);
        await Settled();
        Check(model.Section?.Folder == "Finance" && model.Search.Length == 0 && model.Rows.Count > 1
            && model.Selected?.Name == "Office router", "a click goes to the folder, with the login still selected and the search over");
        model.Section = model.Sections.First();
        model.Selected = model.Rows.First(row => row.Item.Folder is null && !row.Item.SharedWithMe);
        Check(model.Sharing[0] is { GoesToFolder: false, Value: "None", ValueGlyph: "" }, "one in no folder has none to go to");

        // Shown from a list it isn't in, as a related login is followed, a login opens where it
        // lives, as on the Mac: its folder, or No folder for one of yours outside folders.
        var elsewhere = model.Rows.First(row => row.Item is { Folder: not null and not "Finance", ArchivedAt: null }).Item;
        var loose = model.Rows.First(row => row.Item is { Folder: null, SharedWithMe: false, ArchivedAt: null }).Item;
        model.Section = model.Sections.First(entry => entry.Kind == NavKind.Folder && entry.Folder == "Finance");
        await Settled();
        model.ShowLogin(elsewhere.Id);
        await Settled();
        Check(model.Section is { Kind: NavKind.Folder } shownIn && shownIn.Folder == elsewhere.Folder
            && model.Selected?.Id == elsewhere.Id, "a login shown from a list it isn't in opens in its folder");
        Check(!model.Rows.First(row => row.Id == elsewhere.Id).Detail.EndsWith(" · " + elsewhere.Folder, StringComparison.Ordinal),
            "its folder's own list doesn't say where it lives");
        model.ShowLogin(loose.Id);
        await Settled();
        Check(model.Section?.Kind == NavKind.NoFolder && model.Selected?.Id == loose.Id, "and one outside folders in No folder");
        model.Section = model.Sections.First();
        await Settled();
        Check(model.Rows.First(row => row.Id == elsewhere.Id).Detail.EndsWith(" · " + elsewhere.Folder, StringComparison.Ordinal),
            "All logins says where each login lives, after its username, as the Mac's list does");

        // History: the versions, an earlier one's fields, and restoring it.
        Check(!AppModel.CanSeeHistory(Row("Analytics").Item), "a login you can only view has no History");
        model.Selected = Row("GitHub");
        var github = model.Selected.Item;
        var history = await model.HistoryAsync(github);
        Check(history.Length == 5 && history[0].Current && !history[^1].Readable
            && HistoryEntryRow.Changes(history[0]) == "Changed the password"
            && HistoryEntryRow.Changes(history[2]) == "Shared or moved"
            && HistoryEntryRow.Changes(history[3]) == "Changed the password and one-time code"
            && HistoryEntryRow.Changes(history[4]) == "From before it was shared with you",
            "History lists its versions, newest first, saying what each changed");
        var older = await model.HistoryVersionAsync(github, 4);
        Check(older.Name == "GitHub" && older.Password == "older-password-4", "an earlier version opens with its fields");
        Check(await model.RestoreVersionAsync(github, 4) is null && model.Notice == "Restored version 4 of “GitHub”."
            && model.Selected?.Id == github.Id, "restoring it saves it as a new version, and the login stays selected");

        // A one-time code read from a picture of the site's QR code: its secret shows, and its
        // link is kept. The picture is one macOS drew, to check against another encoder.
        model.Selected = Row("Redis");
        await model.EditAsync();
        editor = model.Editor!;
        await model.ReadOneTimeCodeQrAsync(editor, [1, 2, 3]);
        Check(editor.OneTimeProblem == "That file isn't an image Keystead can read." && editor.OneTimeSecret.Length == 0,
            "Read QR code… says when the file isn't a picture");
        await model.ReadOneTimeCodeQrAsync(editor, Convert.FromBase64String(QrPicture));
        Check(editor.OneTimeSecret == "JBSWY3DPEHPK3PXP" && editor.OneTimeProblem is null && editor.CanSave,
            "it reads the secret from a picture of the site's QR code");
        Check(await model.SaveAsync() && Row("Redis").Item.HasOneTimeCode, "and the login has one-time codes once saved");

        // Several at once: Ctrl- and Shift-clicks pick them, and the pane changes them all.
        model.Section = model.Sections.First();
        model.SelectRows([Row("Analytics"), Row("Cloudflare"), Row("GitHub"), Row("Hetzner Cloud")]);
        Check(model.HasSeveral && model.Selected is null && model.SeveralTitle == "4 logins selected"
            && model.DeleteSeveralTitle() == "Delete 3 logins…",
            "Several selected: the pane says how many, and Delete leaves out the one you can only view");
        var jordan = (await model.SeveralShareTargetsAsync()).Targets.First(target => target.Name == "Jordan Lee");
        var toShare = model.SeveralToShare(jordan);
        Check(toShare.Count(login => login.Stays is null) == 3
            && toShare.First(login => login.Row.Name == "Analytics").Stays == "You can only view it",
            "Share… lists them, saying why the one you can only view stays");
        await model.ShareSeveralAsync(jordan, Role.View);
        Check(model.Several.Count == 4 && Row("GitHub").Item.SharedWith.Contains("Jordan Lee")
            && model.Notice == "Shared 3 logins with Jordan Lee.", "it shares the 3 you manage, and they stay selected");
        Check(model.SeveralMoveTargets().Select(target => target.Name).SequenceEqual(["Databases", "Finance", "No folder"]),
            "they can move anywhere but where they all are");
        Check((await model.MoveSeveralQuestionAsync("Databases"))?.StartsWith("Whoever has them only through their folders",
            StringComparison.Ordinal) == true, "out of Production, shared with Mo: asked first");
        await model.MoveSeveralAsync("Databases");
        Check(Row("GitHub").Item.Folder == "Databases" && Row("Cloudflare").Item.Folder == "Databases" && model.HasSeveral,
            "Move to folder… moves those it can, and they stay selected");

        // Their icons: each site's, once, and none from an internal site; then their letters back.
        model.SelectRows([Row("GitHub"), Row("Cloudflare"), Row("Postgres primary")]);
        model.Message = null;
        await model.UseSiteIconsAsync();
        Check(Row("GitHub").Item.TileImageId.Length > 0 && Row("Cloudflare").Item.TileImageId.Length > 0
            && Row("Postgres primary").Item.TileImageId.Length == 0
            && model.Message == "Got site icons for 2 logins, but none from db1.internal.example.com.",
            "Use site icons gives each its site's icon, and says which site gave none");
        await model.ResetIconsAsync();
        Check(Row("GitHub").Item.TileImageId.Length == 0 && Row("Postgres primary").Item.TileIcon.Length == 0,
            "Reset icons puts their letters back");

        // Archived together, and brought back together from the Archive.
        model.SelectRows([Row("Domain registrar"), Row("Figma")]);
        await model.ArchiveSeveralAsync("Moved to the new registrar");
        Check(!model.HasSeveral && model.Rows.All(row => row.Name is not ("Domain registrar" or "Figma")) && model.Selected is not null,
            "Archive… archives them: they leave the list, and the next is selected");
        model.Section = Place(NavKind.Archive);
        model.SelectRows([Row("Domain registrar"), Row("Figma")]);
        Check(model.UnarchivesSeveral && model.CanArchiveSeveral, "in the Archive, Archive is Unarchive");
        await model.UnarchiveSeveralAsync();
        Check(model.Rows.All(row => row.Name is not ("Domain registrar" or "Figma")), "Unarchive brings them back into use");

        // Deleted together: the one you can only view stays, and it says so.
        model.Section = model.Sections.First();
        model.SelectRows([Row("Analytics"), Row("Conference room iPad"), Row("Office Wi-Fi")]);
        Check(model.DeleteSeveralConsequence(keeps: true) == "Only you have them. Recently deleted can bring each back for 30 days. "
            + "“Analytics” stays: you can only view it.", "deleting them says who loses them, and which stays");
        await model.DeleteSeveralAsync();
        Check(model.Rows.All(row => row.Name is not ("Conference room iPad" or "Office Wi-Fi")) && model.Rows.Any(row => row.Name == "Analytics")
            && model.Message == "Deleted 2 logins. The one you can only view stayed.", "Delete… deletes them, and says which stayed");
        model.Section = Place(NavKind.RecentlyDeleted);
        await model.ReloadDeletedAsync();
        model.SelectDeletedRows([.. model.DeletedRows.Where(row => row.Name is "Conference room iPad" or "Office Wi-Fi")]);
        Check(model.SeveralDeleted.Count == 2 && model.SelectedDeleted is null, "Recently deleted selects several too");
        await model.RecoverSeveralAsync();
        Check(model.DeletedRows.Count == 0 && model.Notice == "Recovered 2 logins.", "Recover brings them all back");
        model.Section = model.Sections.First();
        model.SelectRows([Row("Conference room iPad"), Row("Office Wi-Fi")]);
        await model.DeleteSeveralAsync();
        model.Section = Place(NavKind.RecentlyDeleted);
        await model.ReloadDeletedAsync();
        model.SelectDeletedRows([.. model.DeletedRows]);
        await model.PurgeSeveralAsync();
        Check(model.DeletedRows.Count == 0 && model.Notice == "Deleted 2 logins for good.", "and Delete… deletes them all for good");
        model.Section = model.Sections.First();

        // A login's rows: a name beside a short value has all the room it needs; beside a long
        // one it gives way, and both stay readable.
        (double Label, double Wanted, double Value, double End) RowOf(string label, string value)
        {
            static System.Windows.Controls.TextBlock Text(string text) => new() { Text = text, TextTrimming = System.Windows.TextTrimming.CharacterEllipsis };
            var wanted = Text(label);
            wanted.Measure(new System.Windows.Size(double.PositiveInfinity, double.PositiveInfinity));
            var row = new LabelledRow();
            var shown = Text(value);
            shown.HorizontalAlignment = System.Windows.HorizontalAlignment.Right;
            row.Children.Add(Text(label));
            row.Children.Add(shown);
            row.Children.Add(new System.Windows.Controls.Border { Width = 64 });
            row.Measure(new System.Windows.Size(400, 40));
            row.Arrange(new System.Windows.Rect(0, 0, 400, 40));
            var place = shown.TransformToAncestor(row).Transform(new System.Windows.Point(0, 0)).X;
            return (((System.Windows.FrameworkElement)row.Children[0]).ActualWidth, wanted.DesiredSize.Width, shown.ActualWidth, place + shown.ActualWidth);
        }
        var fits = RowOf("2FA recovery codes (printed)", "••••••••••••");
        var crowded = RowOf(new string('m', 80), new string('w', 80));
        Check(fits.Label >= fits.Wanted && Math.Abs(fits.End - 336) < 1, "a field's long name shows whole, its value at the right");
        Check(crowded.Label is > 140 and < 160 && crowded.Value > 170 && crowded.End < 337, "and beside a long value, each has its share");

        // A list of logins to choose from, drawn, then searched: what Enter takes is the login
        // highlighted, not the one that was first before anything was typed.
        var choices = new System.Windows.Controls.ListView();
        MainWindow.PickItem Choice(string name, string query) => MainWindow.PickItem.Of(Row(name).Item, query);
        model.Section = model.Sections.First();
        List<MainWindow.PickItem> unsearched = [Choice("Analytics", ""), Choice("Google", "")];
        choices.ItemsSource = unsearched;
        choices.SelectedIndex = 0;
        _ = unsearched.Select(choice => (choice.TitleRuns.Count, choice.DetailRuns.Count)).ToList();
        choices.ItemsSource = new List<MainWindow.PickItem> { Choice("Google", "goo") };
        choices.SelectedIndex = 0;
        Check(choices.SelectedItem is MainWindow.PickItem { Title: "Google" }, "searching a list of logins chooses the one highlighted");

        // A warning's buttons are beside its title when they fit, and under its text when not.
        (System.Windows.Point Buttons, double Height) WarningAt(double width)
        {
            var warning = new WarningLayout();
            foreach (var (wide, tall) in new[] { (250, 20), (200, 38), (270, 30) })
            {
                warning.Children.Add(new System.Windows.Controls.Border { Width = wide, Height = tall });
            }
            warning.Measure(new System.Windows.Size(width, double.PositiveInfinity));
            warning.Arrange(new System.Windows.Rect(0, 0, width, warning.DesiredSize.Height));
            return (warning.Children[2].TransformToAncestor(warning).Transform(new System.Windows.Point(0, 0)), warning.DesiredSize.Height);
        }
        Check(WarningAt(590) == (new System.Windows.Point(320, 0), 72), "a warning's buttons are at the right of its title");
        Check(WarningAt(300) == (new System.Windows.Point(0, 68), 98), "and under its text in a narrow pane");

        // Buttons flow at the right, a second row as far right as the first; one that's gone leaves no gap.
        var flow = new RightFlow();
        foreach (var wide in new[] { 60, 100, 70, 110 })
        {
            flow.Children.Add(new System.Windows.Controls.Border { Width = wide, Height = 30 });
        }
        double[] Ends(double width)
        {
            flow.Measure(new System.Windows.Size(width, double.PositiveInfinity));
            flow.Arrange(new System.Windows.Rect(0, 0, width, flow.DesiredSize.Height));
            return [.. flow.Children.Cast<System.Windows.FrameworkElement>().Where(button => button.Visibility == System.Windows.Visibility.Visible)
                .Select(button => button.TransformToAncestor(flow).Transform(new System.Windows.Point(button.ActualWidth, 0)).X)];
        }
        Check(Ends(400).SequenceEqual([96, 204, 282, 400.0]) && flow.DesiredSize.Height == 30, "what can be added is in one row, at the right");
        Check(Ends(260).SequenceEqual([74, 182, 260, 260.0]) && flow.DesiredSize.Height == 68, "and in two in a narrow pane");
        flow.Children[1].Visibility = System.Windows.Visibility.Collapsed;
        Check(Ends(400).SequenceEqual([204, 282, 400.0]), "one the login has already leaves no gap");

        // Folders: a new one, shared; one inside it shared alike; both renamed at once; then
        // deleted together, the login inside going to Recently deleted.
        NavEntry Folder(string name) => model.Sections.First(entry => entry.Folder == name);
        Check(model.Sections.Any(entry => entry.HasAdd) && model.Sections.All(entry => entry.Kind != NavKind.NewFolder),
            "New folder is a + by the Folders heading, not a row of its own");
        Check(model.Sections.Where(entry => entry.Kind != NavKind.Folder).Select(entry => entry.Title).SequenceEqual(
            ["All logins", "Shared with me", "To change", "Recently deleted", "Archive", "Password health", "Folders", "No folder",
                "Team", "People", "Groups"]), "the pane's rows are the Mac's, in its order");
        string[] pageTips = [.. model.Sections.Where(entry => entry.Tip.EndsWith(')')).Select(entry => entry.Tip)];
        Check(pageTips.SequenceEqual(["All logins (Ctrl+1)", "Shared with me (Ctrl+2)", "To change (Ctrl+3)", "Recently deleted (Ctrl+4)",
                "Archive (Ctrl+5)", "Password health (Ctrl+6)", "People (Ctrl+7)", "Groups (Ctrl+8)"])
            && model.Sections.First(entry => entry.Kind == NavKind.AllLogins).ToString() == "All logins",
            "its pages say their keys in their tooltips, and not as their names");
        Check(Enumerable.Range(0, 8).All(index => PageKeys.Asked(Key.D1 + index, ModifierKeys.Control) is { } page
                && PageKeys.Asked(Key.NumPad1 + index, ModifierKeys.Control) == page && PageKeys.Of(page) == $"Ctrl+{index + 1}")
            && PageKeys.Asked(Key.D9, ModifierKeys.Control) is null && PageKeys.Asked(Key.D0, ModifierKeys.Control) is null
            && PageKeys.Asked(Key.D1, ModifierKeys.None) is null && PageKeys.Asked(Key.D1, ModifierKeys.Control | ModifierKeys.Alt) is null,
            "which go there, from the number pad too, and not when typing a number");
        Check(await model.CreateFolderAsync("Clients", null, shareLikeParent: false) is null && model.ShownFolder == "Clients"
            && model.ManagesFolder("Clients"), "New folder makes one of yours, and shows it");
        var folderTargets = (await model.FolderSharingAsync("Clients"))!.Targets;
        Check(await model.ShareFolderAsync("Clients", folderTargets.First(target => target.Name == "Jordan Lee"), Role.View) is null
            && (await model.FolderSharingAsync("Clients"))!.Sharing.People.Any(person => person.Name == "Jordan Lee" && person.Role == Role.View),
            "Share… gives it to Jordan Lee, as a viewer");
        Check(await model.CreateFolderAsync("Acme", "Clients", shareLikeParent: true) is null && model.ShownFolder == "Clients / Acme"
            && model.Notice == "Created “Clients / Acme”, shared with Jordan Lee.", "a folder inside it starts out shared like it");
        Check(await model.SetFolderShareRoleAsync("Clients / Acme", ShareWith.Person(4), Role.Edit) is null
            && (await model.FolderSharingAsync("Clients / Acme"))!.Sharing.People.First(person => person.Name == "Jordan Lee").Role == Role.Edit
            && (await model.FolderSharingAsync("Clients"))!.Sharing.People.First(person => person.Name == "Jordan Lee").Role == Role.View,
            "a role changes in that folder alone");
        model.Section = model.Sections.First();
        model.Selected = Row("Hetzner Cloud");
        await model.MoveSelectedAsync("Clients / Acme");
        model.Section = Folder("Clients / Acme");
        Check(await model.RenameFolderAsync("Clients", "Customers") is null && model.ShownFolder == "Customers / Acme"
            && model.Rows.Any(row => row.Name == "Hetzner Cloud") && !model.FolderExists("Clients"),
            "Rename… renames the folder inside it too, and keeps showing it");
        var plan = (await model.FolderDeletionAsync("Customers"))!;
        Check(plan.Folders[0].Logins == 0 && plan.Inside.Single().Name == "Customers / Acme" && plan.Inside[0].Logins == 1
            && AppModel.DeleteFolderWords(plan, withInside: false).Action == "Delete folder"
            && AppModel.DeleteFolderWords(plan, withInside: true).Action == "Delete 2 folders and 1 login",
            "deleting it says what goes, with the folder inside if asked");
        model.Section = Folder("Customers");
        await model.DeleteFolderAsync("Customers", plan, withInside: true);
        Check(!model.FolderExists("Customers") && !model.FolderExists("Customers / Acme") && model.Section?.Kind == NavKind.AllLogins
            && model.Rows.All(row => row.Name != "Hetzner Cloud") && model.Notice == "Deleted “Customers” and 1 inside it.",
            "Delete folder deletes both, and its login goes to Recently deleted");

        // Export and import, with the demo's made-up file: any path opens with its passphrase.
        var exportPath = System.IO.Path.Combine(System.IO.Path.GetTempPath(), $"keystead-editcheck-{Environment.ProcessId}.kdbx");
        var exported = await model.ExportAsync(exportPath, "a demo passphrase that's long enough");
        Check(exported is { LeftOut: 0 } && exported.Logins == model.LoginCount && System.IO.File.Exists(exportPath),
            "Export… writes every login you can open to the file chosen");
        System.IO.File.Delete(exportPath);
        var importRefused = false;
        try
        {
            (await model.ReadImportAsync("export.kdbx", "not it")).Dispose();
        }
        catch (CoreException.WrongPassphrase)
        {
            importRefused = true;
        }
        Check(importRefused, "Import… refuses a passphrase that doesn't open the file");
        using (var importFile = await model.ReadImportAsync("export.kdbx", DemoLogins.ImportPassphrase))
        {
            var preview = await model.PlanImportAsync(importFile, null);
            Check(AppModel.ImportTotal(preview) == 14 && AppModel.ImportSummary(preview, "export.kdbx")
                == "14 logins in “export.kdbx”: 12 into 3 folders, 2 of them new and 2 into no folder. New folders and logins in "
                    + "none are yours alone until you share them."
                && AppModel.ImportNotes(preview) == "1 already here (same folder, name and username) are left out. 3 come with "
                    + "one-time codes. 2 come with custom fields.",
                "it says what it would import, and where");
            var into = await model.PlanImportAsync(importFile, "Imported");
            Check(into.Own == 0 && into.Folders.Any(folder => folder is { Name: "Imported", New: true, Logins: 2 }),
                "logins in no folder can go into a folder of their own");
            var imported = await model.ImportAsync(importFile, "Imported", AppModel.ImportTotal(into));
            Check(imported is { Added: 14, FoldersCreated: 3, Stopped: false } && model.FolderExists("Passbolt / Marketing")
                && model.FolderExists("Imported"), "it imports them, creating the folders they need");
        }

        // People: the team, who's waiting, and an invite; inviting, approving, helping someone
        // recover, approving a new kit and removing someone, as the owner.
        model.Section = Place(NavKind.People);
        await model.ReloadPeopleAsync();
        PersonRow Person(string name) => model.PeopleRows.First(row => row.Name == name);
        Check(model.PeopleRows.Any(row => row.IsMe && row.Status == "Owner") && Person("Alex Kim").Waiting
            && Person("Mo Chen").Status == "Changing Recovery Kit" && Person("Pat Morgan").Status == "Removed"
            && model.PeopleRows.Any(row => row.Invite is not null && row.Status == "Invited · hasn't joined yet"),
            "People lists the team, who's waiting, who's changing their kit, who was removed, and the invite nobody has used");
        var invitation = await model.InviteAsync("Casey Ward");
        Check(invitation is { Command.Length: > 0 } && model.PeopleRows.Any(row => row.Invite?.Name == "Casey Ward"),
            "Invite… makes a line to send, and lists the invite");
        Check(await model.RevokeInviteAsync(Person("Casey Ward").Invite!) is null && model.PeopleRows.All(row => row.Name != "Casey Ward"),
            "Revoke invite… takes it away");
        Check(await model.ApproveAsync(Person("Alex Kim").User!, "0000-0000") is { } wrongFingerprint
            && wrongFingerprint.Contains("doesn't match", StringComparison.Ordinal),
            "a fingerprint that doesn't match approves no one");
        Check(await model.ApproveAsync(Person("Alex Kim").User!, "1234-5678") is null && Person("Alex Kim").Status == "Approved",
            "the one they read out approves them");
        var helped = Person("Jordan Lee").User!;
        var recoveryLine = await model.StartRecoveryAsync(helped, signOutDevices: true);
        var waitingFor = await model.RecoveryRequestAsync(helped);
        var ready = await model.RecoveryRequestAsync(helped);
        Check(recoveryLine.Length > 0 && waitingFor is { Claimed: false } && ready is { Claimed: true } && Person("Jordan Lee").Status == "Recovering",
            "Help recover… makes a line, and hears when their new device is ready");
        Check((await model.ApproveRecoveryAsync(helped, "1234-5678")).Name == "Jordan Lee" && Person("Jordan Lee").Status == "Approved",
            "approving its fingerprint gives them new keys");
        var changingKit = Person("Mo Chen").User!;
        Check(await model.RecoveryRequestAsync(changingKit) is { Claimed: true, KitChange: true }
            && (await model.ApproveRecoveryAsync(changingKit, "1234-5678")).Name == "Mo Chen" && Person("Mo Chen").Status == "Approved",
            "Mo's new Recovery Kit waits for approval, and is approved");
        Check(await model.RemoveUserAsync(Person("Priya Patel").User!) is null && Person("Priya Patel").Status == "Removed",
            "Remove from team… removes someone");

        // Groups: made with someone in it, someone added and made a manager, someone taken
        // out, renamed, deleted.
        model.Section = Place(NavKind.Groups);
        await model.ReloadGroupsAsync();
        Check(model.GroupRows.Select(row => (row.Name, row.Summary)).SequenceEqual(
            [("Finance team", "0 people"), ("On-call", "2 people · you manage it")]),
            "Groups lists them, with how many are in each, and whether you manage it");
        Check(await model.CreateGroupAsync("Engineering", [helped.UserId]) is null && model.SelectedGroup is { Name: "Engineering" } made
            && made.Summary == "2 people · you manage it", "New group makes one with you as its manager");
        Check(await model.AddToGroupAsync(model.SelectedGroup!.Group, Person("Alex Kim").User!) is null
            && model.SelectedGroup!.Group.Members.Length == 3, "Add person… adds someone");
        var alexInGroup = model.SelectedGroup.Group.Members.First(member => member.Name == "Alex Kim");
        Check(await model.SetGroupManagerAsync(model.SelectedGroup.Group, alexInGroup, manager: true) is null
            && model.SelectedGroup!.Group.Members.First(member => member.Name == "Alex Kim").IsManager, "Make manager makes them one");
        Check(await model.RemoveFromGroupAsync(model.SelectedGroup.Group,
                model.SelectedGroup.Group.Members.First(member => member.Name == "Jordan Lee")) is null
            && model.SelectedGroup!.Group.Members.Length == 2, "Remove from group takes someone out");
        Check(await model.RenameGroupAsync(model.SelectedGroup.Group, "Platform") is null && model.SelectedGroup?.Name == "Platform",
            "Rename… renames it");
        Check(await model.DeleteGroupAsync(model.SelectedGroup!.Group) is null && model.GroupRows.All(row => row.Name != "Platform"),
            "Delete group… deletes it");

        // Devices: Rename… renames another device and this PC, without what could disguise them.
        await model.LoadDevicesAsync();
        var otherDevice = model.Devices.First(device => !device.Current);
        Check(await model.RenameDeviceAsync(otherDevice, " Sam\u2019s \u202Ework Mac\u202C ") is null
            && model.Devices.Any(device => device.Id == otherDevice.Id && device.Name == "Sam\u2019s work Mac"),
            "Rename… renames another device, without the override that could disguise it");
        var thisPC = model.Devices.First(device => device.Current);
        Check(await model.RenameDeviceAsync(thisPC, "Keystead check PC") is null
            && model.Devices.Any(device => device.Current && device.Name == "Keystead check PC" && device.Detail == "This PC"),
            "Rename… renames this PC too");
        model.Section = model.Sections.First();

        // Auto-lock, on a clock of its own: locking after the time chosen without using
        // Keystead, input counting as using it, and not on its own with Only when Windows locks.
        var minutesBefore = model.Settings.AutoLockMinutes;
        var now = TimeSpan.Zero;
        var autoLock = new AutoLock(model, clock: () => now);
        now = TimeSpan.FromMinutes(4.9);
        autoLock.Check();
        Check(model.Phase == Phase.Unlocked && minutesBefore == AutoLock.DefaultMinutes,
            "auto-lock waits 5 minutes unless changed");
        Check(autoLock.Used(), "a click or key press passes on, and counts as using Keystead");
        now += TimeSpan.FromMinutes(4.9);
        autoLock.Check();
        Check(model.Phase == Phase.Unlocked, "so it starts counting again");
        model.Settings.AutoLockMinutes = 7;
        Check(model.Settings.AutoLockMinutes == AutoLock.DefaultMinutes, "only the listed choices can be set");
        Check(string.Join(", ", model.LockChoices.Select(choice => choice.Text))
                == "1 minute, 5 minutes, 10 minutes, 30 minutes, 1 hour, 2 hours, 4 hours, Only when Windows locks",
            "the choices go from 1 minute to 4 hours, then Only when Windows locks, as the Mac's");
        // Last used 4.9 minutes ago: 230 more is still short of 4 hours.
        model.Settings.AutoLockMinutes = 240;
        now += TimeSpan.FromMinutes(230);
        autoLock.Check();
        Check(model.Phase == Phase.Unlocked, "4 hours waits 4 hours");
        model.Settings.AutoLockMinutes = 0;
        now += TimeSpan.FromHours(30);
        autoLock.Check();
        Check(model.Phase == Phase.Unlocked, "Only when Windows locks doesn't lock on its own");
        model.Settings.AutoLockMinutes = 1;
        Check(!autoLock.Used() && model.Phase == Phase.Locked,
            "input after the time was up locks, as the check would have, and goes nowhere");
        await model.ShowDemoAsync();
        now += TimeSpan.FromMinutes(0.5);
        autoLock.Check();
        Check(model.Phase == Phase.Unlocked, "unlocking counts as using it");
        now += TimeSpan.FromMinutes(1);
        autoLock.Check();
        Check(model.Phase == Phase.Locked, "a minute unused locks with 1 minute chosen");
        await model.ShowDemoAsync();
        model.Settings.AutoLockMinutes = 240;
        now += TimeSpan.FromMinutes(240);
        autoLock.Check();
        Check(model.Phase == Phase.Locked, "4 hours unused locks with 4 hours chosen");
        await model.ShowDemoAsync();
        model.Settings.AutoLockMinutes = minutesBefore;
        model.Section = model.Sections.First();

        // Quick search and the panel: letters spread out, a word running on from one place
        // into another, the letters in bold that say why, Recent, and what was just copied.
        Check(FuzzyMatch.InOnePlace("gacc", ["google account", "accounts.google.com", "sam@example.com"])
            is { Parts: [(0, [0, 7, 8, 9])] }, "“gacc” finds Google account, by the letters starting its words");
        Check(FuzzyMatch.InOnePlace("payoneer007", ["payo-007", "login.payoneer.com", "sam"]) is null
            && FuzzyMatch.RunningOn("payoneer007", ["payo-007", "login.payoneer.com", "sam"]) is { Parts: [(1, _), (0, _)] },
            "“payoneer007” runs on from payo-007's website into its name");
        string[] Names(string query) => [.. model.QuickSearch(query).Select(item => item.Name)];
        Check(Names("cloud") is ["Cloudflare", "Hetzner Cloud", ..], "a name starting with what's typed comes first");
        Check(Names("ghub") is ["GitHub", ..] && Names("figmasam") is ["Figma"],
            "letters spread out find a login, and so does a word running on from its name into its username");
        Check(Names("old ci").All(name => name != "Old CI server") && Names("").Length == Names("").Distinct().Count(),
            "archived logins aren't searched");
        var gitHub = model.QuickSearch("github")[0];
        var found = new SearchHighlight(gitHub, "ghub");
        Check(found.Name.Select(run => (run.Text, run.Bold)).SequenceEqual([("G", true), ("it", false), ("Hub", true)])
            && string.Concat(found.Detail.Select(run => run.Text)) == "ops@example.com · Production",
            "the letters typed are in bold, and the line under says its username and where it is");
        var bankLogin = model.QuickSearch("bank pin")[0];
        Check(new SearchHighlight(bankLogin, "bank pin") is { Field: "PIN" } pin
            && string.Concat(pin.Detail.Select(run => run.Text)).StartsWith("Field: PIN", StringComparison.Ordinal),
            "a login found by a field's name says so first, for Ctrl+Enter to copy it");
        var cloudflare = model.QuickSearch("cloudflare")[0];
        await model.CopyAsync(cloudflare, DetailKind.Password);
        await model.CopyAsync(gitHub, DetailKind.Username);
        var quick = new QuickList(model, limit: 50);
        quick.Refresh(pickFirst: true);
        Check(model.RecentItems.Select(item => item.Name).SequenceEqual(["GitHub", "Cloudflare"])
            && quick.Rows is [{ Header: "Recent", Item.Name: "GitHub" }, { Header: null, Item.Name: "Cloudflare" }, { Header: "All logins" }, ..]
            && quick.Rows.Count == quick.Rows.Select(row => row.Item.Id).Distinct().Count(),
            "before anything is typed, what was copied lately comes first, under Recent, then the rest");
        Check(model.CopiedText(gitHub) == "Username copied" && model.CopiedText(cloudflare) is null
            && quick.Rows[0].Copied == "Username copied",
            "the row of what was just copied says so");
        await model.CopyAsync(cloudflare, DetailKind.Password);
        Check(model.CopiedText(cloudflare) is { } clears && clears.StartsWith("Password copied · clears in ", StringComparison.Ordinal),
            "with the seconds until a password clears");
        // Ctrl+Shift+Enter copies the website's address, as the Mac's ⇧⌘Return its URL.
        var gitHubQuick = quick.Rows.First(row => row.Item.Name == "GitHub");
        var refusedWebsite = QuickCopies.Refused(gitHubQuick, QuickCopy.Website);
        var refusedNone = QuickCopies.Refused(quick.Rows.First(row => row.Item.Name == "Redis"), QuickCopy.Website);
        await QuickCopies.CopyAsync(model, gitHubQuick, QuickCopy.Website);
        Check(!refusedWebsite && refusedNone && model.CopiedText(gitHub) == "Website copied"
            && model.RecentItems.First().Name == "GitHub",
            "Ctrl+Shift+Enter copies a login's website, and its row says so; one without has the alert sound");
        quick.Query = "hetz";
        Check(quick.Rows is [{ Header: null, Item.Name: "Hetzner Cloud", Picked: true }, ..], "typing searches, and picks the first");
        // Choosing a related login searches as quick search does, archived ones too, last.
        string[] Choosable(string except, string[] leavingOut, string query) =>
            [.. model.LoginsToChoose(except, leavingOut, query).Select(item => item.Name)];
        Check(Choosable("1", [], "dreg") is ["Domain registrar", ..] && Choosable("1", [], "sam payroll") is ["Payroll", ..]
            && Choosable("1", [], "old ci") is [.., "Old CI server"],
            "choosing a related login finds it as quick search does: letters in order, words in any order, archived ones last");
        Check(Choosable("11", ["15"], "") is { Length: 13 } choosable && choosable[^1] == "Old CI server"
            && !choosable.Contains("Domain registrar") && !choosable.Contains("Google"),
            "with nothing typed, all but the login and those already related, archived ones last");

        // The list's search finds logins as quick search does, in its order: letters in
        // order, words in any order, the best first; in the Archive, archived ones the same way.
        model.Section = model.Sections.First();
        model.Search = "dreg";
        Check(model.Rows is [{ Name: "Domain registrar" }, ..], "the list's search finds a login by its letters in order");
        model.Search = "sam payroll";
        Check(model.Rows is [{ Name: "Payroll" }, ..], "and by words in any order, across its name and username");
        model.Search = "cloud";
        Check(model.Rows is [{ Name: "Cloudflare" }, { Name: "Hetzner Cloud" }, ..], "a name starting with what's typed comes first");
        model.Search = "";
        model.Section = Place(NavKind.Archive);
        model.Search = "ocis";
        Check(model.Rows is [{ Name: "Old CI server" }], "in the Archive, archived logins are found the same way");
        model.Search = "";
        model.Section = model.Sections.First();
        // As the list searches on each keystroke, with 5,000 logins: quick enough to keep up.
        var many = new SearchIndex(Enumerable.Range(0, 5000).Select(number => gitHub with
        {
            Id = $"many-{number}", Name = $"Login {number}", Username = $"user{number}@example.com",
            Url = $"https://site{number}.example.com",
        }), withArchived: true);
        many.Hits("warm up");
        var watch = System.Diagnostics.Stopwatch.StartNew();
        string[] typed = ["l", "login 4", "user42 prod", "lgn4", "usr42 prd", "xq"];
        foreach (var query in typed)
        {
            many.Hits(query);
        }
        var perSearch = watch.Elapsed.TotalMilliseconds / typed.Length;
        Check(perSearch < 50, $"searching 5,000 logins takes {perSearch:0.0} ms a keystroke");

        // A field shown rather than hidden: unlocked while editing, it's saved in its place,
        // shown on the login's page, copied as the username is, and found by search.
        model.Section = model.Sections.First();
        model.Selected = Row("Bank of Example");
        await model.EditAsync();
        var fieldEditor = model.Editor!;
        Check(fieldEditor.Fields is [{ Name: "PIN" }, ..] && fieldEditor.Fields.All(field => field is { Hidden: true, CanLock: true }),
            "fields start hidden, and can be shown");
        fieldEditor.AddField(new EditedField("Member number", "998877"));
        fieldEditor.Fields[0].Hidden = false;
        Check(fieldEditor.CanSave && fieldEditor.Fields[0] is { LockGlyph: "\uE785", ShownVisibility: System.Windows.Visibility.Visible }
            && fieldEditor.Fields[^1].Hidden,
            "unlocking one is a change, and it's typed in plainly; one added starts hidden");
        Check(await model.SaveAsync(), "Save");
        var shownBank = model.Selected!.Item;
        var pinRow = model.Details.FirstOrDefault(row => row.FieldName == "PIN");
        var pinValue = shownBank.ShownField("PIN") ?? "";
        Check(shownBank.Fields is ["PIN", .., "Member number"] && shownBank.ShownFields is [{ Name: "PIN" }] && pinValue.Length > 0
            && pinRow is { IsSecret: false } && pinRow.Value == pinValue
            && model.Details.First(row => row.FieldName == "Member number").IsSecret,
            "it's shown on the page in its place, the other still hidden");
        await model.CopyAsync(DetailKind.Field, "PIN");
        Check(model.CopiedText(shownBank) == "PIN copied", "copying it doesn't clear it later, as a username");
        Check(model.QuickSearch(pinValue).Any(item => item.Id == shownBank.Id), "search finds it by its value");
        await model.EditAsync();
        model.Editor!.Fields[0].Hidden = true;
        model.Editor.Fields.RemoveAt(model.Editor.Fields.Count - 1);
        Check(await model.SaveAsync() && model.Selected!.Item.ShownFields.Length == 0, "locked again, it's hidden");

        // Moved, by a handle or Alt+Up and Alt+Down: the order is saved, a shown field keeping
        // its place among the hidden ones.
        await model.EditAsync();
        var moving = model.Editor!;
        string[] fieldsBefore = [.. moving.Fields.Select(field => field.Name)];
        string[] moved = ["Card PIN", "Branch", .. fieldsBefore];
        moving.AddField(new EditedField("Branch", "Main Street", hidden: false));
        moving.AddField(new EditedField("Card PIN", "1111"));
        moving.MoveField(moving.Fields[^1], 0);
        moving.MoveField(moving.Fields.First(field => field.Name == "Branch"), 1);
        moving.MoveField(moving.Fields[0], -1);
        Check(moving.Fields.Select(field => field.Name).SequenceEqual(moved),
            "fields move to where they're put, and not past either end");
        Check(await model.SaveAsync() && model.Selected!.Item.Fields.SequenceEqual(moved)
            && model.Selected.Item.ShownFields is [{ Name: "Branch" }]
            && model.Details.Where(row => row.FieldName is not null).Select(row => row.FieldName).SequenceEqual(moved),
            "the new order is saved, and the login's page shows it");
        await model.EditAsync();
        model.Editor!.Fields.RemoveAt(1);
        model.Editor.Fields.RemoveAt(0);
        Check(await model.SaveAsync() && model.Selected!.Item.Fields.SequenceEqual(fieldsBefore), "and the fields removed again");

        model.Settings.QuickSearch = (QuickSearchShortcut)9;
        Check(model.Settings.QuickSearch == QuickSearchShortcut.CtrlShiftSpace && model.Settings.KeepRunning
            && model.ShortcutChoices.Select(choice => choice.Text).SequenceEqual(["Ctrl+Shift+Space", "Ctrl+Alt+K", "Ctrl+Alt+Shift+K", "Off"]),
            "quick search opens with Ctrl+Shift+Space unless changed, and closing the window keeps Keystead running");

        // Pictures: yours from any image, drawn 128 pixels square and signed by the core, and
        // everyone's beside their names; something that isn't a picture turned down.
        await model.RefreshPicturesAsync();
        Check(model.PictureOf(2) is not null && model.MyPicture is null, "Mo's picture shows; you have only your initials");
        var setProblem = await model.SetPictureAsync(DemoLogins.DemoPicture(System.Windows.Media.Colors.SteelBlue));
        Check(setProblem is null && model.MyPicture is System.Windows.Media.Imaging.BitmapSource { PixelWidth: 128, PixelHeight: 128 },
            "a picture you choose becomes yours, 128 pixels square");
        Check(await model.SetPictureAsync([1, 2, 3, 4]) is { Length: > 0 } && model.MyPicture is not null,
            "something that isn't a picture is turned down, and yours stays");
        Check(await model.RemovePictureAsync() is null && model.MyPicture is null, "Remove takes it away, for your initials");

        // Folders inside folders: a tree in the pane, closed to start with, those opened kept
        // by folder ID, a level that's no folder, and which entries take dragged logins.
        DemoLogins.Nested = true;
        var tree = new AppModel();
        await tree.ShowDemoAsync();
        string[] Tree() => [.. tree.Sections.Where(entry => entry.Kind == NavKind.Folder)
            .Select(entry => new string('-', entry.Depth) + entry.Title)];
        NavEntry TreeEntry(string name) => tree.Sections.First(entry => entry.Folder == name);
        Check(Tree() is ["Clients", "Databases", "Finance", "Production"] && TreeEntry("Clients") is { IsLevel: true, Fold.Expanded: false }
            && TreeEntry("Production") is { IsLevel: false, Fold.Expanded: false } && TreeEntry("Databases").Fold is null,
            "folders inside folders start closed, under the folder or level they're in");
        tree.SetFolderExpanded("Production", expanded: true);
        Check(Tree() is ["Clients", "Databases", "Finance", "Production", "-Staging"] && TreeEntry("Production").Fold!.Expanded
            && tree.Settings.ExpandedFolders is ["f1#1"], "opening one shows those inside it, and it's kept by folder ID");
        tree.Section = TreeEntry("Production / Staging");
        Check(tree.ListTitle == "Production / Staging" && tree.Rows.Select(row => row.Name).SequenceEqual(["Postgres primary"]),
            "a folder inside another lists its logins, under its whole name");
        tree.SetFolderExpanded("Production", expanded: false);
        Check(tree.Section?.Folder == "Production" && Tree() is ["Clients", "Databases", "Finance", "Production"]
            && tree.Settings.ExpandedFolders.Length == 0, "closing it while showing one inside shows it instead");
        tree.SetFolderExpanded("Production", expanded: true);
        tree.Lock();
        await tree.ShowDemoAsync();
        Check(Tree().Contains("-Staging"), "what's open stays open after locking");
        var levelProblem = await tree.CreateFolderAsync("Beta", "Clients", shareLikeParent: true);
        Check(levelProblem is null && tree.Section?.Folder == "Clients / Beta" && Tree().Contains("-Acme") && Tree().Contains("-Beta"),
            "New folder inside… a level makes one there, and shows it, opening the level");
        await tree.CreateFolderAsync("Replicas", "Databases", shareLikeParent: true);
        Check(tree.Section?.Folder == "Databases / Replicas" && Tree().Contains("-Replicas") && TreeEntry("Databases").Fold!.Expanded,
            "a new folder inside a closed one opens it, to show the new one");
        tree.Section = tree.Sections.First();
        var gitHubRow = tree.Rows.First(row => row.Name == "GitHub");
        tree.SelectRows([gitHubRow]);
        Check(tree.DraggedLogins(gitHubRow.Id) is [var dragged] && dragged == gitHubRow.Id
            && tree.DraggedLogins(tree.Rows.First(row => row.Name == "Analytics").Id).Count == 0,
            "a login drags on its own, and one from someone else's doesn't drag");
        string[] gitHubOnly = [gitHubRow.Id];
        var noFolder = tree.Sections.FirstOrDefault(entry => entry.Kind == NavKind.NoFolder);
        Check(tree.TakesLogins(TreeEntry("Databases"), gitHubOnly) && !tree.TakesLogins(TreeEntry("Production"), gitHubOnly)
            && !tree.TakesLogins(TreeEntry("Clients / Acme"), gitHubOnly) && !tree.TakesLogins(TreeEntry("Clients"), gitHubOnly)
            && !tree.TakesLogins(tree.Sections.First(), gitHubOnly) && noFolder is not null && tree.TakesLogins(noFolder, gitHubOnly),
            "a folder you can edit takes it, not the one it's in, one you can only view, a level or All logins; No folder does");
        tree.SelectRows([gitHubRow, tree.Rows.First(row => row.Name == "Cloudflare"), tree.Rows.First(row => row.Name == "Analytics")]);
        Check(tree.DraggedLogins(gitHubRow.Id).Count == 2, "a selected login brings the others selected that can move");

        // Dragging folders: one you manage drags, and a level; it goes into another folder or
        // level, or onto the Folders heading out to the top, but not into itself or one
        // inside it, nor where it is. Replicas, yours alone, moves unasked; Production, shared
        // with Mo, asks first, says the folder inside goes with it, and opens Finance to show
        // it. Not beside a folder with its name.
        var heading = tree.Sections.First(entry => entry.HasAdd);
        Check(tree.CanDragFolder(TreeEntry("Production")) && tree.CanDragFolder(TreeEntry("Clients"))
            && !tree.CanDragFolder(TreeEntry("Databases")) && !tree.CanDragFolder(TreeEntry("Clients / Acme")),
            "a folder you manage drags, and a level; one you only edit or view doesn't");
        Check(tree.TakesFolder(TreeEntry("Finance"), "Databases / Replicas") && tree.TakesFolder(heading, "Databases / Replicas")
            && tree.TakesFolder(TreeEntry("Clients / Acme"), "Databases / Replicas")
            && !tree.TakesFolder(TreeEntry("Databases"), "Databases / Replicas")
            && !tree.TakesFolder(TreeEntry("Production / Staging"), "Production") && !tree.TakesFolder(TreeEntry("Production"), "Production")
            && !tree.TakesFolder(heading, "Production") && !tree.TakesFolder(tree.Sections.First(), "Production"),
            "a folder goes into another, or out onto the heading; not into itself or one inside it, nor where it is");
        var (replicasPlan, _) = await tree.FolderMoveAsync("Databases / Replicas", null);
        Check(replicasPlan is { Name: "Replicas", SeenByOthers: false, Inside: 0 }
            && await tree.MoveFolderAsync("Databases / Replicas", null) is null && Tree().Contains("Replicas")
            && !tree.FolderNames.Contains("Databases / Replicas") && tree.Notice == "Moved “Databases / Replicas” to “Replicas”.",
            "a folder only you can open moves out to the top unasked");
        var (productionPlan, _) = await tree.FolderMoveAsync("Production", "Finance");
        var productionWords = productionPlan is null ? default : AppModel.FolderMoveWords("Production", "Finance", productionPlan);
        Check(productionPlan is { Name: "Finance / Production", SeenByOthers: true, Inside: 1 }
            && productionWords.Title == "Move “Production” into “Finance”?"
            && productionWords.Text == "Everyone who can open it will see it there. Who can open it stays the same: moving it doesn't "
                + "share it with the people in “Finance”. The folder inside it goes with it.",
            "moving a folder Mo can open asks first, saying the folder inside goes with it");
        Check(await tree.MoveFolderAsync("Production", "Finance") is null
            && tree.FolderNames.Contains("Finance / Production / Staging") && TreeEntry("Finance").Fold!.Expanded
            && TreeEntry("Finance / Production").Fold!.Expanded,
            "it moves with the folder inside it, opening Finance to show it, and stays open");
        Check(await tree.MoveFolderAsync("Finance / Production", null) is null && TreeEntry("Production").Fold!.Expanded
            && tree.FolderNames.Contains("Production / Staging"), "and back out to the top");
        await tree.CreateFolderAsync("Staging", null, shareLikeParent: false);
        var (clash, clashProblem) = await tree.FolderMoveAsync("Production / Staging", null);
        Check(clash is null && clashProblem?.Contains("already a folder", StringComparison.Ordinal) == true,
            "not beside a folder with its name");
        await tree.DeleteFolderAsync("Staging", (await tree.FolderDeletionAsync("Staging"))!, withInside: false);
        await tree.MoveFolderAsync("Replicas", "Databases");

        // Archiving a folder as a whole: under Archive with the folder inside it, its logins
        // listed there, Archive itself keeping only those archived on their own, and back.
        var (archiveText, takesReason, archives) = tree.ArchiveFolderText("Production");
        Check(archives && takesReason && archiveText.StartsWith("The 5 logins in it and the folders inside it leave", StringComparison.Ordinal)
            && archiveText.EndsWith("One already archived on its own stays as it is.", StringComparison.Ordinal),
            "Archive folder… says what it takes, with the folders inside it, and what was archived on its own");
        Check(await tree.ArchiveFolderAsync("Production", "Contract ended") is null
            && !tree.Sections.Any(entry => entry is { Archived: false, Folder: "Production" })
            && tree.Sections.SkipWhile(entry => entry.Kind != NavKind.Archive).Skip(1).FirstOrDefault() is { Archived: true, Folder: "Production", Depth: 1, Fold: not null }
            && tree.Sections.First(entry => entry.Kind == NavKind.Archive).Fold is { Expanded: true },
            "the folder leaves Folders for Archive, with the one inside it");
        tree.Section = tree.Sections.First(entry => entry.Kind == NavKind.Archive);
        Check(tree.Rows.Count == 0, "Archive itself lists only logins archived on their own");
        tree.Search = "github";
        Check(tree.Section?.Kind == NavKind.Archive && tree.Rows is [{ Name: "GitHub", Item.ArchivedAt: not null }, ..],
            "but a search there finds those in the folders under it, and stays there");
        tree.Search = "zzzz";
        Check(tree.ListIsEmpty && tree.EmptyAction == EmptyActions.SearchAll
            && tree.EmptyText.StartsWith("No archived logins match", StringComparison.Ordinal), "with none found, it offers all logins");
        tree.Search = "payroll";
        var noneArchived = tree.Rows.Count;
        tree.SearchAllLogins();
        Check(noneArchived == 0 && tree.Section?.Kind == NavKind.AllLogins && tree.Search == "payroll" && tree.Rows is [{ Name: "Payroll" }, ..],
            "and looks there for the same");
        tree.Search = "";
        Check(tree.Section?.Kind == NavKind.Archive && !tree.SearchHint.Contains('0'), "clearing it goes back to the Archive");
        tree.Section = tree.Sections.First(entry => entry is { Archived: true, Folder: "Production" });
        Check(tree.Rows.Count == 5 && tree.Rows.All(row => row.Item.ArchivedAt is not null)
            && tree.Rows.First(row => row.Name == "Old CI server").Item.ArchiveReason == "Replaced by GitHub Actions",
            "the archived folder lists its logins, the one archived on its own keeping why");
        tree.Search = "github";
        Check(tree.Section is { Archived: true, Folder: "Production" } && tree.Rows is [{ Name: "GitHub" }, ..], "and searches its own");
        tree.Search = "";
        await tree.UnarchiveFolderAsync("Production");
        Check(tree.Sections.Any(entry => entry is { Archived: false, Folder: "Production" })
            && tree.LoginsInside("Production").Count(item => item.ArchivedAt is not null) == 1,
            "Unarchive folder brings it back, the one archived on its own staying archived");
        await tree.CreateFolderAsync("Empty", null, shareLikeParent: false);
        Check(!tree.CanArchiveFolder("Empty") && !tree.CanArchiveFolder("Finance") && tree.CanArchiveFolder("Production"),
            "an empty folder is for deleting, and only its managers archive one");

        // Several folders at once: selected together, their logins listed together, any
        // other row (or a level) going alone, and deleted together, asked once.
        NavEntry Live(string name) => tree.Sections.First(entry => entry is { Kind: NavKind.Folder, Archived: false } && entry.Folder == name);
        tree.ShowPlaces([Live("Databases"), Live("Finance")], Live("Finance"));
        Check(tree.SeveralFolders is ["Databases", "Finance"] && tree.ListTitle == "2 folders"
            && tree.Rows.Select(row => row.Name).Order().SequenceEqual(["Bank of Example", "Payroll", "Redis"]),
            "Ctrl-clicked folders go together, listing their logins together");
        tree.Search = "github";
        var searchedAll = tree.Section?.Kind == NavKind.AllLogins && tree.SeveralFolders.Count == 0;
        tree.Search = "";
        Check(searchedAll && tree.SeveralFolders is ["Databases", "Finance"] && tree.Rows.Count == 3,
            "a search goes from them to all logins, and back to them");
        tree.ShowPlaces([Live("Finance")], Live("Finance"));
        Check(tree.SeveralFolders.Count == 0 && tree.Section?.Folder == "Finance" && tree.Rows.Count == 2,
            "a click on one of them shows it alone");
        tree.ShowPlaces([Live("Databases"), tree.Sections.First()], tree.Sections.First());
        var withLevel = tree.Sections.First(entry => entry.IsLevel);
        var mixedAlone = tree.SeveralFolders.Count == 0 && tree.Section == tree.Sections.First();
        tree.ShowPlaces([withLevel, Live("Databases")], Live("Databases"));
        Check(mixedAlone && tree.SeveralFolders.Count == 0 && tree.Section?.Folder == "Databases",
            "any other row, or a level, goes alone");
        var bothPlan = await tree.FolderDeletionAsync("Empty", "Clients / Beta");
        Check(bothPlan is { Folders.Length: 2 } && AppModel.DeleteFolderWords(bothPlan, withInside: false).Action == "Delete 2 folders",
            "Delete 2 folders… asks once for both");
        await tree.DeleteFolderAsync("Empty", bothPlan!, withInside: false);
        Check(!tree.FolderNames.Contains("Empty") && !tree.FolderNames.Contains("Clients / Beta"), "and deletes both");

        // An empty list says why, with a way on; and locking keeps your place.
        tree.Section = tree.Sections.First();
        tree.Search = "zzzz";
        Check(tree.ListIsEmpty && tree.EmptyAction == EmptyActions.ClearSearch && tree.EmptyGlyph == "\uE721"
            && tree.EmptyHint.Length > 0, "a search that finds nothing offers to clear it");
        tree.Search = "";
        tree.Section = tree.Sections.First(entry => entry.Kind == NavKind.NoFolder);
        tree.SelectRows([.. tree.Rows]);
        await tree.MoveSeveralAsync("Databases");
        Check(tree.Section?.Kind == NavKind.NoFolder && tree.ListIsEmpty && tree.EmptyAction == EmptyActions.NewLogin
            && tree.EmptyHint.StartsWith("Logins you add outside folders", StringComparison.Ordinal),
            "No folder stays once its last login leaves, saying what goes there");
        tree.Section = Live("Finance");
        tree.SelectRows([tree.Rows.First(row => row.Name == "Payroll")]);
        tree.Lock();
        await tree.ShowDemoAsync();
        Check(tree.Section is { Folder: "Finance" } && tree.Selected?.Name == "Payroll",
            "unlocking brings you back to the folder and login you were on");
        DemoLogins.Nested = false;

        await CheckKeptSelectionAsync(Check);

        // Duplicate: a copy with everything GitHub has, one-time code and all, in its folder,
        // added only on Save; another named on from it; one with a picture keeps it; and one
        // shared with you, which you can only view, copied as yours alone.
        model.Section = model.Sections.First();
        model.Selected = Row("GitHub");
        var original = Row("GitHub").Item;
        await model.EditAsync();
        var beforeCopy = model.Editor!.Saved();
        model.StopEditing();
        model.Duplicate();
        await Settle();
        var copying = model.Editor;
        var copied = copying?.Saved();
        Check(copying is { IsNew: true, IsCopy: true, CanSave: true, Name: "GitHub - Copy" } && copying.Item.Folder == original.Folder
            && model.Rows[0] is { Id: LoginEditor.NewLoginId, Name: "GitHub - Copy" } && model.Selected == model.Rows[0],
            "Duplicate starts “GitHub - Copy” in GitHub's folder, at the top, ready to save as it is");
        Check(copied is not null && copied.Username == beforeCopy.Username && copied.Url == beforeCopy.Url
            && copied.Password == beforeCopy.Password && copied.Notes == beforeCopy.Notes && copied.OneTimeCode == beforeCopy.OneTimeCode
            && copied.OneTimeCode.Length > 0 && copied.Fields.SequenceEqual(beforeCopy.Fields) && copied.Description == beforeCopy.Description
            && copied.TileColor == beforeCopy.TileColor && copied.TileIcon == beforeCopy.TileIcon && copied.SignIn == beforeCopy.SignIn
            && copied.Related.SequenceEqual(beforeCopy.Related),
            "with everything GitHub has, its password and one-time code too");
        Check(await model.SaveAsync() && model.Editor is null
            && model.Selected?.Item is { Name: "GitHub - Copy", HasOneTimeCode: true, Role: Role.Manage, SharedWithMe: false } saved
            && saved.Folder == original.Folder && saved.Id != original.Id,
            "Save adds it, selected, a login of its own");
        model.Selected = Row("GitHub");
        model.Duplicate();
        await Settle();
        Check(model.Editor is { Name: "GitHub - Copy (2)" }, "the next copy is “GitHub - Copy (2)”");
        model.StopEditing();
        Check(model.Editor is null && model.Rows.All(row => row.Id != LoginEditor.NewLoginId) && model.Selected?.Name == "GitHub",
            "Cancel drops it, and GitHub is selected again");
        model.SelectRows([Row("Cloudflare"), Row("Hetzner Cloud")]);
        await model.UseSiteIconsAsync();
        model.Selected = Row("Cloudflare");
        model.Duplicate();
        await Settle();
        _ = model.Rows[0].Image;
        await Settle();
        Check(Row("Cloudflare").Item.TileImageId.Length > 0 && model.Editor is { HasTileImage: true, TileImageChanged: true }
            && model.Rows[0].ImageVisibility == System.Windows.Visibility.Visible,
            "a copy of Cloudflare keeps its site icon, shown on its row too");
        model.StopEditing();
        model.Selected = Row("Analytics");
        model.Duplicate();
        await Settle();
        Check(model.Editor is { IsCopy: true, Name: "Analytics - Copy", CanSave: true } && model.Editor.Item.Folder is null
            && model.Section?.Kind == NavKind.AllLogins,
            "a copy of Analytics, which Mo shares with you to view, is yours alone");
        Check(await model.SaveAsync()
            && model.Selected?.Item is { Name: "Analytics - Copy", Folder: null, Owner: null, SharedWithMe: false, Role: Role.Manage },
            "and saved as yours");

        // Locking drops the editor.
        model.Selected = Row("Bank of Example");
        await model.EditAsync();
        model.Editor!.Password = "unsaved";
        model.Lock();
        Check(model.Editor is null, "locking ends editing, unsaved");

        // Choosing how this PC unlocks, after a setup form, as the window's buttons do.
        var setting = new AppModel { Phase = Phase.NewServer };
        var setUp = 0;
        Task StopsSettingUp()
        {
            setUp++;
            setting.Message = "Couldn't reach the server.";
            return Task.CompletedTask;
        }
        await setting.ChooseUnlockAsync("Set up", StopsSettingUp, null);
        Check(setting.Phase == Phase.ChooseUnlock && setting.UnlockActionName == "Set up" && setUp == 0,
            "a setup form goes on to choosing how to unlock, whose button says what the form does");
        setting.GoBackInSetup();
        Check(setting.Phase == Phase.NewServer && setUp == 0, "Back goes from the choice to the form, setting up nothing");
        setting.GoBackInSetup();
        Check(setting.Phase == Phase.Welcome && setting.SetupForward == Phase.NewServer, "then to the first page, and Forward to the form again");
        setting.GoBackInSetup();
        Check(setting.Phase == Phase.Welcome && setting.SetupForward == Phase.NewServer, "where Back goes nowhere further");
        setting.Phase = Phase.NewServer;
        Check(setting.SetupForward == Phase.ChooseUnlock, "Forward then goes on to the choice");
        setting.GoBackInSetup();
        setting.Phase = Phase.Recover;
        Check(setting.SetupForward is null, "but not once another way is taken");
        setting.Phase = Phase.RecoverWithHelp;
        setting.GoBackInSetup();
        Check(setting.Phase == Phase.Recover && setting.SetupForward == Phase.RecoverWithHelp,
            "recovering with the owner's help goes back to the Recovery Kit");
        setting.Phase = Phase.NewServer;
        await setting.ChooseUnlockAsync("Set up", StopsSettingUp, null);
        await setting.FinishChoosingUnlockAsync("a Keystead password");
        Check(setUp == 1 && setting.Phase == Phase.NewServer && setting.Message == "Couldn't reach the server.",
            "setting up that stops goes back to the form it came from, which says why");

        // The account page's Security row, in the demo.
        var unlocking = new AppModel();
        await unlocking.ShowDemoAsync();
        Check(unlocking.UnlockWays == "Windows Hello" && unlocking.ApprovalTip == "Windows Hello asks first",
            "the account page says Windows Hello unlocks, and approvals say it asks");
        var tooShort = await unlocking.SetPasswordAsync("short");
        var set = await unlocking.SetPasswordAsync("long enough");
        Check(!tooShort && set && unlocking.UnlocksWithPassword
            && unlocking.UnlockWays == "Windows Hello or your Keystead password"
            && unlocking.ApprovalTip == "Asks for your Keystead password first",
            "a Keystead password shorter than 8 characters won't do; one that will unlocks beside Windows Hello");
        await unlocking.StopPasswordAsync();
        Check(!unlocking.UnlocksWithPassword && unlocking.UnlockWays == "Windows Hello",
            "Use Windows Hello only goes back to Windows Hello alone");

        await CheckClipboardAsync(Check);
        await CheckCopyKeysAsync(Check);
        await CheckFoldingAsync(Check);
        await CheckFolderDraggingAsync(Check);
        await CheckFieldDraggingAsync(Check);

        report(failed ? "Some steps FAILED" : "All steps passed");
        return !failed;
    }

    /// Going from one place to another: the login you have stays selected if it's listed there;
    /// otherwise the one that place last had comes back, as on the Mac.
    private static async Task CheckKeptSelectionAsync(Action<bool, string> check)
    {
        var model = new AppModel();
        await model.ShowDemoAsync();
        NavEntry Folder(string name) => model.Sections.First(entry => entry is { Kind: NavKind.Folder } && entry.Folder == name);
        void Go(string folder) => model.Section = Folder(folder);
        void GoTo(NavKind kind) => model.Section = model.Sections.First(entry => entry.Kind == kind);
        void Pick(params string[] names) => model.SelectRows([.. model.Rows.Where(row => names.Contains(row.Name))]);
        string Picked() => model.HasSeveral ? string.Join(", ", model.Several.Select(row => row.Name)) : model.Selected?.Name ?? "none";

        GoTo(NavKind.AllLogins);
        Pick("GitHub");
        Go("Finance");
        var finance = Picked();
        GoTo(NavKind.AllLogins);
        check(finance == "Bank of Example" && Picked() == "GitHub",
            "All logins brings back GitHub after Finance, which shows its first login on its own");
        Go("Finance");
        Pick("Payroll");
        Go("Production");
        Pick("Cloudflare");
        Go("Finance");
        var payroll = Picked();
        Go("Production");
        check(payroll == "Payroll" && Picked() == "Cloudflare", "each folder brings back the login it last had");
        // Which goes for one brought back too.
        GoTo(NavKind.AllLogins);
        check(Picked() == "Cloudflare", "a login picked in a folder stays selected in All logins, which has it too");
        Go("Finance");
        GoTo(NavKind.AllLogins);
        Pick("Bank of Example");
        Go("Finance");
        check(Picked() == "Bank of Example", "and one picked in All logins in its folder, instead of the folder's last");

        // A folder's first login, once it's used, is one you picked.
        Go("Databases");
        model.KeepSelected();
        GoTo(NavKind.AllLogins);
        check(Picked() == "Postgres primary", "a folder's first login, once clicked, stays selected in All logins");

        // None, and several.
        Go("Finance");
        model.Deselect();
        Go("Databases");
        Go("Finance");
        check(Picked() == "none", "a folder left with none selected still has none");
        Go("Production");
        Pick("AWS root", "GitHub");
        Go("Finance");
        Go("Production");
        check(Picked() == "AWS root, GitHub", "several selected come back too");
        model.ShowPlaces([Folder("Databases"), Folder("Finance")], Folder("Finance"));
        Pick("Redis");
        Go("Production");
        model.ShowPlaces([Folder("Databases"), Folder("Finance")], Folder("Finance"));
        check(Picked() == "Redis" && model.SeveralFolders.Count == 2, "two folders shown together bring back theirs");

        // Pages without logins, a reload, a login followed, a new one dropped, a search.
        Go("Production");
        Pick("Cloudflare");
        GoTo(NavKind.People);
        Go("Finance");
        model.RefilterForMeasure();
        Go("Production");
        check(Picked() == "Cloudflare", "also after People, and as the list reloads");
        model.ShowLogin("8");
        var followed = Picked();
        Go("Production");
        check(followed == "Payroll" && Picked() == "Cloudflare", "a login followed to another folder leaves this one's as it was");
        model.NewLogin();
        await Dispatcher.Yield(DispatcherPriority.ContextIdle);
        Go("Finance");
        Go("Production");
        check(model.Editor is null && Picked() == "Cloudflare", "a new login, left unchanged, too");
        model.Search = "payroll";
        var found = Picked();
        model.Search = "";
        check(found == "Payroll" && Picked() == "Cloudflare", "a search started in a folder goes back to its login");
        GoTo(NavKind.AllLogins);
        Pick("GitHub");
        GoTo(NavKind.NoFolder);
        model.Search = "payroll";
        model.Search = "";
        GoTo(NavKind.AllLogins);
        check(Picked() == "GitHub", "and All logins doesn't take the one it found");

        // Locking: the place you were in has what it had, and the others theirs.
        GoTo(NavKind.AllLogins);
        Pick("Bank of Example");
        Go("Finance");
        Pick("Payroll");
        model.Lock();
        await model.ShowDemoAsync();
        check(model.Section?.Folder == "Finance" && Picked() == "Payroll", "unlocking brings back the folder's login, not All logins' one in it");
        Go("Production");
        check(Picked() == "Cloudflare", "and the other folders theirs");
        model.Search = "payroll";
        model.Lock();
        await model.ShowDemoAsync();
        check(model.Section?.Kind == NavKind.AllLogins && Picked() == "Payroll", "locked while searching, the login found is shown");
        Go("Production");
        Pick("AWS root", "GitHub");
        model.Lock();
        await model.ShowDemoAsync();
        check(model.Section?.Folder == "Production" && Picked() == "AWS root, GitHub", "several selected come back after unlocking");

        // In the window, too short for All logins: the login brought back is in view, also once
        // unlocked.
        var window = new MainWindow(model, live: false) { Width = 1200, Height = 460 };
        window.Show();
        async Task<bool> InViewAsync()
        {
            await Dispatcher.Yield(DispatcherPriority.ContextIdle);
            var list = window.LoginList;
            return model.Selected is { } shown && list.SelectedItem == shown
                && list.ItemContainerGenerator.ContainerFromItem(shown) is FrameworkElement { ActualHeight: > 0 } row
                && row.TranslatePoint(new Point(0, 0), list).Y is >= 0 and var top && top + row.ActualHeight <= list.ActualHeight;
        }
        GoTo(NavKind.AllLogins);
        Pick(model.Rows[0].Name);
        window.LoginList.ScrollIntoView(model.Rows[0]);
        var firstInView = await InViewAsync();
        model.SelectRows([model.Rows[^1]]);
        var lastOutOfView = !await InViewAsync();
        var last = Picked();
        GoTo(NavKind.NoFolder);
        var elsewhereInView = await InViewAsync();
        GoTo(NavKind.AllLogins);
        check(firstInView && lastOutOfView && elsewhereInView && Picked() == last && await InViewAsync(),
            $"the window shows {last}, the last of all logins, on coming back to it");
        window.LoginList.ScrollIntoView(model.Rows[0]);
        var scrolledAway = !await InViewAsync();
        model.Lock();
        await Dispatcher.Yield(DispatcherPriority.ContextIdle);
        await model.ShowDemoAsync();
        check(scrolledAway && Picked() == last && await InViewAsync(), "and once unlocked");
        window.Close();
    }

    /// Folders opening and closing in the navigation pane: at every step the rows are drawn
    /// without a jump or one over another, and when it's over they're all in their places.
    private static async Task CheckFoldingAsync(Action<bool, string> check)
    {
        var nested = DemoLogins.Nested;
        DemoLogins.Nested = true;
        var model = new AppModel();
        await model.ShowDemoAsync();
        DemoLogins.Nested = nested;
        for (var index = 1; index <= 30; index++)
        {
            await model.CreateFolderAsync($"Projects / {index:00}", null, shareLikeParent: false);
        }
        foreach (var name in new[] { "Production", "Projects", "Clients" })
        {
            model.SetFolderExpanded(name, expanded: false);
        }
        model.Section = model.Sections.First(entry => entry.Kind == NavKind.AllLogins);
        var window = new MainWindow(model, live: false) { Width = 1200, Height = 900 };
        window.Show();
        await Dispatcher.Yield(DispatcherPriority.ContextIdle);

        Dictionary<string, (double Top, double Shown, double Opacity)> Rows() =>
            window.DrawnRows().ToDictionary(row => row.Name, row => (row.Top, row.Shown, row.Opacity));
        // Folds with the motion held at a step, and what's drawn there.
        Dictionary<string, (double Top, double Shown, double Opacity)> At(string folder, double step)
        {
            window.HoldsFoldAt = step;
            window.FoldForCheck(folder);
            window.HoldsFoldAt = null;
            return Rows();
        }
        bool Same(double one, double other) => Math.Abs(one - other) < 0.6;
        // No row drawn over the next: each shows at most down to where the next begins.
        bool Apart(Dictionary<string, (double Top, double Shown, double Opacity)> rows) =>
            rows.Values.Where(row => row.Shown > 0.5).OrderBy(row => row.Top).ToList() is var drawn
            && drawn.Zip(drawn.Skip(1)).All(pair => pair.First.Top + pair.First.Shown <= pair.Second.Top + 0.6);

        var shut = Rows();
        var opening = At("Production", 0);
        check(shut.All(row => Same(opening[row.Key].Top, row.Value.Top)) && opening["Production / Staging"].Shown < 0.5,
            "a folder opening starts with every row where it was and its own not showing yet");
        window.FoldForCheck("Production");
        window.EndFoldForCheck();
        var half = At("Production", 0.5);
        var high = shut["Projects"].Top - shut["Production"].Top;
        check(Same(half["Projects"].Top, shut["Projects"].Top + high / 2) && Same(half["Production / Staging"].Shown, high / 2)
            && half["Production / Staging"].Opacity == 0.5 && Apart(half),
            "half way, the rows below are half a row down and it half shows, none over another");
        // Closed again from there, before it was open.
        var back = At("Production", 0);
        check(shut.Keys.All(name => Same(back[name].Top, half[name].Top))
            && window.LeavingRows() is [var leaving] && leaving.Name == "Production / Staging" && Same(leaving.Top, half["Production / Staging"].Top) && Same(leaving.Shown, high / 2)
            && leaving.Opacity == 0.5,
            "closed half way, it goes back from where it is");
        window.EndFoldForCheck();
        check(window.FoldIsOver && shut.All(row => Rows()[row.Key] == row.Value), "and ends as it was before");
        var stays = window.SectionList.ItemContainerGenerator.ContainerFromIndex(10);
        window.FoldForCheck("Production");
        window.EndFoldForCheck();
        window.FoldForCheck("Production");
        window.EndFoldForCheck();
        check(stays is not null && ReferenceEquals(stays, window.SectionList.ItemContainerGenerator.ContainerFromIndex(10)),
            "the folder's own row stays the same one, so the pointer's highlight and its tooltip do too");

        window.FoldForCheck("Production");
        window.EndFoldForCheck();
        var wide = Rows();
        var closing = At("Production", 0);
        check(closing.All(row => Same(wide[row.Key].Top, row.Value.Top))
            && window.LeavingRows() is [var whole] && Same(whole.Top, wide["Production / Staging"].Top) && Same(whole.Shown, high) && whole.Opacity == 1,
            "a folder closing starts with every row where it was, its own too");
        window.EndFoldForCheck();
        var nearly = At("Production", 1);
        check(nearly.All(row => Same(wide[row.Key].Top, row.Value.Top)) && Apart(nearly), "and opening ends with every row in its place");
        window.EndFoldForCheck();

        // One with more inside than the pane has room for: those below leave by its foot.
        window.FoldForCheck("Production");
        window.EndFoldForCheck();
        var foot = Rows()["No folder"];
        var many = At("Projects", 0);
        check(window.LeavingRows() is [{ Name: "No folder" } pushed, ..] && Same(pushed.Top, foot.Top) && many["Projects / 01"].Shown < 0.5,
            "opening one that fills the pane starts with those below it still where they were");
        window.EndFoldForCheck();
        var full = Rows();
        var middle = At("Projects", 0.5);
        var left = window.LeavingRows();
        check(left.Count > 5 && Same(left[0].Top, full["Projects / 01"].Top) && Apart(middle)
            && left.All(row => row.Top + row.Shown <= middle["No folder"].Top + 0.6 || row.Shown < 0.5),
            "and closing it half way has them on the way back up");
        window.EndFoldForCheck();
        check(window.FoldIsOver && Same(Rows()["No folder"].Top, foot.Top), "and ends with them where they were");

        // On its own clock, or at once with Windows' animation effects off.
        window.FoldForCheck("Production");
        var clock = System.Diagnostics.Stopwatch.StartNew();
        while (!window.FoldIsOver && clock.ElapsedMilliseconds < 3000)
        {
            await Task.Delay(20);
        }
        check(window.FoldIsOver && wide.All(row => Rows()[row.Key] == row.Value),
            $"left alone, it's over in {clock.ElapsedMilliseconds} ms{(SystemParameters.ClientAreaAnimation ? "" : ", animation effects being off")}");

        var animations = MainWindow.Animations;
        MainWindow.Animations = false;
        window.FoldForCheck("Production");
        var still = window.FoldIsOver && !Rows().ContainsKey("Production / Staging");
        window.FoldForCheck("Production");
        check(still && window.FoldIsOver && wide.All(row => Rows()[row.Key] == row.Value), "with animations off, folders open and close at once");
        MainWindow.Animations = animations;

        // Rows change above and below two folders selected together, as after a sync.
        window.SectionList.SelectedItems.Clear();
        foreach (var name in new[] { "Databases", "Finance" })
        {
            window.SectionList.SelectedItems.Add(model.Sections.First(entry => entry.Folder == name));
        }
        var together = model.SeveralFolders.Count == 2;
        await model.MoveFolderAsync("Clients / Acme", "Production");
        check(together && model.Sections.Any(entry => entry.Folder == "Production / Acme")
            && model.SeveralFolders is ["Databases", "Finance"] && window.SectionList.SelectedItems.Count == 2,
            "two folders selected together stay so while the rows around them change");
        window.Close();
    }

    /// Folders dragged in the navigation pane: which row is lit as the pointer passes over them,
    /// and the rows sliding to their places after a drop.
    private static async Task CheckFolderDraggingAsync(Action<bool, string> check)
    {
        var nested = DemoLogins.Nested;
        DemoLogins.Nested = true;
        var model = new AppModel();
        await model.ShowDemoAsync();
        DemoLogins.Nested = nested;
        foreach (var name in new[] { "Alpha", "Alpha / One", "Mike", "Zulu" })
        {
            await model.CreateFolderAsync(name, null, shareLikeParent: false);
        }
        foreach (var name in new[] { "Alpha", "Production", "Clients" })
        {
            model.SetFolderExpanded(name, expanded: false);
        }
        model.Section = model.Sections.First(entry => entry.Folder == "Alpha");
        var window = new MainWindow(model, live: false) { Width = 1200, Height = 1000 };
        // Its page doesn't slide in, which moves the pane as this measures it.
        var animations = MainWindow.Animations;
        MainWindow.Animations = false;
        window.Show();
        await Dispatcher.Yield(DispatcherPriority.ContextIdle);

        Dictionary<string, double> Rows() => window.DrawnRows().ToDictionary(row => row.Name, row => row.Top);
        bool Same(double one, double other) => Math.Abs(one - other) < 0.6;
        async Task Until(Func<bool> done)
        {
            var clock = System.Diagnostics.Stopwatch.StartNew();
            while (!done() && clock.ElapsedMilliseconds < 3000)
            {
                await Task.Delay(20);
            }
        }

        var before = Rows();
        window.LiftFolderForCheck("Alpha");
        // Down over every row, a little at a time.
        var seen = new List<string>();
        var (gaps, wrong) = (0, 0);
        for (var y = before["Folders"] + 1; y < before["No folder"] + 20; y += 0.5)
        {
            var (row, takes, lit) = window.AimForCheck(y);
            gaps += row is null ? 1 : 0;
            wrong += takes != (lit is not null) || (lit is not null && lit != row) ? 1 : 0;
            if (lit is not null && (seen.Count == 0 || seen[^1] != lit))
            {
                seen.Add(lit);
            }
        }
        check(gaps == 0 && wrong == 0, "a folder dragged down the pane is always over a row, with no gaps between them");
        check(string.Join(", ", seen) == "folder Clients, folder Databases, folder Finance, folder Mike, folder Production, folder Zulu",
            $"each folder that takes it is lit once, in turn: {string.Join(", ", seen)}");
        window.AimForCheck(before["Production"] + 3);
        var opens = window.OpensUnderDragForCheck;
        window.AimForCheck(before["Alpha"] + 10);
        check(opens && !window.OpensUnderDragForCheck, "a closed folder under it opens after a moment, but not the one dragged");
        window.AimForCheck(before["Mike"] + 3);
        check(window.LightForCheck is { } light && light.Top >= before["Mike"] && light.Bottom <= before["Production"] && window.CardShows,
            "the light is within its row, and the card shows");
        MainWindow.Animations = animations;

        // Dropped: what's drawn as the rows start on their way, and at its end.
        window.HoldsFoldAt = 0;
        await window.DropForCheck("Mike");
        window.HoldsFoldAt = null;
        var start = Rows();
        var (icon, card) = window.IconsForCheck("Mike / Alpha");
        check(before.Keys.Where(name => name != "Alpha").All(name => Same(start[name], before[name])) && !start.ContainsKey("Alpha")
            && Same(icon.X, card.X) && Same(icon.Y, card.Y),
            "let go, the others start from where they were, and the folder from its card");
        check(model.ShownFolder == "Mike / Alpha" && window.CardShows && window.LightForCheck is { } still && Same(still.Top, before["Mike"] + 1),
            "it's still the one shown, and its new folder still lit");
        window.EndFoldForCheck();
        await Until(() => !window.CardShows);
        var after = Rows();
        var high = before["Mike"] - before["Finance"];
        check(window.FoldIsOver && !window.CardShows && window.LightForCheck is null
            && Same(after["Mike"], before["Mike"] - high) && Same(after["Mike / Alpha"], before["Mike"]) && Same(after["Zulu"], before["Zulu"]),
            "then all are in their places, the card gone and nothing lit");

        // Out to the top on its own clock, open this time: the folder inside goes with it.
        window.FoldForCheck("Mike / Alpha");
        window.EndFoldForCheck();
        window.LiftFolderForCheck("Mike / Alpha");
        window.AimForCheck(after["Folders"] + 10);
        var heading = window.LightForCheck is not null;
        await window.DropForCheck(null);
        await Until(() => window.FoldIsOver && !window.CardShows);
        var top = Rows();
        check(heading && window.FoldIsOver && !window.CardShows && window.LightForCheck is null && Same(top["Alpha"], before["Alpha"])
            && Same(top["Alpha / One"], before["Alpha"] + high) && Same(top["Clients"], before["Clients"] + high),
            "out to the top by the Folders heading, it stays open and ends in its place");

        // One that can't be moved there goes back.
        window.LiftFolderForCheck("Zulu");
        await model.CreateFolderAsync("Mike / Zulu", null, shareLikeParent: false);
        await window.DropForCheck("Mike");
        await Until(() => !window.CardShows);
        check(!window.CardShows && window.LightForCheck is null && Rows().ContainsKey("Zulu") && model.Message is not null,
            "one that can't go there says so, its card gone and nothing lit");

        // With a slow server: there at once, a ring on its row until the server has it there.
        model.Message = null;
        NavEntry Row(string folder) => model.Sections.First(entry => entry.Kind == NavKind.Folder && entry.Folder == folder);
        bool Rings(string folder) => model.Sections.FirstOrDefault(entry => entry.Folder == folder) is { Moving.Shows: true };
        model.Section = Row("Alpha");
        DemoLogins.JobDelay = TimeSpan.FromMilliseconds(150);
        try
        {
            window.LiftFolderForCheck("Alpha");
            var clock = System.Diagnostics.Stopwatch.StartNew();
            var dropped = window.DropForCheck("Finance");
            await Until(() => Rings("Finance / Alpha"));
            var shown = clock.ElapsedMilliseconds;
            check(!dropped.IsCompleted && shown < 140 && Rings("Finance / Alpha") && !Rings("Finance / Alpha / One") && model.ShownFolder == "Finance / Alpha"
                && !model.FolderNames.Contains("Alpha"), $"dropped, a folder is in its new place in {shown} ms, a ring on its row while the server is told");
            check(!model.CanDragFolder(Row("Finance / Alpha")) && !model.CanDragFolder(Row("Finance / Alpha / One")) && !model.CanDragFolder(Row("Finance"))
                && !model.TakesFolder(Row("Finance / Alpha"), "Zulu") && model.CanDragFolder(Row("Zulu")) && model.TakesFolder(Row("Finance"), "Zulu"),
                "meanwhile it, and those holding it, can't be dragged, nor take another; the rest can");
            await model.ReloadForCheckAsync();
            check(!dropped.IsCompleted && Rings("Finance / Alpha") && !model.FolderNames.Contains("Alpha"), "a sync meanwhile doesn't put it back");
            await dropped;
            check(!Rings("Finance / Alpha") && model.FolderNames.Contains("Finance / Alpha / One") && model.CanDragFolder(Row("Finance / Alpha"))
                && model.Message is null, "the ring goes once the server has it there");

            // Two at once, and one that fails on its way.
            DemoLogins.FailMoves = true;
            window.LiftFolderForCheck("Finance / Alpha");
            var failing = window.DropForCheck(null);
            await Until(() => Rings("Alpha"));
            window.LiftFolderForCheck("Zulu");
            var second = window.DropForCheck("Finance");
            await Until(() => Rings("Finance / Zulu"));
            check(Rings("Alpha") && Rings("Finance / Zulu"), "two on their way at once each show a ring");
            await Task.WhenAll(failing, second);
            await Until(() => window.FoldIsOver);
            check(model.FolderNames.Contains("Finance / Alpha / One") && model.FolderNames.Contains("Zulu") && !model.FolderNames.Contains("Alpha")
                && !model.FolderNames.Contains("Finance / Zulu") && !Rings("Finance / Alpha") && !Rings("Zulu") && model.ShownFolder == "Finance / Alpha"
                && model.Message == "Lost the connection to the server.", "ones the server doesn't take go back, saying why");
            var lost = new CoreException.NoAnswer("couldn't reach the server; you may be offline");
            check(AppModel.Describe(lost) == "Couldn't reach the server; you may be offline." && AppModel.Reason(lost) == lost.message,
                "no answer is a sentence on its own, and a phrase inside one");
            DemoLogins.FailMoves = false;

            // Locked on its way: nothing of it is left.
            model.Message = null;
            window.LiftFolderForCheck("Zulu");
            var locked = window.DropForCheck("Finance");
            await Until(() => Rings("Finance / Zulu"));
            model.Lock();
            await locked;
            check(!model.Sections.Any() && !model.IsMoving("Finance / Zulu") && model.Message is null, "locking meanwhile leaves nothing of it");
        }
        finally
        {
            DemoLogins.JobDelay = TimeSpan.Zero;
            DemoLogins.FailMoves = false;
        }
        window.Close();
    }

    /// Custom fields dragged by their handles: the handle's place, the row following the pointer
    /// on its card while the others make room, and settling, or going back.
    private static async Task CheckFieldDraggingAsync(Action<bool, string> check)
    {
        var model = new AppModel();
        await model.ShowDemoAsync();
        model.SelectRows([model.Rows.First(row => row.Name == "Office Wi-Fi")]);
        await model.EditAsync();
        var editing = model.Editor!;
        foreach (var name in new[] { "PIN", "Branch", "Code" })
        {
            editing.AddField(new EditedField(name, "1", hidden: name != "Branch"));
        }
        // Wide enough for the labels' full column.
        var window = new MainWindow(model, live: false) { Width = 1500, Height = 1000 };
        window.Show();
        await Dispatcher.Yield(DispatcherPriority.ContextIdle);

        string Order() => string.Join(", ", editing.Fields.Select(field => field.Name));
        Dictionary<string, (double Top, double Card, double Line, bool Over)> Rows() =>
            window.DrawnFields().ToDictionary(row => row.Name, row => (row.Top, row.Card, row.Line, row.Over));
        static bool Same(double one, double other) => Math.Abs(one - other) < 0.6;
        async Task<bool> Until(Func<bool> done)
        {
            var clock = System.Diagnostics.Stopwatch.StartNew();
            while (!done() && clock.ElapsedMilliseconds < 3000)
            {
                await Task.Delay(20);
            }
            return done();
        }
        bool AtRest() => window.DrawnFields().Select((row, index) => (row, index)).All(each =>
            Same(each.row.Top, each.index * 45) && each.row is { Card: 0, Line: 1, Over: false });

        var label = window.WebsiteLabel.TransformToAncestor(window).Transform(default).X;
        var website = window.WebsiteBox.TransformToAncestor(window).Transform(default).X;
        var handle = window.FieldPart<System.Windows.Controls.TextBlock>(0, "Handle");
        var typed = window.FieldPart<System.Windows.Controls.TextBox>(0);
        check(Same(handle.Left, label) && Same(typed.Left - handle.Left - handle.Width, 8),
            "a field's handle starts where the labels do, 8 from its name");
        check(Same(typed.Left + typed.Width + 8, website), "whose box ends 8 before the values, lined up with those above");

        // Tab from a hidden field's name, as Windows moves the keyboard.
        string? Tabbed(FocusNavigationDirection way)
        {
            (Keyboard.FocusedElement as FrameworkElement)?.MoveFocus(new TraversalRequest(way));
            return Keyboard.FocusedElement is FrameworkElement focused ? System.Windows.Automation.AutomationProperties.GetName(focused) is { Length: > 0 } name ? name : focused.GetType().Name : null;
        }
        window.FocusFieldNameForCheck(1);
        string?[] tabs = [Tabbed(FocusNavigationDirection.Next), Tabbed(FocusNavigationDirection.Next), Tabbed(FocusNavigationDirection.Next)];
        string?[] back = [Tabbed(FocusNavigationDirection.Previous), Tabbed(FocusNavigationDirection.Previous), Tabbed(FocusNavigationDirection.Previous)];
        check(tabs is ["Field value", "Show the value", _] && back is ["Show the value", "Field value", "Field name"],
            $"Tab goes from a field's name to its value, then its eye, and Shift+Tab back ({string.Join(", ", tabs)}; {string.Join(", ", back)})");

        // What a screen reader says each hidden box is, on every page and dialog, dots or shown.
        static IEnumerable<SecretBox> Secrets(DependencyObject parent) =>
            LogicalTreeHelper.GetChildren(parent).OfType<DependencyObject>().SelectMany(child => child is SecretBox box ? [box] : Secrets(child));
        static string ReadAs(SecretBox box)
        {
            string Name() => System.Windows.Automation.Peers.UIElementAutomationPeer.CreatePeerForElement(box.Box).GetName();
            var dots = Name();
            box.Shown = true;
            var plain = Name();
            box.Shown = false;
            return dots == plain ? dots : $"{dots} or {plain}";
        }
        editing.PasswordName = "API key";
        // As its dialog says when it opens.
        window.PortPassphrase.Placeholder = "The passphrase it was exported with";
        await Dispatcher.Yield(DispatcherPriority.ContextIdle);
        var secrets = Secrets(window).ToDictionary(box => box.Name, ReadAs);
        check(secrets["PasswordSecret"] == "API key" && secrets["OneTimeSecretBox"] == "One-time code secret",
            "a screen reader names the password's box as its label does, and the one-time code's");
        check(secrets.Count >= 11 && secrets.All(box => box.Value.Length > 0),
            $"and every other hidden box{string.Concat(secrets.Where(box => box.Value.Length == 0).Select(box => $", but not {box.Key}"))}");
        editing.PasswordName = "Password";

        const string before = "Network name, PIN, Branch, Code";
        check(Order() == before && AtRest(), "four fields, each in its place");
        window.HoldFieldForCheck("PIN");
        window.DragFieldForCheck(1);
        check(AtRest(), "pressing a handle moves nothing");
        window.DragFieldForCheck(10);
        var rows = Rows();
        check(Same(rows["PIN"].Top, 55) && rows["PIN"].Over && Same(rows["Branch"].Top, 90), "dragged, its row follows the pointer over the others");
        window.DragFieldForCheck(50);
        rows = Rows();
        check(Same(rows["PIN"].Top, 95) && rows["Branch"].Top > 46 && Same(rows["Code"].Top, 135) && Order() == before,
            "past the middle of the next, that one starts for its place, and doesn't jump there");
        check(await Until(() => Same(Rows()["Branch"].Top, 45) && Rows()["PIN"].Card == 1)
            && Rows() is var held && held["PIN"].Line == 0 && held["Code"].Line == 0 && held["Branch"] is { Line: 1, Over: false },
            "it slides there, the dragged row on its card, with no line beside the gap");
        window.DragFieldForCheck(500);
        check(Same(Rows()["PIN"].Top, 135) && await Until(() => Same(Rows()["Code"].Top, 90)), "it stops at the last place");
        window.DragFieldForCheck(-500);
        check(Same(Rows()["PIN"].Top, 0) && await Until(() => Same(Rows()["Network name"].Top, 45) && Same(Rows()["Code"].Top, 135)),
            "and at the first, the others going back");

        window.DragFieldForCheck(60);
        await Until(() => Same(Rows()["Branch"].Top, 45));
        window.LetGoForCheck(keep: true);
        rows = Rows();
        check(Order() == "Network name, Branch, PIN, Code" && rows["PIN"].Top is > 91 and < 106 && rows["PIN"].Over && Same(rows["Branch"].Top, 45),
            "let go, the order changes, and it settles from where it was");
        check(await Until(AtRest), "into its place, its card gone");

        window.HoldFieldForCheck("Code");
        window.DragFieldForCheck(-100);
        await Until(() => Same(Rows()["Branch"].Top, 90));
        window.LetGoForCheck(keep: false);
        check(Order() == "Network name, Branch, PIN, Code" && Rows()["Code"].Top is > 34 and < 60 && await Until(AtRest),
            "Escape sends one back to where it was, sliding too");

        // Caught again before it has settled, and the login locked away while it's held.
        window.HoldFieldForCheck("Code");
        window.DragFieldForCheck(-45);
        window.LetGoForCheck(keep: true);
        window.HoldFieldForCheck("Network name");
        check(AtRest(), "another caught while one settles finds them all in place");
        window.DragFieldForCheck(60);
        model.StopEditing();
        window.DragFieldForCheck(90);
        window.LetGoForCheck(keep: true);
        check(model.Editor is null, "one held while editing ends goes with it");
        window.Close();
    }

    /// Copying and clearing while another app has the clipboard open, which once closed Keystead.
    private static async Task CheckClipboardAsync(Action<bool, string> check)
    {
        var usual = SecureClipboard.Patience;
        var model = new AppModel();
        await model.ShowDemoAsync();
        var gitHub = model.QuickSearch("github")[0];
        var username = gitHub.Username;
        try
        {
            check(await model.CopyAsync(gitHub, DetailKind.Password) is null && Clipboard.GetText() is { Length: > 0 } password
                && password != username && Clipboard.GetDataObject()?.GetData("CanIncludeInClipboardHistory") is MemoryStream { Length: 4 },
                "a copied password is on the clipboard, kept out of Windows' history");

            var ticks = 0;
            var ticking = new DispatcherTimer(TimeSpan.FromMilliseconds(20), DispatcherPriority.Normal, (_, _) => ticks++, Dispatcher.CurrentDispatcher);
            var held = HoldClipboardAsync(800);
            check(await model.CopyAsync(gitHub, DetailKind.Username) is null && held.IsCompleted && Clipboard.GetText() == username
                && ticks > 10, $"a copy waits for another app to be done with the clipboard, the window answering ({ticks} ticks)");
            ticking.Stop();

            SecureClipboard.Patience = TimeSpan.FromMilliseconds(200);
            held = HoldClipboardAsync(4000);
            var said = await model.CopyAsync(gitHub, DetailKind.Password);
            check(said == "Another app is using the clipboard, so nothing was copied. Try again in a moment." && model.Message == said
                && model.CopiedText(gitHub) == "Username copied", "if that takes too long, it says so, and that nothing was copied");
            check(!await model.CopyTypedSecretAsync("typed") && model.Message == said, "so does copying from a secret's field");
            check(await model.CopyFromHistoryAsync("old", "the password", gitHub, secret: true) == said
                && await model.CopyLineAsync("line", "the invite") == said, "an earlier version, and an invite");
            await model.ShowRecoveryKitAsync();
            await model.CopyKitWordsAsync();
            check(model.Kit is not null && model.KitCopyProblem == said && !model.KitCopied, "the Recovery Kit's words");
            model.CloseKit();
            model.ShowDemoAddDevice(joined: false);
            await model.CopyAddDeviceLineAsync();
            check(model.AddDeviceError == said, "and the line for a new device");
            model.CancelAddingDevice();
            var joining = new AppModel();
            joining.ShowDemoJoining();
            check(!await joining.CopyJoiningCodeAsync() && joining.Message == said, "and the code a new PC shows");
            check(!held.IsCompleted, "all while the other app had it");
            await held;
            check(await joining.CopyJoiningCodeAsync() && joining.Message is null && Clipboard.GetText() == joining.JoiningCode,
                "the code copies once it's free");
            SecureClipboard.Patience = usual;

            // Locking, with a password on the clipboard that can't be cleared yet, and another waiting.
            await model.CopyAsync(gitHub, DetailKind.Password);
            var secret = Clipboard.GetText();
            held = HoldClipboardAsync(700);
            var waiting = model.CopyAsync(gitHub, DetailKind.Username);
            await Task.Delay(100);
            model.Lock();
            check(await waiting == "" && !held.IsCompleted && string.IsNullOrEmpty(model.Message),
                "locking stops a copy still waiting, whatever has the clipboard");
            await held;
            await Task.Delay(600);
            check(secret.Length > 0 && !Clipboard.ContainsText(), "and clears a copied password as soon as the other app is done");

            await model.ShowDemoAsync();
            await model.CopyAsync(gitHub, DetailKind.Password);
            held = HoldClipboardAsync(400);
            model.ClearClipboardBeforeQuitting();
            check(!Clipboard.ContainsText(), "quitting waits to clear it");
            await model.CopyAsync(gitHub, DetailKind.Password);
            Clipboard.SetText("someone else's");
            model.ClearClipboardBeforeQuitting();
            check(Clipboard.GetText() == "someone else's", "and leaves what was copied since");
        }
        finally
        {
            SecureClipboard.Patience = usual;
        }
    }

    /// The keys that copy, what's said when there's nothing to copy, and copies asked for one
    /// after another.
    private static async Task CheckCopyKeysAsync(Action<bool, string> check)
    {
        const ModifierKeys control = ModifierKeys.Control, shift = ModifierKeys.Shift, alt = ModifierKeys.Alt;
        QuickCopy?[] asked =
        [
            CopyKeys.Asked(Key.C, control), CopyKeys.Asked(Key.Enter, ModifierKeys.None),
            CopyKeys.Asked(Key.B, control), CopyKeys.Asked(Key.Enter, shift),
            CopyKeys.Asked(Key.T, control), CopyKeys.Asked(Key.Enter, alt),
            CopyKeys.Asked(Key.U, control | shift), CopyKeys.Asked(Key.Enter, control | shift),
            CopyKeys.Asked(Key.Enter, control),
        ];
        check(asked.SequenceEqual(new QuickCopy?[] { QuickCopy.Password, QuickCopy.Password, QuickCopy.Username, QuickCopy.Username,
                QuickCopy.OneTimeCode, QuickCopy.OneTimeCode, QuickCopy.Website, QuickCopy.Website, QuickCopy.Field })
            && CopyKeys.Asked(Key.C, ModifierKeys.None) is null && CopyKeys.Asked(Key.U, control) is null && CopyKeys.Asked(Key.C, control | shift) is null,
            "the same keys copy the same things in the window, quick search and the panel");

        var model = new AppModel();
        await model.ShowDemoAsync();
        void Pick(params string[] names) => model.SelectRows([.. model.Rows.Where(row => names.Contains(row.Name))]);
        model.Section = model.Sections.First(entry => entry.Kind == NavKind.AllLogins);
        Pick("GitHub");
        async Task<string> CopiedAsync(QuickCopy what)
        {
            Clipboard.SetText("before");
            await model.CopyAsync(what);
            return Clipboard.GetText();
        }
        var password = await CopiedAsync(QuickCopy.Password);
        check(password is not ("before" or "") && model.Notice == "Copied the password for GitHub. It clears in 30 seconds."
            && await CopiedAsync(QuickCopy.Username) == model.Selected!.Item.Username && await CopiedAsync(QuickCopy.Website) == model.Selected.Item.Url
            && await CopiedAsync(QuickCopy.OneTimeCode) is { Length: 6 } && model.Notice.StartsWith("Copied the one-time code for GitHub.", StringComparison.Ordinal),
            "each copies its own of the selected login, and says which");
        var noted = model.NoticeCount;
        await model.CopyAsync(QuickCopy.Username);
        await model.CopyAsync(QuickCopy.Username);
        check(model.NoticeCount == noted + 2 && model.NoticeKind == NoticeKind.Done, "the same copied twice is said twice");

        // Nothing to copy: said in place of the last copy's notice, which would look like this one's.
        Pick("Cloudflare");
        await model.CopyAsync(QuickCopy.Username);
        var kept = await CopiedAsync(QuickCopy.OneTimeCode);
        check(kept == "before" && model.Notice == "Cloudflare has no one-time codes. Nothing was copied." && model.NoticeKind == NoticeKind.Refusal
            && string.IsNullOrEmpty(model.Message), "a login without a one-time code says so where a copy is said, and not in a message that stays");
        Pick("Conference room iPad");
        kept = await CopiedAsync(QuickCopy.Username);
        check(kept == "before" && model.Notice == "Conference room iPad has no username. Nothing was copied.", "so does one without a username");
        kept = await CopiedAsync(QuickCopy.Website);
        check(kept == "before" && model.Notice == "Conference room iPad has no website. Nothing was copied.", "or a website");
        model.NewLogin();
        await Settle();
        model.Editor!.Name = "Door";
        await model.SaveAsync();
        kept = await CopiedAsync(QuickCopy.Password);
        check(model.Selected?.Name == "Door" && kept == "before" && model.Notice == "Door has no password. Nothing was copied.",
            "one saved without a password doesn't empty the clipboard, and says so");
        Pick("GitHub", "Cloudflare");
        kept = await CopiedAsync(QuickCopy.Password);
        check(kept == "before" && model.Notice == "Several logins are selected. Select one to copy from it. Nothing was copied.", "with several selected, it says to select one");
        model.Deselect();
        kept = await CopiedAsync(QuickCopy.Password);
        check(kept == "before" && model.Notice == "Select a login to copy from it. Nothing was copied.", "and with none, a login");

        // The field a search found it by.
        model.Search = "bank pin";
        kept = await CopiedAsync(QuickCopy.Field);
        check(model.Selected?.Name == "Bank of Example" && kept == "4096" && model.Notice.StartsWith("Copied PIN for", StringComparison.Ordinal),
            $"Ctrl+Enter copies the field a search found the login by ({model.Notice})");
        model.Search = "";
        Pick("GitHub");
        check(await CopiedAsync(QuickCopy.Field) == "before" && model.NoticeKind == NoticeKind.Refusal, "or says it didn't come up by one");

        // One after another: the last one asked for is what's there to paste.
        try
        {
            DemoLogins.PasswordTakes = TimeSpan.FromMilliseconds(700);
            Clipboard.SetText("before");
            var slow = model.CopyAsync(QuickCopy.Password);
            check(await model.CopyAsync(QuickCopy.Username) is null && await slow == "" && Clipboard.GetText() == model.Selected!.Item.Username
                && model.Notice == "Copied the username for GitHub.", "a username copied while a password is still coming isn't replaced by it");
            Clipboard.SetText("before");
            slow = model.CopyAsync(QuickCopy.Password);
            await Task.Delay(500);
            var busy = (model.Notice, model.NoticeKind, Clipboard.GetText());
            check(await slow is null && busy == ("Copying from GitHub…", NoticeKind.Busy, "before") && Clipboard.GetText() == password
                && model.NoticeKind == NoticeKind.Done, "a password that takes a moment says it's coming, then that it's there");
            Clipboard.SetText("before");
            slow = model.CopyAsync(QuickCopy.Password);
            await Task.Delay(400);
            model.Lock();
            check(await slow == "" && Clipboard.GetText() == "before" && model.Notice.Length == 0, "and doesn't come once Keystead is locked");
        }
        finally
        {
            DemoLogins.PasswordTakes = TimeSpan.Zero;
        }

        // A failure's message goes once a copy works.
        await model.ShowDemoAsync();
        Pick("GitHub");
        var usual = SecureClipboard.Patience;
        try
        {
            SecureClipboard.Patience = TimeSpan.FromMilliseconds(100);
            await model.CopyAsync(QuickCopy.Username);
            var held = HoldClipboardAsync(500);
            var said = await model.CopyAsync(QuickCopy.Password);
            var failed = said?.Length > 0 && model.Message == said && model.Notice.Length == 0;
            await held;
            await model.CopyAsync(QuickCopy.Password);
            check(failed && model.Message is null && model.NoticeKind == NoticeKind.Done, "a copy that failed takes the last one's notice away, and one that works its message");
        }
        finally
        {
            SecureClipboard.Patience = usual;
        }
        model.ClearClipboardBeforeQuitting();
    }

    /// Has the clipboard open for so long, on a thread of its own, as another app would. Returns
    /// once it has it.
    private static Task HoldClipboardAsync(int milliseconds)
    {
        using var open = new ManualResetEventSlim();
        var done = Task.Factory.StartNew(() =>
        {
            while (!OpenClipboard(0))
            {
                Thread.Sleep(5);
            }
            open.Set();
            Thread.Sleep(milliseconds);
            CloseClipboard();
        }, TaskCreationOptions.LongRunning);
        open.Wait();
        return done;
    }

    [DllImport("user32.dll")]
    private static extern bool OpenClipboard(nint window);

    [DllImport("user32.dll")]
    private static extern bool CloseClipboard();

    /// A one-time code's QR code, as macOS's encoder draws it, two pixels to a square: a PNG of
    /// otpauth://totp/Example:sam?secret=JBSWY3DPEHPK3PXP&issuer=Example, made up.
    private const string QrPicture =
        "iVBORw0KGgoAAAANSUhEUgAAAEYAAABGCAAAAABURb1YAAAAOGVYSWZNTQAqAAAACAABh2kABAAAAAEAAAAaAAAAAAACoAIABAAAAAEAAABGoAMABAAAAAEAAABGAAAAAE3tIiIAAAI/SURBVFgJtZbRcoIwFAWh0///ZetxXW9C7UwfjswIIQTOZm9Ez9vR2L4aDzmO7+M4tydBdx5S5mra9nC83tOjIQ0kUkwehn1M6KRlNk0a/ZDg7G9Pazn3E2Y5IOesS4MZ9mSz3zlxNebmrs/RTIa5q4V9xTi2S6P9sWNOKkOd9OSV9Z4mzT5fjMjw7hie/Z4SzbnOkFlDg4+wZJOJEb/v6dFMHll+a5y9RFKtRJAfR48mT/epJOFlTZ1+arTayegezWRrwSMVCgnpsZXW1WaXZjKuWUNxJdt9dt1k/q4TczGkJzhXWnmKlbr/aiZvMqcdwmxeSztX6Ulr2EpuLr/h8QNPkrKNMc7DwmflLtHc3zfJc5Z4Si4WaGEjbRhXXsaVaB6VGgOaMG9I5Q3TjIez9p16VYo0MzEGk56GNDwzMmdNN+aQmxy2qZtE00/P+VxXJZrXurEmprieWBdacuVAZT2bbqi9+6eW5yoea1zHFr06DFPPzeQzcyzhRAc5aiv2riNLNI9V7CwnzzR6YKKPNo5cybVKPf7f6MF1sFcCF7hZecdQs1IwaGMMyGhlZOQYR7jJvlSpP/77mUgNtTCWwuIsQlWieb398vxs5NvWh35cR3gbnh7NSqCT9PFmky5HHI0pmLNv0uwVyNP5zqTf+WslV2UOIf1dmmS4aYHzScy5lBLJ9TkaEmCa9JAMQ9o5s69Lw9MfEfcdGfy3s49j6PSxEjVpfP4ks1pk5LoryLWSXrlLNG/eN8P0/1aJ5gfW5PWfFZXkdAAAAABJRU5ErkJggg==";

    /// Lets what the model started on the dispatcher run.
    private static Task Settle() => Task.Delay(100);
}
#endif
