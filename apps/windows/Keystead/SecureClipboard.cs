using System.IO;
using System.Runtime.InteropServices;
using System.Windows;
using System.Windows.Threading;

namespace Keystead;

/// Copies passwords the careful way, as the Mac's SecureClipboard does with macOS's markers:
///
/// - Left out of Windows' clipboard history (Win+V) and not synced to your other devices,
///   with the formats Windows reads for that, which also ask clipboard managers to leave it.
/// - After 30 seconds, cleared if the clipboard still holds our copy; something you copied
///   since is left alone.
internal sealed partial class SecureClipboard
{
    public static readonly TimeSpan ClearAfter = TimeSpan.FromSeconds(30);

    private readonly DispatcherTimer timer = new() { Interval = ClearAfter };
    /// The clipboard's sequence number right after our last copy, while it may still hold it.
    private uint? ours;

    public SecureClipboard()
    {
        timer.Tick += (_, _) => ClearNow();
    }

    /// Copies a secret.
    public void Copy(string secret)
    {
        var data = new DataObject();
        data.SetText(secret, TextDataFormat.UnicodeText);
        // https://learn.microsoft.com/windows/win32/dataxchg/clipboard-formats#cloud-clipboard-and-clipboard-history-formats
        data.SetData("ExcludeClipboardContentFromMonitorProcessing", new MemoryStream(new byte[4]));
        data.SetData("CanIncludeInClipboardHistory", new MemoryStream(new byte[4]));
        data.SetData("CanUploadToCloudClipboard", new MemoryStream(new byte[4]));
        Set(data);
        ours = GetClipboardSequenceNumber();
        timer.Stop();
        timer.Start();
    }

    /// Copies something that isn't secret, like a username, as it is.
    public void CopyPlain(string text)
    {
        var data = new DataObject();
        data.SetText(text, TextDataFormat.UnicodeText);
        Set(data);
    }

    /// Clears the clipboard now if it still holds our copy (when locking, and on quitting,
    /// which ends the timer).
    public void ClearNow()
    {
        timer.Stop();
        if (ours is { } number && GetClipboardSequenceNumber() == number)
        {
            Retry(Clipboard.Clear);
        }
        ours = null;
    }

    private static void Set(DataObject data) => Retry(() => Clipboard.SetDataObject(data, copy: true));

    /// Another app may have the clipboard open for a moment.
    private static void Retry(Action action)
    {
        for (var attempt = 1; ; attempt++)
        {
            try
            {
                action();
                return;
            }
            catch (COMException) when (attempt < 5)
            {
                Thread.Sleep(20);
            }
        }
    }

    [LibraryImport("user32.dll")]
    private static partial uint GetClipboardSequenceNumber();
}
