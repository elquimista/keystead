using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Windows.Interop;
using System.Windows.Threading;

namespace Keystead;

/// Copies passwords the careful way, as the Mac's SecureClipboard does with macOS's markers:
///
/// - Left out of Windows' clipboard history (Win+V) and not synced to your other devices,
///   with the formats Windows reads for that, which also ask clipboard managers to leave it.
/// - After 30 seconds, cleared if the clipboard still holds our copy; something you copied
///   since is left alone.
///
/// Only one app at a time can have Windows' clipboard open, and some, such as clipboard
/// managers and Remote Desktop, keep it a while. So copying waits its turn for a few seconds,
/// with the window still answering, then says who has it; nothing here throws. It goes through
/// Windows' own functions because WPF's `Clipboard` opens the clipboard twice for a copy, holds
/// up the window while it waits, and throws in the end.
internal sealed partial class SecureClipboard
{
    public static readonly TimeSpan ClearAfter = TimeSpan.FromSeconds(30);
    /// How long a copy waits for another app to be done with the clipboard, and clearing before
    /// quitting does. Shorter in `--editcheck`.
    internal static TimeSpan Patience { get; set; } = TimeSpan.FromSeconds(3);
    private static readonly TimeSpan BetweenTries = TimeSpan.FromMilliseconds(40);

    // https://learn.microsoft.com/windows/win32/dataxchg/clipboard-formats#cloud-clipboard-and-clipboard-history-formats
    private static readonly string[] KeptOutOfHistory =
        ["ExcludeClipboardContentFromMonitorProcessing", "CanIncludeInClipboardHistory", "CanUploadToCloudClipboard"];

    private readonly DispatcherTimer timer = new();
    /// Owns what we put on the clipboard, so whether it's still ours is whether this owns it: a
    /// window that's never seen, made with the first copy.
    private HwndSource? owner;
    /// Our last copy was a secret, not cleared yet.
    private bool holdsSecret;
    /// Counts the copies asked for, in turn. One gives way to any asked for after it, and to
    /// locking: decrypting a password can take longer than a username asked for next, and
    /// would land on top of it.
    private int asked;
    /// The turn of the newest one that got as far as the clipboard.
    private int latest;

    public SecureClipboard()
    {
        timer.Tick += (_, _) => Clear();
    }

    /// Copies a secret. Returns null once it's on the clipboard, or what to say if another app
    /// kept the clipboard: nothing was copied then. Empty if it gave way to a newer copy, or
    /// Keystead locked meanwhile: there's nothing to say.
    /// `turn` is its `TakeTurn`, for one asked for earlier; else its turn is now.
    public Task<string?> CopyAsync(string secret, int? turn = null) => PutAsync(secret, isSecret: true, turn);

    /// Copies something that isn't secret, like a username, as it is; returns as `CopyAsync`.
    public Task<string?> CopyPlainAsync(string text, int? turn = null) => PutAsync(text, isSecret: false, turn);

    /// The turn of a copy whose text is still to come, as a password to decrypt.
    public int TakeTurn() => ++asked;

    private async Task<string?> PutAsync(string text, bool isSecret, int? turn)
    {
        var copy = turn ?? TakeTurn();
        if (copy < latest)
        {
            return "";
        }
        latest = copy;
        var waited = Stopwatch.StartNew();
        while (!TryPut(text, isSecret))
        {
            if (waited.Elapsed >= Patience)
            {
                return $"{WhoHasIt() ?? "Another app"} is using the clipboard, so nothing was copied. Try again in a moment.";
            }
            await Task.Delay(BetweenTries);
            if (copy != latest)
            {
                return "";
            }
        }
        holdsSecret = isSecret;
        timer.Stop();
        if (isSecret)
        {
            timer.Interval = ClearAfter;
            timer.Start();
        }
        return null;
    }

    /// Clears the clipboard now if it still holds our secret, and forgets a copy still waiting:
    /// when locking. If another app has it open, it's cleared as soon as that one is done.
    public void ClearNow()
    {
        latest = TakeTurn();
        Clear();
    }

    /// As `ClearNow`, on quitting, which ends the timer: waits for another app here.
    public void ClearBeforeQuitting()
    {
        latest = TakeTurn();
        timer.Stop();
        var waited = Stopwatch.StartNew();
        while (!TryClear() && waited.Elapsed < Patience)
        {
            Thread.Sleep(BetweenTries);
        }
    }

    private void Clear()
    {
        timer.Stop();
        if (!TryClear())
        {
            timer.Interval = TimeSpan.FromMilliseconds(250);
            timer.Start();
        }
    }

