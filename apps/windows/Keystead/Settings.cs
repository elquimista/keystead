using System.ComponentModel;
using System.IO;
using System.Runtime.CompilerServices;
using System.Text.Json;

namespace Keystead;

/// Keystead's settings on this PC, in settings.json beside its other files, as the Mac keeps
/// them in its preferences: for now, how long it may go unused before it locks.
internal sealed class Settings : INotifyPropertyChanged
{
    private sealed record Saved(int AutoLockMinutes);

    private static readonly JsonSerializerOptions Json = new() { WriteIndented = true };
    private static string SavedPath => Path.Combine(AppIdentity.Folder, "settings.json");

    private int autoLockMinutes = AutoLock.DefaultMinutes;

    public event PropertyChangedEventHandler? PropertyChanged;

    public Settings()
    {
        try
        {
            if (File.Exists(SavedPath)
                && JsonSerializer.Deserialize<Saved>(File.ReadAllText(SavedPath), Json) is { } saved
                // Checked as read: anything running as you can change the file.
                && AutoLock.Choices.Contains(saved.AutoLockMinutes))
            {
                autoLockMinutes = saved.AutoLockMinutes;
            }
        }
        catch (Exception error) when (error is IOException or JsonException or UnauthorizedAccessException)
        {
            // The defaults, then.
        }
    }

    /// The demo and the edit check change settings without saving them.
    internal bool Saves { get; set; } = true;

    /// Minutes without using Keystead before it locks; 0 for never. One of AutoLock.Choices.
    public int AutoLockMinutes
    {
        get => autoLockMinutes;
        set
        {
            if (value == autoLockMinutes || !AutoLock.Choices.Contains(value))
            {
                return;
            }
            autoLockMinutes = value;
            Notify();
            Save();
        }
    }

    private void Save()
    {
        if (!Saves)
        {
            return;
        }
        try
        {
            Directory.CreateDirectory(AppIdentity.Folder);
            var temporary = SavedPath + ".tmp";
            File.WriteAllText(temporary, JsonSerializer.Serialize(new Saved(autoLockMinutes), Json));
            File.Move(temporary, SavedPath, overwrite: true);
        }
        catch (Exception error) when (error is IOException or UnauthorizedAccessException)
        {
            // It holds until Keystead quits, then the last saved one comes back.
        }
    }

    private void Notify([CallerMemberName] string name = "") => PropertyChanged?.Invoke(this, new PropertyChangedEventArgs(name));
}
