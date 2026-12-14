using System.IO;
using System.Security.Cryptography;
using Keystead.Core;

namespace Keystead;

/// Importing logins from a KeePass file (.kdbx), from KeePass, KeePassXC or a Passbolt
/// export, after seeing what would happen; and exporting every login you can open to one,
/// encrypted with a passphrase, after Windows Hello. As the Mac's File menu does.
internal sealed partial class AppModel
{
    /// The shortest passphrase an export takes.
    public static int MinExportPassphrase => (int)KeysteadFfiMethods.MinExportPassphrase();

    /// How many logins you can open, as an export would hold them.
    public int LoginCount => items.Length;

    /// Writes every login you can open to `path`, as a KeePass file encrypted with
    /// `passphrase`, after Windows Hello and a sync. Null if Windows Hello was cancelled or
    /// it failed, saying why.
    public async Task<ExportDone?> ExportAsync(string path, string passphrase)
    {
        if (source is not { } from)
        {
            return null;
        }
        Message = null;
#if DEBUG
        if (!isDemo)
#endif
        {
            // It's every password you have: Windows Hello asks first, as the Mac asks for Touch ID.
            var secret = await VerifiedSecretAsync("export your logins");
            if (secret is null)
            {
                return null;
            }
            CryptographicOperations.ZeroMemory(secret);
            await SyncAsync();
        }
        try
        {
            var exported = await Task.Run(() => from.ExportLogins(passphrase));
            try
            {
                await Task.Run(() => File.WriteAllBytes(path, exported.Data));
            }
            finally
            {
                Array.Clear(exported.Data);
            }
            return new ExportDone(exported.Logins, exported.LeftOut, Path.GetFileName(path));
        }
        catch (Exception error)
        {
            Message = $"Couldn't export the logins ({Describe(error)}).";
            return null;
        }
    }

    /// Reads a KeePass file with its passphrase, in memory. Throws
    /// `CoreException.WrongPassphrase` for one that doesn't open it.
    public async Task<ImportFile> ReadImportAsync(string path, string passphrase)
    {
        var from = source ?? throw new InvalidOperationException("Keystead is locked.");
        return await Task.Run(() => from.ReadImport(path, passphrase));
    }

    /// What importing it would do; logins in no folder go into `unfiled`, or stay yours.
    public async Task<ImportPreview> PlanImportAsync(ImportFile file, string? unfiled)
    {
        var from = source ?? throw new InvalidOperationException("Keystead is locked.");
        return await Task.Run(() => from.PlanImport(file, unfiled));
    }

    /// Imports it, as its preview showed, under a dialog with how far it's got and Stop,
    /// then shows the logins again. Null if it failed, saying why.
    public async Task<ImportResult?> ImportAsync(ImportFile file, string? unfiled, uint total)
    {
        if (changing || job is not null || source is not { } from)
        {
            return null;
        }
        var dispatcher = System.Windows.Application.Current.Dispatcher;
        var relay = new JobRelay((done, count) => dispatcher.BeginInvoke(() =>
        {
            // Not after it's over: the last report can arrive late.
            if (job is not null && source == from)
            {
                Job = job with { Done = done, Total = count };
            }
        }));
        running = relay;
        changing = true;
        Job = new ProgressJob("Importing logins", "Imported", 0, total, CanStop: true);
        try
        {
            var result = await Task.Run(() => from.Import(file, unfiled, relay));
            return source == from ? result : null;
        }
        catch (Exception error)
        {
            if (source == from)
            {
                Message = $"Couldn't import the logins ({Describe(error)}).";
            }
            return null;
        }
        finally
        {
            running = null;
            Job = null;
            changing = false;
            if (source == from)
            {
                await ReloadAsync();
            }
        }
    }

    /// What an import would do, in a sentence: "15 logins in “export.kdbx”: 12 into 3
    /// folders, 2 of them new, and 2 into no folder."
    public static string ImportSummary(ImportPreview preview, string file)
    {
        var total = ImportTotal(preview);
        var folders = preview.Folders.Length;
        var created = preview.Folders.Count(folder => folder.New);
        var parts = new List<string>();
        if (folders > 0)
        {
            var part = $"{total - preview.Own:N0} into {(folders == 1 ? "1 folder" : $"{folders} folders")}";
            if (created > 0)
            {
                part += created == folders ? folders == 1 ? ", a new one" : ", all new" : $", {created} of them new";
            }
            parts.Add(part);
        }
        if (preview.Own > 0)
        {
            parts.Add($"{preview.Own:N0} into no folder");
        }
        var text = $"{Logins(total)} in “{file}”: {Joined(parts)}.";
        if (created > 0 || preview.Own > 0)
        {
            text += " New folders and logins in none are yours alone until you share them.";
        }
        return text;
    }

    /// What else to know about an import: which are left out, and what comes with them.
    public static string ImportNotes(ImportPreview preview)
    {
        var notes = new List<string>();
        if (preview.Duplicates > 0)
        {
            notes.Add($"{preview.Duplicates:N0} already here (same folder, name and username) are left out.");
        }
        foreach (var folder in preview.ViewOnly)
        {
            notes.Add($"{folder.Logins:N0} in “{folder.Name}” are left out: you can only view it.");
        }
        if (preview.OneTimeCodes > 0)
        {
            notes.Add($"{preview.OneTimeCodes:N0} come with one-time codes.");
        }
        if (preview.CustomFields > 0)
        {
            notes.Add(preview.FieldsIntoNotes
                ? $"{preview.CustomFields:N0} have fields of their own, which go into their notes: the server is older "
                    + "than 0.21.0 and can't keep them as custom fields."
                : $"{preview.CustomFields:N0} come with custom fields.");
        }
        return string.Join(" ", notes);
    }

    /// How many logins an import would bring.
    public static uint ImportTotal(ImportPreview preview) =>
        preview.Folders.Aggregate(preview.Own, (sum, folder) => sum + folder.Logins);
}

/// What an export wrote: how many logins, how many were left out, and the file's name.
internal sealed record ExportDone(uint Logins, uint LeftOut, string File);
