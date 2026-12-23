using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Threading;
using Keystead.Core;
using Microsoft.Win32;

namespace Keystead;

/// Import… and Export… on the account page, as the Mac's File menu has them. Export asks for
/// a passphrase twice, then where to save, then Windows Hello. Import asks for the file, then
/// its passphrase, shows what it would add, imports with how far it's got and Stop, and says
/// what it did. Passphrases leave their boxes as soon as they're used.
public partial class MainWindow
{
    private enum PortStep { Export, Exported, Passphrase, Preview, Imported }

    private PortStep portStep;
    private bool portBusy;
    private string? importPath;
    private ImportFile? importFile;
    private ImportPreview? importPreview;
    /// Passphrases that didn't open the file: after three, it may be damaged.
    private int wrongTries;
    private int importPlanVersion;

    private void ExportClicked(object sender, RoutedEventArgs e) => ShowExport();

    private void ShowExport()
    {
        portStep = PortStep.Export;
        PortTitle.Text = "Export logins";
        PortText.Text = $"Saves every login you can open, {model.LoginCount:N0} in all, to a KeePass file (.kdbx), with folders "
            + "as groups and one-time codes kept. KeePassXC and KeePass open it, and Import reads it back.\n\nIt's encrypted "
            + "with the passphrase you choose here: anyone with the file and the passphrase can read every password in it.";
        PortPassphrase.Placeholder = $"Passphrase, at least {AppModel.MinExportPassphrase} characters";
        ClearPassphrases();
        ShowPort(fields: true, again: true, file: null, preview: false, done: "Export…", cancel: true);
        FocusPassphrase();
    }

    private async void ImportClicked(object sender, RoutedEventArgs e)
    {
        var dialog = new OpenFileDialog
        {
            Title = "Choose a KeePass file (.kdbx): one from KeePass or KeePassXC, or a Passbolt export",
            Filter = "KeePass files (*.kdbx)|*.kdbx|All files|*.*",
        };
        if (dialog.ShowDialog(this) == true && model.Phase == Phase.Unlocked)
        {
            await Task.Yield();
            ShowImport(dialog.FileName);
        }
    }

    private void ShowImport(string path)
    {
        ForgetImport();
        importPath = path;
        wrongTries = 0;
        portStep = PortStep.Passphrase;
        PortTitle.Text = "Import logins";
        PortText.Text = "Nothing is saved until you've seen what would be imported.";
        PortPassphrase.Placeholder = "The passphrase it was exported with";
        ClearPassphrases();
        ShowPort(fields: true, again: false, file: System.IO.Path.GetFileName(path), preview: false, done: "Open", cancel: true);
        FocusPassphrase();
    }

    /// Shows the dialog at a step: its passphrase boxes, the file, the preview, and buttons.
    private void ShowPort(bool fields, bool again, string? file, bool preview, string done, bool cancel)
    {
        PortFields.Visibility = Visible(fields);
        PortAgain.Visibility = Visible(again);
        PortFileRow.Visibility = Visible(file is not null);
        PortFileName.Text = file ?? "";
        PortPreview.Visibility = Visible(preview);
        PortDoneButton.Content = done;
        PortCancelButton.Visibility = Visible(cancel);
        ShowPortProblem(null);
        PortOverlay.Visibility = Visibility.Visible;
    }

    private void ShowPortProblem(string? problem)
    {
        PortProblem.Text = problem ?? "";
        PortProblem.Visibility = Visible(problem is not null);
    }

    private void FocusPassphrase() =>
        Dispatcher.BeginInvoke(DispatcherPriority.Input, () => PortPassphrase.Focus());

    /// The passphrases leave the boxes as soon as they're read.
    private void ClearPassphrases()
    {
        PortPassphrase.Value = "";
        PortAgain.Value = "";
        PortPassphrase.Shown = false;
        PortAgain.Shown = false;
    }

    private void PortFieldKeyDown(object sender, KeyEventArgs e)
    {
        if (e.Key == Key.Enter)
        {
            e.Handled = true;
            _ = PortDoneAsync();
        }
    }

    private async void PortDoneClicked(object sender, RoutedEventArgs e) => await PortDoneAsync();

    private void PortCancelClicked(object sender, RoutedEventArgs e) => ClosePort();

    private async Task PortDoneAsync()
    {
        if (portBusy)
        {
            return;
        }
        switch (portStep)
        {
            case PortStep.Export:
                await ExportChosenAsync();
                break;
            case PortStep.Passphrase:
                await OpenImportAsync();
                break;
            case PortStep.Preview:
                await ImportChosenAsync();
                break;
            default:
                ClosePort();
                break;
        }
    }

