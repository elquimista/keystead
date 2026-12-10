using System.IO;
using System.Windows;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using System.Windows.Threading;

namespace Keystead;

/// Opens the window, or with these arguments runs without one and quits:
///
///   Keystead.exe --check <server> <setup code>   claims a new server with a sign-in key in
///                                                the TPM and checks the core end to end,
///                                                printing each step (exit code 1 if one fails)
///   Keystead.exe --snapshot <file.png>           draws the window to a picture
///
/// Output goes to standard output, so run them with it redirected, as
/// `Start-Process -Wait -RedirectStandardOutput` does: the app has no console of its own.
public partial class App : Application
{
    protected override void OnStartup(StartupEventArgs e)
    {
        base.OnStartup(e);
        switch (e.Args)
        {
            case ["--check", var server, var setupCode]:
                ShutdownMode = ShutdownMode.OnExplicitShutdown;
                var passed = SignInCheck.Run(server, setupCode, "Windows check", Console.WriteLine);
                Shutdown(passed ? 0 : 1);
                break;
            case ["--snapshot", var file]:
                ShutdownMode = ShutdownMode.OnExplicitShutdown;
                Snapshot(new MainWindow(), file);
                Shutdown(0);
                break;
            default:
                new MainWindow().Show();
                break;
        }
    }

    /// Shows the window without taking the focus, draws it once it's laid out, and closes it.
    private static void Snapshot(Window window, string file)
    {
        window.ShowActivated = false;
        window.Show();
        window.UpdateLayout();
        window.Dispatcher.Invoke(() => { }, DispatcherPriority.ContextIdle);
        var dpi = VisualTreeHelper.GetDpi(window);
        var bitmap = new RenderTargetBitmap(
            (int)Math.Ceiling(window.ActualWidth * dpi.DpiScaleX),
            (int)Math.Ceiling(window.ActualHeight * dpi.DpiScaleY),
            dpi.PixelsPerInchX, dpi.PixelsPerInchY, PixelFormats.Pbgra32);
        bitmap.Render(window);
        var encoder = new PngBitmapEncoder();
        encoder.Frames.Add(BitmapFrame.Create(bitmap));
        using (var stream = File.Create(file))
        {
            encoder.Save(stream);
        }
        window.Close();
    }
}
