using System.Windows;
using System.Windows.Data;
using System.Windows.Documents;

namespace Keystead;

/// To change and Password health: the warning on a login's page, with links to the logins
/// sharing its password and what can be done, the note while you ignore what Password
/// health found, and its folded group of ignored logins at the end of the list.
public partial class MainWindow
{
    /// The warning drawn, so it's drawn again only when it changes.
    private PasswordWarning? shownWarning;

    private void ShowHealth()
    {
        ListAboutText.Visibility = Visible(model.ListAbout.Length > 0);
        IgnoredHealthBar.Visibility = Visible(model.IgnoredHealthNote.Length > 0);
        var warning = model.Warning;
        WarningBar.Visibility = Visible(warning is not null);
        if (warning is not null && !ReferenceEquals(warning, shownWarning))
        {
            WarningTitle.Text = warning.Title;
            WarningText.Inlines.Clear();
            foreach (var part in warning.Details)
            {
                if (part.Login is { } id)
                {
                    var link = new Hyperlink(new Run(part.Text)) { ToolTip = $"Show “{part.Text}”" };
                    link.Click += (_, _) => model.ShowLogin(id);
                    WarningText.Inlines.Add(link);
                }
                else
                {
                    WarningText.Inlines.Add(new Run(part.Text));
                }
            }
            KeepPasswordButton.Visibility = Visible(warning.CanKeep);
            IgnoreHealthButton.Visibility = Visible(warning.CanIgnore);
            IgnoreHealthButton.ToolTip = warning.IgnoreTip;
        }
        shownWarning = warning;
        ShowGroups();
    }

    /// Groups Password health's list while it has ignored logins, which fold at its end;
    /// every other list is one group, with no heading.
    private void ShowGroups()
    {
        var view = CollectionViewSource.GetDefaultView(model.Rows);
        if (view is not { CanGroup: true })
        {
            return;
        }
        var grouped = model.IsHealthPage && model.Rows.Any(row => row.IsIgnored);
        if (grouped != view.GroupDescriptions.Count > 0)
        {
            view.GroupDescriptions.Clear();
            if (grouped)
            {
                view.GroupDescriptions.Add(new PropertyGroupDescription(nameof(LoginRow.Group)));
            }
        }
    }

    private async void ChangePasswordClicked(object sender, RoutedEventArgs e) => await model.ChangePasswordAsync();

    private async void KeepPasswordClicked(object sender, RoutedEventArgs e) => await model.KeepPasswordAsync();

    private async void IgnoreHealthClicked(object sender, RoutedEventArgs e) => await model.IgnoreHealthAsync();

    private async void StopIgnoringClicked(object sender, RoutedEventArgs e) => await model.StopIgnoringHealthAsync();
}