    private async Task ExportChosenAsync()
    {
        var passphrase = PortPassphrase.Value;
        if (passphrase.Length < AppModel.MinExportPassphrase)
        {
            ShowPortProblem($"Choose a passphrase of at least {AppModel.MinExportPassphrase} characters.");
            FocusPassphrase();
            return;
        }
        if (passphrase != PortAgain.Value)
        {
            ShowPortProblem("The passphrases don't match.");
            _ = Dispatcher.BeginInvoke(DispatcherPriority.Input, () => PortAgain.Focus());
            return;
        }
        var dialog = new SaveFileDialog
        {
            Title = "Choose where to save the export",
            FileName = $"Keystead {DateTime.Now:yyyy-MM-dd}.kdbx",
            DefaultExt = ".kdbx",
            Filter = "KeePass files (*.kdbx)|*.kdbx",
        };
        if (dialog.ShowDialog(this) != true)
        {
            return;
        }
        ClearPassphrases();
        portBusy = true;
        PortBar.Visibility = Visibility.Visible;
        var done = await model.ExportAsync(dialog.FileName, passphrase);
        portBusy = false;
        PortBar.Visibility = Visibility.Collapsed;
        if (done is null)
        {
            // Cancelled at Windows Hello, or it failed and the message bar says why: the
            // passphrase is asked for again.
            ShowExport();
            return;
        }
        portStep = PortStep.Exported;
        PortText.Text = $"Exported {AppModel.Logins(done.Logins)} to {done.File}. KeePassXC and KeePass open it with the "
            + "passphrase, and Import reads it back. Keep the file and the passphrase safe, and apart."
            + (done.LeftOut > 0
                ? $"\n\n{done.LeftOut:N0} couldn't be opened here and were left out; a newer Keystead may have saved them."
                : "");
        ShowPort(fields: false, again: false, file: null, preview: false, done: "Done", cancel: false);
    }

    private async Task OpenImportAsync()
    {
        if (importPath is not { } path)
        {
            return;
        }
        var passphrase = PortPassphrase.Value;
        if (passphrase.Length == 0)
        {
            FocusPassphrase();
            return;
        }
        // Empty at once, ready for another try, and not kept once used.
        ClearPassphrases();
        portBusy = true;
        PortBar.Visibility = Visibility.Visible;
        try
        {
            importFile = await model.ReadImportAsync(path, passphrase);
            importPreview = await model.PlanImportAsync(importFile, Unfiled());
            ShowPreview();
        }
        catch (CoreException.WrongPassphrase)
        {
            wrongTries++;
            ShowPortProblem(wrongTries >= 3
                ? "That passphrase doesn't open it either. Sure of it? The file may be damaged: export it again."
                : "That passphrase doesn't open it. Try again.");
            FocusPassphrase();
        }
        catch (Exception error)
        {
            ShowPortProblem(AppModel.Describe(error));
            FocusPassphrase();
        }
        finally
        {
            portBusy = false;
            PortBar.Visibility = Visibility.Collapsed;
        }
    }

    /// Where logins in no folder go: nowhere, so they stay yours, or the folder typed.
    private string? Unfiled() =>
        PortIntoFolder.IsChecked == true && PortFolderName.Text.Trim().Length > 0 ? PortFolderName.Text.Trim() : null;

    /// What it would import, where, and what else to know.
    private void ShowPreview()
    {
        if (importPreview is not { } preview || importPath is not { } path)
        {
            return;
        }
        portStep = PortStep.Preview;
        var total = AppModel.ImportTotal(preview);
        PortText.Text = AppModel.ImportSummary(preview, System.IO.Path.GetFileName(path));
        var listed = preview.Folders.Select(folder => folder.Name).ToHashSet();
        var rows = preview.Folders.Select(folder => new ImportRow(folder.Name, folder.New, folder.Logins, listed)).ToList();
        if (preview.Own > 0)
        {
            rows.Add(new ImportRow(null, false, preview.Own, listed));
        }
        PortFolders.ItemsSource = rows;
        PortNotes.Text = AppModel.ImportNotes(preview);
        PortNotes.Visibility = Visible(PortNotes.Text.Length > 0);
        PortUnfiledRow.Visibility = Visible(preview.Own > 0 || PortIntoFolder.IsChecked == true);
        PortFolderName.IsEnabled = PortIntoFolder.IsChecked == true;
        ShowPort(fields: false, again: false, file: null, preview: true,
            done: total == 1 ? "Import 1 login" : $"Import {total:N0} logins", cancel: true);
        PortDoneButton.IsEnabled = total > 0;
    }

    private async void PortUnfiledChanged(object sender, RoutedEventArgs e)
    {
        if (portStep != PortStep.Preview || importFile is not { } file)
        {
            return;
        }
        PortFolderName.IsEnabled = PortIntoFolder.IsChecked == true;
        var version = ++importPlanVersion;
        if (sender is TextBox)
        {
            await Task.Delay(150);
            if (version != importPlanVersion || portStep != PortStep.Preview || importFile != file)
            {
                return;
            }
        }
        try
        {
            var planned = await model.PlanImportAsync(file, Unfiled());
            if (version == importPlanVersion && portStep == PortStep.Preview && importFile == file)
            {
                importPreview = planned;
                ShowPreview();
            }
        }
        catch (Exception error)
        {
            if (version == importPlanVersion)
            {
                ShowPortProblem(AppModel.Describe(error));
            }
        }
    }