    /// False while another app has the clipboard open with our secret still on it.
    private bool TryClear()
    {
        if (!holdsSecret || owner is null || GetClipboardOwner() != owner.Handle)
        {
            holdsSecret = false;
            return true;
        }
        if (!OpenClipboard(owner.Handle))
        {
            return false;
        }
        // Again, now that nobody else can change it.
        holdsSecret = GetClipboardOwner() == owner.Handle && !EmptyClipboard();
        CloseClipboard();
        return !holdsSecret;
    }

    /// Puts `text` on the clipboard, all of it or nothing; false if another app has it open.
    private bool TryPut(string text, bool isSecret)
    {
        owner ??= new HwndSource(new HwndSourceParameters("Keystead clipboard") { ParentWindow = MessageOnly, WindowStyle = 0 });
        if (!OpenClipboard(owner.Handle))
        {
            return false;
        }
        try
        {
            if (!EmptyClipboard())
            {
                return false;
            }
            // Before the secret itself, so it's never there without them.
            var put = !isSecret || KeptOutOfHistory.All(format => Set(RegisterClipboardFormat(format), new byte[4]));
            if (put)
            {
                var characters = text.ToCharArray();
                var bytes = new byte[(characters.Length + 1) * sizeof(char)];
                Buffer.BlockCopy(characters, 0, bytes, 0, characters.Length * sizeof(char));
                put = Set(UnicodeText, bytes);
                Array.Clear(characters);
                Array.Clear(bytes);
            }
            if (!put)
            {
                EmptyClipboard();
            }
            return put;
        }
        finally
        {
            CloseClipboard();
        }
    }

    /// Gives Windows a copy of `bytes` for `format`, which it frees.
    private static bool Set(uint format, byte[] bytes)
    {
        var memory = format == 0 ? 0 : GlobalAlloc(Moveable, (nuint)bytes.Length);
        if (memory == 0)
        {
            return false;
        }
        var place = GlobalLock(memory);
        if (place != 0)
        {
            Marshal.Copy(bytes, 0, place, bytes.Length);
            GlobalUnlock(memory);
            if (SetClipboardData(format, memory) != 0)
            {
                return true;
            }
        }
        GlobalFree(memory);
        return false;
    }

    /// The app that has the clipboard open, as Task Manager names it; null if Windows doesn't
    /// say.
    private static string? WhoHasIt()
    {
        string? name = null;
        try
        {
            if (GetOpenClipboardWindow() is not 0 and var window && GetWindowThreadProcessId(window, out var id) != 0)
            {
                using var process = Process.GetProcessById((int)id);
                name = process.ProcessName;
                if (process.MainModule?.FileVersionInfo.FileDescription is { Length: > 0 } description)
                {
                    name = description;
                }
            }
        }
        catch (Exception)
        {
            // It just quit, or runs as an administrator, so only its short name shows.
        }
        return name;
    }

    // MARK: Pasting pictures

    /// Whether a picture or a file was copied, without opening the clipboard.
    public static bool HasPicture => IsClipboardFormatAvailable(Bitmap);
    public static bool HasFiles => IsClipboardFormatAvailable(Files);

    private const nint MessageOnly = -3;
    private const uint Moveable = 2;
    private const uint Bitmap = 2;
    private const uint UnicodeText = 13;
    private const uint Files = 15;

    [LibraryImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static partial bool OpenClipboard(nint newOwner);

    [LibraryImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static partial bool CloseClipboard();

    [LibraryImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static partial bool EmptyClipboard();

    [LibraryImport("user32.dll")]
    private static partial nint SetClipboardData(uint format, nint memory);

    [LibraryImport("user32.dll", EntryPoint = "RegisterClipboardFormatW", StringMarshalling = StringMarshalling.Utf16)]
    private static partial uint RegisterClipboardFormat(string name);

    [LibraryImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static partial bool IsClipboardFormatAvailable(uint format);

    [LibraryImport("user32.dll")]
    private static partial nint GetClipboardOwner();

    [LibraryImport("user32.dll")]
    private static partial nint GetOpenClipboardWindow();

    [LibraryImport("user32.dll")]
    private static partial uint GetWindowThreadProcessId(nint window, out uint process);

    [LibraryImport("kernel32.dll")]
    private static partial nint GlobalAlloc(uint flags, nuint bytes);

    [LibraryImport("kernel32.dll")]
    private static partial nint GlobalLock(nint memory);

    [LibraryImport("kernel32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static partial bool GlobalUnlock(nint memory);

    [LibraryImport("kernel32.dll")]
    private static partial nint GlobalFree(nint memory);
}
