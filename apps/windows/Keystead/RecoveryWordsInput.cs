using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;

namespace Keystead;

/// 24 numbered boxes for entering the Recovery Kit's words, laid out like the kit, as the
/// Mac app has them: six rows of four, numbered across the rows. Hidden, each box is a
/// password box. Pasting several words into a box fills it and the boxes after it, and
/// typing a space moves on to the next box.
public sealed class RecoveryWordsInput : UniformGrid
{
    public const int Count = 24;

    private readonly PasswordBox[] hidden = new PasswordBox[Count];
    private readonly TextBox[] shown = new TextBox[Count];
    private bool showing;
    /// Set while the boxes are filled from code, so the changes aren't taken as typing.
    private bool filling;

    /// A word was typed, pasted or cleared.
    public event EventHandler? Changed;

    /// Where the focus goes once the last box is filled.
    public UIElement? After { get; set; }

    public RecoveryWordsInput()
    {
        Columns = 4;
        Rows = Count / 4;
        for (var index = 0; index < Count; index++)
        {
            var at = index;
            var number = new TextBlock
            {
                Text = $"{index + 1}",
                Width = 22,
                Margin = new Thickness(0, 0, 8, 0),
                TextAlignment = TextAlignment.Right,
                VerticalAlignment = VerticalAlignment.Center,
            };
            number.SetResourceReference(TextBlock.ForegroundProperty, "TextFillColorSecondaryBrush");
            hidden[index] = new PasswordBox();
            hidden[index].PasswordChanged += (_, _) => Entered(at, hidden[at].Password);
            // Nothing to undo back to once the words are hidden again.
            shown[index] = new TextBox { Visibility = Visibility.Collapsed, IsUndoEnabled = false };
            shown[index].TextChanged += (_, _) => Entered(at, shown[at].Text);
            AutomationProperties.SetName(hidden[index], $"Word {index + 1}");
            AutomationProperties.SetName(shown[index], $"Word {index + 1}");
            var boxes = new Grid();
            boxes.Children.Add(hidden[index]);
            boxes.Children.Add(shown[index]);
            var cell = new DockPanel { Margin = new Thickness(6, 0, 6, 6) };
            DockPanel.SetDock(number, Dock.Left);
            cell.Children.Add(number);
            cell.Children.Add(boxes);
            Children.Add(cell);
        }
    }

    /// The words show as typed; hidden, as a password is, until asked for.
    public bool Shown
    {
        get => showing;
        set
        {
            if (value == showing)
            {
                return;
            }
            filling = true;
            try
            {
                for (var index = 0; index < Count; index++)
                {
                    if (value)
                    {
                        shown[index].Text = hidden[index].Password;
                        hidden[index].Clear();
                    }
                    else
                    {
                        hidden[index].Password = shown[index].Text;
                        shown[index].Clear();
                    }
                    hidden[index].Visibility = value ? Visibility.Collapsed : Visibility.Visible;
                    shown[index].Visibility = value ? Visibility.Visible : Visibility.Collapsed;
                }
            }
            finally
            {
                filling = false;
            }
            showing = value;
        }
    }

    /// The words in order, a space between each.
    public string Words => string.Join(' ', Enumerable.Range(0, Count).Select(index => Word(index).Trim()));

    /// Every box has a word.
    public bool Filled => Enumerable.Range(0, Count).All(index => Word(index).Trim().Length > 0);

    /// Hidden, with every box empty.
    public bool IsClear => !showing && Enumerable.Range(0, Count).All(index => Word(index).Length == 0);

    /// Empties every box and hides them again.
    public void Clear()
    {
        Shown = false;
        filling = true;
        try
        {
            foreach (var box in hidden)
            {
                box.Clear();
            }
        }
        finally
        {
            filling = false;
        }
        Changed?.Invoke(this, EventArgs.Empty);
    }

    /// Fills the boxes from the first, as pasting the words into it does.
    public void Enter(string words) => Entered(0, words);

    private string Word(int index) => showing ? shown[index].Text : hidden[index].Password;

    private void Entered(int index, string text)
    {
        if (filling)
        {
            return;
        }
        if (text.Any(char.IsWhiteSpace))
        {
            // Numbering, as on the kit, isn't a word.
            var parts = text.Split((char[]?)null, StringSplitOptions.RemoveEmptyEntries)
                .Where(part => !part.TrimEnd('.', ')', ':').All(char.IsDigit))
                .ToArray();
            filling = true;
            try
            {
                Put(index, parts.FirstOrDefault() ?? "");
                for (var offset = 1; offset < parts.Length && index + offset < Count; offset++)
                {
                    Put(index + offset, parts[offset]);
                }
            }
            finally
            {
                filling = false;
            }
            // Moves on, and leaves the box either way.
            if (parts.Length > 0)
            {
                var next = index + parts.Length;
                (next < Count ? Box(next) : After)?.Focus();
            }
        }
        Changed?.Invoke(this, EventArgs.Empty);
    }

    private void Put(int index, string word)
    {
        if (showing)
        {
            shown[index].Text = word;
        }
        else
        {
            hidden[index].Password = word;
        }
    }

    private Control Box(int index) => showing ? shown[index] : hidden[index];
}
