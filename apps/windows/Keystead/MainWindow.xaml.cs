using System.Runtime.InteropServices;
using System.Windows;
using Keystead.Core;

namespace Keystead;

public partial class MainWindow : Window
{
    public MainWindow()
    {
        InitializeComponent();
        About.Text = $"Core {KeysteadFfiMethods.CoreVersion()} on {RuntimeInformation.OSDescription}, "
            + $"{RuntimeInformation.ProcessArchitecture}. "
            + (TpmSigner.IsAvailable()
                ? "This PC's TPM can keep its sign-in key."
                : "This PC has no TPM that Windows can keep keys in.");
    }

    /// Runs the check off the window's thread, showing each step as it's done.
    private async void CheckClicked(object sender, RoutedEventArgs e)
    {
        var server = Server.Text.Trim();
        var setupCode = SetupCode.Text.Trim();
        Check.IsEnabled = false;
        Output.Text = "";
        Output.Visibility = Visibility.Visible;
        void Report(string line) => Dispatcher.Invoke(() => Output.AppendText(line + Environment.NewLine));
        try
        {
            await Task.Run(() => SignInCheck.Run(server, setupCode, "Windows check", Report));
        }
        finally
        {
            Check.IsEnabled = true;
        }
    }
}
