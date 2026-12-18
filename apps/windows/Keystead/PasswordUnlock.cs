using System.Windows;
using System.Windows.Controls;
using System.Windows.Documents;
using System.Windows.Input;
using System.Windows.Threading;

namespace Keystead;

/// The way in while locked, on the lock screen, in quick search and in the panel: the
/// Unlock button for Windows Hello; or, on a PC that unlocks with a Keystead password, its
/// field, what's wrong with what was typed under it, Unlock, and Use Windows Hello where it
/// unlocks too, as Windows' own sign-in screen offers its other sign-in options.
internal sealed class PasswordUnlock : StackPanel
{
    private readonly SecretBox box = new()
    {
        What = "the password",
        Placeholder = "Keystead password",
        Margin = new Thickness(0, 0, 0, 0),
        EyeInside = true,
    };
    private readonly TextBlock problem = new()
    {
        Margin = new Thickness(2, 6, 0, 0),
        FontSize = 12,
        TextWrapping = TextWrapping.Wrap,
        Visibility = Visibility.Collapsed,
    };
    private readonly Button unlock = new() { HorizontalAlignment = HorizontalAlignment.Center };
    private readonly TextBlock other = new()
    {
        HorizontalAlignment = HorizontalAlignment.Center,
        Margin = new Thickness(0, 12, 0, 0),
    };
    private AppModel? model;
    private string? shownProblem;

    private const string HelloWords = "Unlock with Windows Hello";
    private readonly StackPanel helloContent = new()
    {
        Orientation = Orientation.Horizontal,
        Children =
        {
            new TextBlock
            {
                Text = "\uEB68",
                FontFamily = Tiles.IconFont,
                FontSize = 16,
                VerticalAlignment = VerticalAlignment.Center,
                // The face sits high in its glyph: down to the words' middle.
                Margin = new Thickness(0, 3, 8, 0),
            },
            new TextBlock { Text = HelloWords, VerticalAlignment = VerticalAlignment.Center },
        },
    };

    public PasswordUnlock()
    {
        box.SetValue(AutomationPropertiesName, "Keystead password");
        problem.SetResourceReference(TextBlock.ForegroundProperty, "SystemFillColorCriticalBrush");
        unlock.SetResourceReference(StyleProperty, "AccentButtonStyle");
        unlock.Click += async (_, _) => await UnlockAsync();
        // Enter in the field unlocks, as on Windows' sign-in screen.
        box.KeyDown += async (_, e) =>
        {
            if (e.Key == Key.Enter)
            {
                e.Handled = true;
                await UnlockAsync();
            }
        };
        // As the window's StandaloneLink: accent-coloured, underlined under the pointer.
        var link = new Hyperlink(new Run("Use Windows Hello")) { TextDecorations = null };
        link.SetResourceReference(TextElement.ForegroundProperty, "AccentTextFillColorPrimaryBrush");
        link.MouseEnter += (_, _) => link.TextDecorations = TextDecorations.Underline;
        link.MouseLeave += (_, _) => link.TextDecorations = null;
        link.Click += async (_, _) =>
        {
            if (model is { } unlocking)
            {
                await unlocking.UnlockAsync();
            }
        };
        other.Inlines.Add(link);
        Children.Add(box);
        Children.Add(problem);
        Children.Add(unlock);
        Children.Add(other);
    }

    private static readonly DependencyProperty AutomationPropertiesName =
        System.Windows.Automation.AutomationProperties.NameProperty;

    /// The button's padding, as the window it's in has its buttons.
    public Thickness ButtonPadding
    {
        get => unlock.Padding;
        set => unlock.Padding = value;
    }

    /// The button, for the window's first focus and Enter.
    public Button Button => unlock;

    /// Unlock is the window's default button: Enter anywhere in it unlocks, as on the lock
    /// screen.
    public bool IsDefault
    {
        get => unlock.IsDefault;
        set => unlock.IsDefault = value;
    }

    /// The model it unlocks; set once.
    public AppModel? Model
    {
        get => model;
        set
        {
            model = value;
            Refresh();
        }
    }

    /// The password's field shows: the keyboard goes there first.
    public bool AsksPassword => model?.UnlocksWithPassword == true;

    /// Shows what the model says: which way in, what's wrong, whether it's checking.
    public void Refresh()
    {
        if (model is null)
        {
            return;
        }
        var password = model.UnlocksWithPassword;
        box.Visibility = password ? Visibility.Visible : Visibility.Collapsed;
        other.Visibility = password && model.UnlocksWithHello ? Visibility.Visible : Visibility.Collapsed;
        // For Windows Hello, its face and its name, as the Mac's says Unlock with Touch ID.
        unlock.Content = password ? "Unlock" : helloContent;
        unlock.SetValue(AutomationPropertiesName, password ? "Unlock" : HelloWords);
        unlock.Margin = new Thickness(0, password ? 16 : 0, 0, 0);
        unlock.HorizontalAlignment = password ? HorizontalAlignment.Stretch : HorizontalAlignment.Center;
        var checking = model.CheckingPassword;
        box.IsEnabled = !checking;
        unlock.IsEnabled = !checking;
        var said = password && model.PasswordReason is null ? model.PasswordProblem : null;
        problem.Text = said ?? "";
        problem.Visibility = said is null ? Visibility.Collapsed : Visibility.Visible;
        if (said is not null && said != shownProblem)
        {
            // A wrong password goes, for the next try, as Windows' sign-in screen clears it.
            box.Value = "";
            Dispatcher.BeginInvoke(DispatcherPriority.Input, FocusField);
        }
        shownProblem = said;
        if (model.Phase != Phase.Locked)
        {
            box.Value = "";
        }
    }

    /// The keyboard to the field, or to Unlock.
    public void FocusField()
    {
        if (AsksPassword && box.IsVisible)
        {
            box.Focus();
        }
        else if (unlock.IsVisible)
        {
            unlock.Focus();
        }
    }

    /// Unlocks with what's typed, or with Windows Hello on a PC without the password.
    public async Task UnlockAsync()
    {
        if (model is not { } unlocking)
        {
            return;
        }
        if (!unlocking.UnlocksWithPassword)
        {
            await unlocking.UnlockAsync();
            return;
        }
        var typed = box.Value;
        if (typed.Length == 0)
        {
            FocusField();
            return;
        }
        await unlocking.UnlockAsync(typed);
    }
}