    private async Task ImportChosenAsync()
    {
        if (importFile is not { } file || importPreview is not { } preview)
        {
            return;
        }
        var total = AppModel.ImportTotal(preview);
        portBusy = true;
        PortPreview.IsEnabled = false;
        var result = await model.ImportAsync(file, Unfiled(), total);
        portBusy = false;
        PortPreview.IsEnabled = true;
        if (result is null)
        {
            return;
        }
        ForgetImport();
        portStep = PortStep.Imported;
        PortTitle.Text = (result.Stopped
            ? $"Imported {result.Added:N0} of {total:N0} logins"
            : $"Imported {AppModel.Logins(result.Added)}")
            + (result.FoldersCreated == 1 ? " into a new folder" : result.FoldersCreated > 1 ? $" into {result.FoldersCreated} new folders" : "");
        PortText.Text = (result.Stopped
            ? "Stopped. Importing the file again leaves out those already here and brings the rest. "
            : "")
            + "New folders are yours alone until you share them, for example with a group.";
        ShowPort(fields: false, again: false, file: null, preview: false, done: "Done", cancel: false);
    }

    /// The file's logins leave memory once imported or the dialog closes.
    private void ForgetImport()
    {
        importFile?.Dispose();
        importFile = null;
        importPreview = null;
        PortFolders.ItemsSource = null;
    }

    private void ClosePort()
    {
        if (portBusy || PortOverlay.Visibility != Visibility.Visible)
        {
            return;
        }
        ForgetImport();
        importPath = null;
        ClearPassphrases();
        PortOverlay.Visibility = Visibility.Collapsed;
    }

    /// The dialog's keys: Escape cancels, Enter does what its main button does.
    private bool PortKeyPressed(KeyEventArgs e)
    {
        if (PortOverlay.Visibility != Visibility.Visible)
        {
            return false;
        }
        if (e.Key == Key.Escape)
        {
            ClosePort();
            e.Handled = true;
        }
        else if (e.Key == Key.Enter && Keyboard.FocusedElement is not Button && Keyboard.FocusedElement is not TextBox { AcceptsReturn: true })
        {
            _ = PortDoneAsync();
            e.Handled = true;
        }
        return true;
    }

#if DEBUG
    /// Import and export for `--snapshot`: `export`, `exported`, `import`, `importwrong`,
    /// `importpreview`, `importunfiled` and `imported`, with the demo's made-up file.
    internal async Task ShowDemoPortAsync(string[] options)
    {
        if (options.Contains("export"))
        {
            ShowExport();
        }
        else if (options.Contains("exported"))
        {
            ShowExport();
            portStep = PortStep.Exported;
            PortText.Text = $"Exported {AppModel.Logins((ulong)model.LoginCount)} to Keystead {DateTime.Now:yyyy-MM-dd}.kdbx. "
                + "KeePassXC and KeePass open it with the passphrase, and Import reads it back. Keep the file and the "
                + "passphrase safe, and apart.";
            ShowPort(fields: false, again: false, file: null, preview: false, done: "Done", cancel: false);
        }
        else
        {
            ShowImport(@"C:\Users\Sam\Downloads\passbolt-export.kdbx");
            if (options.Contains("importwrong"))
            {
                PortPassphrase.Value = "not it";
                await OpenImportAsync();
            }
            else if (!options.Contains("import"))
            {
                PortPassphrase.Value = DemoLogins.ImportPassphrase;
                await OpenImportAsync();
                if (options.Contains("importunfiled"))
                {
                    PortIntoFolder.IsChecked = true;
                    await Task.Delay(200);
                }
                else if (options.Contains("imported"))
                {
                    await ImportChosenAsync();
                }
            }
        }
        await Task.Delay(200);
        UpdateLayout();
    }
#endif
}

/// A folder an import puts logins into, by its last name, indented under the one it's in
/// when that's listed too, else by its whole name; or the logins it puts in no folder. A new
/// folder has the new-folder symbol.
internal sealed class ImportRow(string? folder, bool created, uint logins, IReadOnlySet<string> listed)
{
    /// How deep it's shown: one step for each folder above it that's listed.
    private readonly int depth = Depth(folder, listed);

    private static int Depth(string? folder, IReadOnlySet<string> listed)
    {
        var at = folder?.LastIndexOf(" / ", StringComparison.Ordinal) ?? -1;
        return at < 0 || !listed.Contains(folder![..at]) ? 0 : Depth(folder[..at], listed) + 1;
    }

    public string Name => folder is null ? "In no folder"
        : depth == 0 ? folder : folder[(folder.LastIndexOf(" / ", StringComparison.Ordinal) + 3)..];
    public string Glyph => folder is null ? "\uE77B" : created ? "\uE8F4" : "\uE8B7";
    public string Tip => folder is null ? "Yours alone until you share them"
        : created ? "A new folder, yours alone until you share it" : "A folder you have";
    public Thickness Indent => new(depth * 18, 0, 0, 0);
    public string Count => logins == 1 ? "1 login" : $"{logins:N0} logins";

    public override string ToString() => Spoken.Join(folder ?? Name, created ? "new folder" : null, Count);
}
