using System.ComponentModel;
using System.Globalization;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;
using System.Windows.Input;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using System.Windows.Threading;
using Keystead.Core;
using Microsoft.Win32;

namespace Keystead;

/// Adding and editing logins in place, and the rest of a login's changes: the editor's
/// pieces the window builds itself (its pop-ups, menus and tile picker), and the dialogs
/// that ask before deleting, archiving, moving or leaving unsaved changes.
public partial class MainWindow
{
    private LoginEditor? shownEditor;
    private Leaving? shownLeaving;
    /// Set while the window fills in a pop-up, so that isn't taken as a choice.
    private bool fillingChoices;
    /// Goes up with each search for sign-in candidates, so an older answer is dropped.
    private int candidatesAsked;

    /// Which of the login's panes shows, and the editor's own pieces; from `Update`.
    private void ShowEditing()
    {
        // Locking, by hand or when the PC locks, takes any question or picker away.
        if (model.Phase != Phase.Unlocked)
        {
            CloseDialogs();
        }
        var editing = model.Editor;
        EditorPanel.Visibility = Visible(editing is not null);
        DetailsPanel.Visibility = Visible(model.Selected is not null && editing is null);
        EditButton.IsEnabled = model.CanEditSelected;
        // Duplicate is there even for a login you can only view.
        MoreButton.IsEnabled = editing is null && model.Selected?.Item is { Id: not LoginEditor.NewLoginId };
        // Share for its managers; Access, to see who has it, for everyone else.
        var shown = model.Selected?.Item;
        var manages = shown is not null && AppModel.Manages(shown);
        ShareLoginButton.IsEnabled = editing is null && shown is not null;
        ShareLoginLabel.Text = manages ? "Share" : "Access";
        ShareLoginGlyph.Text = manages ? "" : "";
        ShareLoginButton.ToolTip = manages ? "Share this login with someone or a group" : "See who has this login";
        RelatedPanel.Visibility = Visible(model.RelatedRows.Count > 0);
        if (editing != shownEditor)
        {
            if (shownEditor is not null)
            {
                shownEditor.PropertyChanged -= EditorChanged;
            }
            shownEditor = editing;
            TilePopup.IsOpen = false;
            if (editing is not null)
            {
                editing.PropertyChanged += EditorChanged;
                StartEditor(editing);
            }
        }
        if (model.LeavingAsked is { } leaving && leaving != shownLeaving)
        {
            shownLeaving = leaving;
            _ = AskLeavingAsync(leaving);
        }
        else if (model.LeavingAsked is null)
        {
            shownLeaving = null;
        }
    }

    /// A login's editor opens: its pieces as the server allows, nothing shown that was
    /// shown for the last one, the name ready to type.
    private void StartEditor(LoginEditor editing)
    {
        EditorScroll.ScrollToTop();
        PasswordSecret.Shown = false;
        OneTimeSecretBox.Shown = false;
        EmojiBox.Text = "";
        var abilities = editing.Abilities;
        TileButton.IsEnabled = abilities.Tiles;
        TileBadge.Visibility = Visible(abilities.Tiles);
        TileButton.ToolTip = abilities.Tiles ? "Choose this login's colour and icon" : "Colours and icons need your server on 0.26.0 or later";
        PasswordNameButton.IsEnabled = abilities.NamesPasswords;
        PasswordNameButton.ToolTip = abilities.NamesPasswords
            ? "What this login calls its password"
            : "Naming the password needs your server on 0.25.0 or later";
        SignInBox.IsEnabled = abilities.SignIn;
        SignInBox.ToolTip = abilities.SignIn
            ? "How you sign in to this website or service"
            : "Signing in without a password needs your server on 0.27.0 or later";
        AddRelatedButton.ToolTip = AddAnotherRelatedButton.ToolTip = abilities.Related
            ? "Link another login this one goes with, such as the VoIP account its phone number is on"
            : "Related logins need your server on 0.27.0 or later";
        GenerateButton.ToolTip = $"Make a random {PasswordGenerator.Length}-character password";
        CancelEditButton.ToolTip = editing.IsNew ? "Don't add this login (Esc)" : "Put everything back as it was (Esc)";
        FillSignInChoices(editing);
        _ = FillSignInLoginsAsync(editing);
        ShowEditorState(editing);
        Dispatcher.BeginInvoke(DispatcherPriority.Input, () =>
        {
            if (model.Editor != editing)
            {
                return;
            }
            // Change password: ready to type over or generate, as on the Mac.
            if (editing.FocusPassword && editing.SignIn.Length == 0)
            {
                PasswordSecret.Focus();
                PasswordSecret.BringIntoView();
                return;
            }
            EditName.Focus();
            // A copy's name ready to type over, as the Mac's is.
            if (editing.IsCopy)
            {
                EditName.SelectAll();
            }
            else
            {
                EditName.CaretIndex = EditName.Text.Length;
            }
        });
    }

    private void EditorChanged(object? sender, PropertyChangedEventArgs e)
    {
        if (sender is not LoginEditor editing || editing != model.Editor)
        {
            return;
        }
        switch (e.PropertyName)
        {
            case nameof(LoginEditor.SignIn):
                FillSignInChoices(editing);
                _ = FillSignInLoginsAsync(editing);
                break;
            case nameof(LoginEditor.Username) when editing.SignsIn:
                _ = FillSignInLoginsAsync(editing, debounce: true);
                break;
            case nameof(LoginEditor.SignInLogin):
                _ = FillSignInLoginsAsync(editing);
                break;
            case nameof(LoginEditor.TileFill) or nameof(LoginEditor.HasTileImage) when TilePopup.IsOpen:
                ShowTileChoices(editing);
                break;
        }
        if (e.PropertyName is nameof(LoginEditor.SignsIn) or nameof(LoginEditor.NotesShown) or nameof(LoginEditor.Saving)
            or nameof(LoginEditor.DescriptionOpen) or nameof(LoginEditor.NotesOpen)
            or nameof(LoginEditor.FootnoteWarns) or nameof(LoginEditor.CanAddRelated))
        {
            ShowEditorState(editing);
        }
    }

    /// What follows from the editor's state: which rows show, the notes, saving.
    private void ShowEditorState(LoginEditor editing)
    {
        PasswordRow.Visibility = Visible(!editing.SignsIn);
        SignInLoginRow.Visibility = Visible(editing.SignsIn);
        // A part the login hasn't got takes no room: a button by Field opens it.
        DescriptionPanel.Visibility = Visible(editing.DescriptionOpen);
        AddDescriptionButton.Visibility = Visible(!editing.DescriptionOpen);
        NotesPanel.Visibility = Visible(editing.NotesOpen);
        AddNotesButton.Visibility = Visible(!editing.NotesOpen);
        EditedRelatedPanel.Visibility = Visible(editing.Related.Count > 0);
        AddRelatedButton.Visibility = Visible(editing.Related.Count == 0);
        NotesHidden.Visibility = Visible(!editing.NotesShown);
        NotesBox.Visibility = Visible(editing.NotesShown);
        NotesEye.Content = editing.NotesShown ? "\uED1A" : "\uE890";
        NotesEye.ToolTip = editing.NotesShown ? "Hide the notes" : "Show the notes to change them";
        SavingBar.Visibility = Visible(editing.Saving);
        SaveButton.Content = editing.Saving ? "" : "Save";
        // Everything waits while it's saved, Cancel too, as on the Mac.
        EditorPanel.IsEnabled = !editing.Saving;
        EditFootnote.SetResourceReference(
            TextBlock.ForegroundProperty,
            editing.Error is not null ? "SystemFillColorCriticalBrush"
                : editing.FootnoteWarns ? "SystemFillColorCautionBrush" : "TextFillColorSecondaryBrush");
        RelatedFoot.Text = !editing.Abilities.Related ? "Related logins need your server on 0.27.0 or later."
            : editing.Related.Count > 0 ? "Say what each is to this login, such as Phone number or Recovery email."
            : "";
        RelatedFoot.Visibility = Visible(RelatedFoot.Text.Length > 0);
    }

    // MARK: Starting, saving, cancelling

    private void NewLoginClicked(object sender, RoutedEventArgs e) => model.NewLogin();

    private async void EditClicked(object sender, RoutedEventArgs e) => await model.EditAsync();

    private void DuplicateClicked(object sender, RoutedEventArgs e) => model.Duplicate();

    private async void SaveClicked(object sender, RoutedEventArgs e) => await model.SaveAsync();

    private void CancelEditClicked(object sender, RoutedEventArgs e) => model.StopEditing();

    /// Enter in a field of one line saves, as a dialog's default button does.
    private async void EditFieldKeyDown(object sender, KeyEventArgs e)
    {
        if (e.Key != Key.Enter || Keyboard.Modifiers != ModifierKeys.None
            || e.OriginalSource is TextBox { AcceptsReturn: true })
        {
            return;
        }
        e.Handled = true;
        if (model.Editor?.CanSave == true)
        {
            await model.SaveAsync();
        }
    }

    /// In the description and notes, Enter starts a new line; Ctrl+Enter saves.
    private async void EditLinesKeyDown(object sender, KeyEventArgs e)
    {
        if (e.Key == Key.Enter && Keyboard.Modifiers == ModifierKeys.Control)
        {
            e.Handled = true;
            if (model.Editor?.CanSave == true)
            {
                await model.SaveAsync();
            }
        }
    }

    /// Leaving a login with unsaved changes, as a document's window asks on closing.
    private async Task AskLeavingAsync(Leaving asked)
    {
        var answer = await AskAsync(model.LeavingTitle, model.LeavingText, ["Save", "Don't save", "Cancel"]);
        await model.AnswerLeavingAsync(asked, answer switch
        {
            0 => LeavingAnswer.Save,
            1 => LeavingAnswer.DontSave,
            _ => LeavingAnswer.Cancel,
        });
    }

    /// Closing the window with unsaved changes asks first; otherwise our copy leaves the
    /// clipboard, as quitting ends the timer that would clear it.
    private void WindowClosing(object? sender, CancelEventArgs e)
    {
        // A question or a list is in front: it's answered first, as a dialog's owner waits.
        if (AskOverlay.Visibility == Visibility.Visible || PickOverlay.Visibility == Visibility.Visible)
        {
            e.Cancel = true;
            quitting = false;
            ShowAgain();
            return;
        }
        if (model.Editor is { Changed: true })
        {
            e.Cancel = true;
            ShowAgain();
            model.AfterEditing(Close);
            return;
        }
        if (KeepsRunning)
        {
            KeepWindowPlace();
        }
        // Keystead stays by the clock, as the Mac app keeps running with its window closed.
        if (KeepsRunning && !quitting && model.Settings.KeepRunning)
        {
            e.Cancel = true;
            Hide();
            Hidden?.Invoke();
            return;
        }
        model.ClearClipboardBeforeQuitting();
    }

    /// Whether closing the window can keep Keystead running: with its notification icon.
    internal bool KeepsRunning { get; set; }

    /// The window closed with Keystead still running.
    internal event Action? Hidden;

    private bool quitting;

    /// Quits Keystead, rather than closing its window: from the icon's menu, or as Windows
    /// shuts down or signs out.
    internal void Quit()
    {
        quitting = true;
        Close();
    }

    internal void QuitWhenClosed() => quitting = true;

    /// Something to answer first is in a window that's hidden: shown, so it can be.
    private void ShowAgain()
    {
        if (!IsVisible)
        {
            Show();
            Activate();
        }
    }

    // MARK: Signing in

    private sealed record Choice(string Value, string Title);

    /// Sign in with: the password, a code or link by email, an account elsewhere, or
    /// another one named here, as the Mac's pop-up offers them.
    private void FillSignInChoices(LoginEditor editing)
    {
        fillingChoices = true;
        SignInBox.Items.Clear();
        ComboBoxItem Item(string value, string title)
        {
            var item = new ComboBoxItem { Content = title, Tag = value };
            SignInBox.Items.Add(item);
            return item;
        }
        Item("", "Password");
        Item("email", "Code or link by email");
        SignInBox.Items.Add(Divider());
        var accounts = KeysteadFfiMethods.SignInAccounts();
        foreach (var account in accounts)
        {
            Item(account, LoginEditor.SignInName(account));
        }
        // Another account, or one a newer app named, as this login has it.
        if (editing.SignIn.Length > 0 && editing.SignIn != "email" && !accounts.Contains(editing.SignIn))
        {
            Item(editing.SignIn, LoginEditor.SignInName(editing.SignIn));
        }
        SignInBox.Items.Add(Divider());
        Item("other:", "Other account…");
        SignInBox.SelectedItem = SignInBox.Items.OfType<ComboBoxItem>().FirstOrDefault(item => (string)item.Tag == editing.SignIn);
        fillingChoices = false;
    }

    private async void SignInChosen(object sender, SelectionChangedEventArgs e)
    {
        if (fillingChoices || model.Editor is not { } editing || SignInBox.SelectedItem is not ComboBoxItem { Tag: string chosen })
        {
            return;
        }
        if (chosen != "other:")
        {
            editing.SignIn = chosen;
        }
        else if (!SignInBox.IsDropDownOpen)
        {
            // Arrowed onto in the closed box: it asks only when picked from the list.
            FillSignInChoices(editing);
        }
    }

    /// Other account… picked from the list: its name is asked for once the list closes.
    private async void SignInBoxClosed(object sender, EventArgs e)
    {
        if (model.Editor is not { } editing || SignInBox.SelectedItem is not ComboBoxItem { Tag: "other:" })
        {
            return;
        }
        var current = editing.SignIn.StartsWith("other:", StringComparison.Ordinal) ? LoginEditor.SignInName(editing.SignIn) : "";
        var (answer, name) = await AskForTextAsync(
            "Other account", "The account this login signs in with, such as your company's.", current, "Okta", "OK");
        if (answer == 0 && name.Trim().Length > 0)
        {
            editing.SignIn = "other:" + Shortened(name.Trim());
        }
        else
        {
            FillSignInChoices(editing);
        }
    }

    /// The login of the mailbox or account it signs in with: None, those that may hold it,
    /// and Choose another login… for one it doesn't know.
    private async Task FillSignInLoginsAsync(LoginEditor editing, bool debounce = false)
    {
        var asked = ++candidatesAsked;
        if (debounce)
        {
            await Task.Delay(120);
            if (asked != candidatesAsked || model.Editor != editing)
            {
                return;
            }
        }
        var candidates = editing.SignsIn
            ? await model.SignInCandidatesAsync(editing.SignIn, editing.Username.Trim(), editing.Item.Id)
            : [];
        if (asked != candidatesAsked || model.Editor != editing)
        {
            return;
        }
        fillingChoices = true;
        SignInLoginBox.Items.Clear();
        SignInLoginBox.Items.Add(new ComboBoxItem { Content = "None", Tag = "" });
        var chosen = editing.SignInLogin;
        var chosenLogin = chosen.Length > 0 && chosen != editing.Item.Id ? model.FindItem(chosen) : null;
        if (chosen.Length > 0 && chosenLogin is null)
        {
            // One it's linked to that you can't open stays, as it is.
            SignInLoginBox.Items.Add(new ComboBoxItem { Content = "A login you can't open", Tag = chosen });
        }
        var offered = new List<ItemSummary>(candidates.Length + 1);
        var seen = new HashSet<string>();
        foreach (var id in candidates)
        {
            if (id != editing.Item.Id && seen.Add(id) && model.FindItem(id) is { } found)
            {
                offered.Add(found);
            }
        }
        if (chosenLogin is not null && seen.Add(chosenLogin.Id))
        {
            offered.Add(chosenLogin);
        }
        if (offered.Count > 0)
        {
            SignInLoginBox.Items.Add(Divider());
            foreach (var login in offered)
            {
                SignInLoginBox.Items.Add(new ComboBoxItem { Content = LoginChoice(login), Tag = login.Id });
            }
        }
        SignInLoginBox.Items.Add(Divider());
        SignInLoginBox.Items.Add(new ComboBoxItem { Content = "Choose another login…", Tag = "choose" });
        SignInLoginBox.SelectedItem = SignInLoginBox.Items.OfType<ComboBoxItem>().FirstOrDefault(item => (string)item.Tag == chosen);
        SignInLoginBox.ToolTip = editing.SignIn == "email"
            ? "The login of the mailbox the code or link goes to, if it's in Keystead"
            : "The login of the account it signs in with, if it's in Keystead";
        fillingChoices = false;
    }

    /// A line between a pop-up's groups, which can't be chosen.
    private static ComboBoxItem Divider() => new()
    {
        IsEnabled = false,
        Focusable = false,
        IsHitTestVisible = false,
        HorizontalContentAlignment = HorizontalAlignment.Stretch,
        Content = new Separator { Margin = new Thickness(0, 2, 0, 2) },
        MinHeight = 0,
        Padding = new Thickness(4, 0, 4, 0),
    };

    /// A login in a pop-up: its tile, its name and, under it, its username or website.
    private static UIElement LoginChoice(ItemSummary login)
    {
        var row = new StackPanel { Orientation = Orientation.Horizontal };
        var (text, font) = Tiles.Face(login);
        row.Children.Add(new Border
        {
            Width = 20,
            Height = 20,
            CornerRadius = new CornerRadius(3),
            Background = Tiles.Fill(login),
            VerticalAlignment = VerticalAlignment.Center,
            Child = new TextBlock
            {
                Text = text,
                FontFamily = font,
                FontSize = 10,
                FontWeight = FontWeights.SemiBold,
                Foreground = Brushes.White,
                HorizontalAlignment = HorizontalAlignment.Center,
                VerticalAlignment = VerticalAlignment.Center,
            },
        });
        var detail = login.Username.Length > 0 ? login.Username : login.Url;
        row.Children.Add(new TextBlock
        {
            Text = detail.Length > 0 ? $"{login.Name}  ·  {detail}" : login.Name,
            Margin = new Thickness(8, 0, 0, 0),
            VerticalAlignment = VerticalAlignment.Center,
            TextTrimming = TextTrimming.CharacterEllipsis,
            MaxWidth = 320,
        });
        return row;
    }

    private async void SignInLoginChosen(object sender, SelectionChangedEventArgs e)
    {
        if (fillingChoices || model.Editor is not { } editing || SignInLoginBox.SelectedItem is not ComboBoxItem { Tag: string chosen })
        {
            return;
        }
        if (chosen != "choose")
        {
            editing.SignInLogin = chosen;
        }
        else if (!SignInLoginBox.IsDropDownOpen)
        {
            // Arrowed onto in the closed box: the list of logins opens only when it's picked.
            await FillSignInLoginsAsync(editing);
        }
    }

    /// Choose another login… picked from the list: all your logins, once the list closes.
    private async void SignInLoginBoxClosed(object sender, EventArgs e)
    {
        if (model.Editor is not { } editing || SignInLoginBox.SelectedItem is not ComboBoxItem { Tag: "choose" })
        {
            return;
        }
        var mailbox = editing.SignIn == "email";
        var name = LoginEditor.SignInName(editing.SignIn);
        var picked = await PickLoginAsync(
            mailbox ? "Choose the mailbox's login" : $"Choose the {name} login",
            mailbox ? "The login of the mailbox the code or link goes to." : $"The login of the {name} account it signs in with.",
            editing.Item.Id, []);
        if (picked is not null)
        {
            editing.SignInLogin = picked;
        }
        else
        {
            await FillSignInLoginsAsync(editing);
        }
    }

    // MARK: The password

    /// What the login calls its password, as a menu under its label.
    private void PasswordNameClicked(object sender, RoutedEventArgs e)
    {
        if (model.Editor is not { } editing)
        {
            return;
        }
        var menu = new ContextMenu();
        var names = LoginEditor.CommonPasswordNames.Contains(editing.PasswordName)
            ? LoginEditor.CommonPasswordNames
            : [.. LoginEditor.CommonPasswordNames, editing.PasswordName];
        foreach (var name in names)
        {
            var item = new MenuItem { Header = Literal(name), IsCheckable = true, IsChecked = editing.PasswordName == name };
            item.Click += (_, _) => editing.PasswordName = name;
            menu.Items.Add(item);
        }
        menu.Items.Add(new Separator());
        var custom = new MenuItem { Header = "Custom…" };
        custom.Click += async (_, _) =>
        {
            var current = LoginEditor.CommonPasswordNames.Contains(editing.PasswordName) ? "" : editing.PasswordName;
            var (answer, typed) = await AskForTextAsync("Custom name", "What this login calls its password.", current, "Wi-Fi key", "OK");
            var chosen = Shortened(typed.Trim());
            if (answer == 0 && chosen.Length > 0)
            {
                editing.PasswordName = chosen.Equals("password", StringComparison.CurrentCultureIgnoreCase) ? "Password" : chosen;
            }
        };
        menu.Items.Add(custom);
        Open(menu, PasswordNameButton);
    }

    /// A new random password, as Generate's menu says how; hidden like any other until its
    /// eye shows it: generating isn't asking to see it.
    private void GenerateClicked(object sender, RoutedEventArgs e)
    {
        if (model.Editor is { } editing)
        {
            editing.Password = PasswordGenerator.Generate();
        }
    }

    /// Generate's menu: the length, then what goes in with the letters, symbols listed so
    /// it's clear which a site will get. Choosing one makes a new password that way.
    private void GenerateMenuClicked(object sender, RoutedEventArgs e)
    {
        var menu = new ContextMenu();
        foreach (var length in PasswordGenerator.Lengths)
        {
            var item = new MenuItem { Header = $"{length} characters", IsCheckable = true, IsChecked = length == PasswordGenerator.Length };
            item.Click += (_, _) => Generated(length: length);
            menu.Items.Add(item);
        }
        var other = new MenuItem { Header = "Other length…" };
        other.Click += async (_, _) =>
        {
            var rules = PasswordGenerator.Rules;
            var (answer, typed) = await AskForTextAsync(
                "Password length", $"Characters, {rules.MinLength} to {rules.MaxLength}.",
                PasswordGenerator.Length.ToString(CultureInfo.CurrentCulture), "", "OK",
                text => int.TryParse(text.Trim(), out var length) && length >= rules.MinLength && length <= rules.MaxLength
                    ? null
                    : $"A length from {rules.MinLength} to {rules.MaxLength}.");
            if (answer == 0)
            {
                Generated(length: int.Parse(typed.Trim(), CultureInfo.CurrentCulture));
            }
        };
        menu.Items.Add(other);
        menu.Items.Add(new Separator());
        var digits = new MenuItem { Header = "Digits", IsCheckable = true, IsChecked = PasswordGenerator.Digits };
        digits.Click += (_, _) => Generated(digits: !PasswordGenerator.Digits);
        menu.Items.Add(digits);
        var symbols = new MenuItem
        {
            Header = Literal($"Symbols ({PasswordGenerator.SymbolList})"),
            IsCheckable = true,
            IsChecked = PasswordGenerator.Symbols,
        };
        symbols.Click += (_, _) => Generated(symbols: !PasswordGenerator.Symbols);
        menu.Items.Add(symbols);
        Open(menu, GenerateMenuButton, fromRight: true);
    }

    private void Generated(int? length = null, bool? digits = null, bool? symbols = null)
    {
        PasswordGenerator.Set(length, digits, symbols);
        GenerateButton.ToolTip = $"Make a random {PasswordGenerator.Length}-character password";
        if (model.Editor is { } editing)
        {
            editing.Password = PasswordGenerator.Generate();
        }
    }

    // MARK: Custom fields, related logins, notes

    private void AddFieldClicked(object sender, RoutedEventArgs e)
    {
        if (model.Editor is not { } editing)
        {
            return;
        }
        editing.AddField(new EditedField());
        // Its name, ready to type.
        Dispatcher.BeginInvoke(DispatcherPriority.Loaded, () =>
        {
            if (FieldsList.ItemContainerGenerator.ContainerFromIndex(editing.Fields.Count - 1) is DependencyObject row
                && Descendant<TextBox>(row) is { } name)
            {
                name.Focus();
            }
        });
    }

    /// Its handle, pressed and moved, drags a field up or down among the others.
    private void FieldHandleMouseMove(object sender, MouseEventArgs e)
    {
        if (e.LeftButton == MouseButtonState.Pressed && sender is FrameworkElement { DataContext: EditedField field } handle)
        {
            DragDrop.DoDragDrop(handle, new DataObject(typeof(EditedField), field), DragDropEffects.Move);
        }
    }

    /// The field being dragged takes the place of the one it's over, the others making room
    /// as it goes, as the Mac's do.
    private void FieldDragOver(object sender, DragEventArgs e)
    {
        e.Effects = DragDropEffects.None;
        if (model.Editor is { } editing && e.Data.GetData(typeof(EditedField)) is EditedField dragged
            && (sender as FrameworkElement)?.DataContext is EditedField over)
        {
            e.Effects = DragDropEffects.Move;
            if (over != dragged)
            {
                editing.MoveField(dragged, editing.Fields.IndexOf(over));
            }
        }
        e.Handled = true;
    }

    private void FieldDropped(object sender, DragEventArgs e) => e.Handled = true;

    /// Alt+Up and Alt+Down in a field's name move the field, its name keeping the keyboard.
    private void FieldNameKeyDown(object sender, KeyEventArgs e)
    {
        if (e.Key != Key.System || e.SystemKey is not (Key.Up or Key.Down) || Keyboard.Modifiers != ModifierKeys.Alt
            || model.Editor is not { } editing || (sender as FrameworkElement)?.DataContext is not EditedField field)
        {
            return;
        }
        e.Handled = true;
        editing.MoveField(field, editing.Fields.IndexOf(field) + (e.SystemKey == Key.Up ? -1 : 1));
        Dispatcher.BeginInvoke(DispatcherPriority.Loaded, () =>
        {
            if (FieldsList.ItemContainerGenerator.ContainerFromItem(field) is DependencyObject row
                && Descendant<TextBox>(row) is { } name)
            {
                name.Focus();
            }
        });
    }

    /// Locked, a field is hidden like the password; unlocked, shown on the login's page.
    private void FieldLockClicked(object sender, RoutedEventArgs e)
    {
        if ((sender as FrameworkElement)?.DataContext is EditedField field)
        {
            field.Hidden = !field.Hidden;
        }
    }

    private void RemoveFieldClicked(object sender, RoutedEventArgs e)
    {
        if ((sender as FrameworkElement)?.DataContext is EditedField field)
        {
            model.Editor?.Fields.Remove(field);
        }
    }

    private void AddDescriptionClicked(object sender, RoutedEventArgs e)
    {
        if (model.Editor is { } editing)
        {
            editing.DescriptionOpen = true;
            ReadyToType(DescriptionPanel, DescriptionBox);
        }
    }

    private void AddNotesClicked(object sender, RoutedEventArgs e)
    {
        if (model.Editor is { } editing)
        {
            editing.OpenNotes();
            ReadyToType(NotesPanel, NotesBox);
        }
    }

    /// A part just opened: its box has the keyboard, and all of it shows, scrolled to if need be.
    private void ReadyToType(FrameworkElement part, TextBox box) =>
        Dispatcher.BeginInvoke(DispatcherPriority.Loaded, () =>
        {
            box.Focus();
            part.BringIntoView();
        });

    private async void AddRelatedClicked(object sender, RoutedEventArgs e)
    {
        if (model.Editor is not { } editing)
        {
            return;
        }
        var picked = await PickLoginAsync(
            "Choose a related login", "Another login this one goes with, such as the VoIP account its phone number is on.",
            editing.Item.Id, editing.Related.Select(link => link.Login));
        if (picked is not null && model.Editor == editing)
        {
            var link = editing.AddRelated(picked);
            // Its label, ready to type what it is to this login.
            _ = Dispatcher.BeginInvoke(DispatcherPriority.Loaded, () =>
            {
                if (RelatedList.ItemContainerGenerator.ContainerFromItem(link) is FrameworkElement row
                    && Descendant<TextBox>(row) is { } label)
                {
                    label.Focus();
                    // The first one's part has only just opened, perhaps out of sight.
                    row.BringIntoView();
                }
            });
        }
    }

    private async void RelinkClicked(object sender, RoutedEventArgs e)
    {
        if (model.Editor is not { } editing || (sender as FrameworkElement)?.DataContext is not EditedRelated link)
        {
            return;
        }
        var picked = await PickLoginAsync(
            "Choose a related login", "Another login this one goes with, such as the VoIP account its phone number is on.",
            editing.Item.Id, editing.Related.Where(other => other != link).Select(other => other.Login));
        if (picked is not null && model.Editor == editing)
        {
            editing.Relink(link, picked);
        }
    }

    private void RemoveRelatedClicked(object sender, RoutedEventArgs e)
    {
        if ((sender as FrameworkElement)?.DataContext is EditedRelated link)
        {
            model.Editor?.Related.Remove(link);
        }
    }

    private void NotesEyeClicked(object sender, RoutedEventArgs e)
    {
        if (model.Editor is not { } editing)
        {
            return;
        }
        editing.NotesShown = !editing.NotesShown;
        if (editing.NotesShown)
        {
            Dispatcher.BeginInvoke(DispatcherPriority.Input, () => NotesBox.Focus());
        }
    }

    // MARK: Viewing: related logins

    private void ShowLinkedClicked(object sender, RoutedEventArgs e)
    {
        if ((sender as FrameworkElement)?.DataContext is DetailRow { LinkedLogin: { } id })
        {
            model.ShowLogin(id);
        }
    }

    private void FolderRowClicked(object sender, RoutedEventArgs e)
    {
        if (model.Selected is { } login)
        {
            model.ShowFolderOf(login.Id);
        }
    }

    private void RelatedClicked(object sender, RoutedEventArgs e)
    {
        if ((sender as FrameworkElement)?.DataContext is RelatedRow { CanShow: true } row)
        {
            model.ShowLogin(row.Id);
        }
    }

    private void EditorScrolled(object sender, ScrollChangedEventArgs e) =>
        EditorEdge.Opacity = EditorScroll.VerticalOffset > 0 ? 1 : 0;

    /// Save and Cancel are beside the name while it still has room to be read there; in a
    /// narrow pane they go under it.
    private void EditorHeaderSized(object sender, SizeChangedEventArgs e)
    {
        var beside = e.NewSize.Width >= 440;
        Grid.SetRow(EditorButtons, beside ? 0 : 1);
        Grid.SetColumn(EditorButtons, beside ? 2 : 0);
        Grid.SetColumnSpan(EditorButtons, beside ? 1 : 3);
        // Beside it, level with it: its box reaches above the line it's on.
        EditorButtons.Margin = beside ? new Thickness(12, -3, 0, 0) : new Thickness(0, 12, 0, 0);
    }

    /// The labels' column, 180 wide on a full page, so custom fields' names fit theirs, and
    /// less in a narrow window, to leave the fields room; the same in every row, so they line up.
    private void EditorSized(object sender, SizeChangedEventArgs e)
    {
        var width = Math.Clamp(Math.Round(e.NewSize.Width * 0.29), 120, 180);
        EditorPanel.Resources["EditLabelWidth"] = new GridLength(width);
        EditorPanel.Resources["EditNameWidth"] = new GridLength(width - 14);
        // The menus, 220 wide where there's room: the card's borders, the row's margins and theirs.
        SignInBox.MinWidth = SignInLoginBox.MinWidth = Math.Clamp(e.NewSize.Width - width - 24, 0, 220);
    }

    // MARK: More: moving, archiving, deleting

    /// More, beside Edit: Duplicate, History…, Move to folder…, Archive… or Unarchive, then
    /// Delete…, as the list's right-click menu has them.
    private void MoreClicked(object sender, RoutedEventArgs e)
    {
        if (model.Selected?.Item is not { } item)
        {
            return;
        }
        var changes = AppModel.CanChange(item);
        var menu = new ContextMenu();
        MenuItem Add(string header, string glyph, RoutedEventHandler click, bool enabled = true, string gesture = "")
        {
            var entry = new MenuItem { Header = header, Icon = MenuIcons.Of(glyph), IsEnabled = enabled, InputGestureText = gesture };
            entry.Click += click;
            menu.Items.Add(entry);
            return entry;
        }
        Add("Duplicate", MenuIcons.Duplicate, DuplicateClicked);
        Add("History…", MenuIcons.History, HistoryClicked, AppModel.CanSeeHistory(item), gesture: "Ctrl+H");
        menu.Items.Add(new Separator());
        Add("Move to folder…", MenuIcons.Move, MoveClicked, AppModel.CanMove(item));
        if (item.ArchivedAt is null)
        {
            Add("Archive…", MenuIcons.Archive, ArchiveClicked, changes);
        }
        else
        {
            Add("Unarchive", MenuIcons.Archive, UnarchiveClicked, changes);
        }
        menu.Items.Add(new Separator());
        Add("Delete…", MenuIcons.Delete, DeleteClicked, changes, gesture: "Del");
        Open(menu, MoreButton, fromRight: true);
    }

    private async void DeleteClicked(object sender, RoutedEventArgs e) => await AskToDeleteAsync();

    private async Task AskToDeleteAsync()
    {
        if (model.HasSeveral)
        {
            await AskToDeleteSeveralAsync();
            return;
        }
        if (model.IsEditing || model.Selected?.Item is not { } item || !AppModel.CanChange(item))
        {
            return;
        }
        var keeps = await model.KeepsDeletedAsync();
        // Something else asked or changed meanwhile: not asked over it.
        if (asking is not null || model.IsEditing || model.Selected?.Id != item.Id || model.Phase != Phase.Unlocked)
        {
            return;
        }
        // Enter cancels; deleting takes a deliberate click, as on the Mac.
        var answer = await AskAsync($"Delete “{item.Name}”?", AppModel.DeleteConsequence(item, keeps), ["Delete", "Cancel"], accent: 1);
        if (answer == 0 && model.Selected?.Id == item.Id)
        {
            await model.DeleteSelectedAsync();
        }
    }

    private async void ArchiveClicked(object sender, RoutedEventArgs e)
    {
        if (model.IsEditing || model.Selected?.Item is not { } item || !AppModel.CanChange(item))
        {
            return;
        }
        if (!model.ServerTakesArchive)
        {
            model.Message = "Archiving logins needs your server on 0.27.0 or later.";
            return;
        }
        var (answer, reason) = await AskForTextAsync(
            $"Archive “{item.Name}”?", AppModel.ArchiveConsequence, "", "Why, such as Account closed (optional)", "Archive",
            optional: true);
        if (answer == 0 && model.Selected?.Id == item.Id)
        {
            await model.ArchiveSelectedAsync(reason);
        }
    }

    private async void UnarchiveClicked(object sender, RoutedEventArgs e)
    {
        if (!model.IsEditing)
        {
            await model.UnarchiveSelectedAsync();
        }
    }

    private async void MoveClicked(object sender, RoutedEventArgs e)
    {
        if (model.IsEditing || model.Selected?.Item is not { } item || !AppModel.CanMove(item))
        {
            return;
        }
        var targets = model.MoveTargets();
        var picked = await PickAsync(
            $"Move “{item.Name}”", "Where it goes: a few letters of a folder's name find it.", "Move", "No folders match",
            FolderPicks(targets.Select(target => target.Folder)));
        if (picked is null)
        {
            return;
        }
        var folder = targets.First(target => (target.Folder ?? "") == picked).Folder;
        // Asked first when that changes who has it besides you, as dragging it onto a folder
        // asks on the Mac.
        if (await model.MoveQuestionAsync(folder) is { } question)
        {
            var to = folder is null ? "No folder" : $"“{folder}”";
            if (await AskAsync($"Move “{item.Name}” to {to}?", question, ["Move", "Cancel"]) != 0)
            {
                return;
            }
        }
        if (model.Selected?.Id == item.Id)
        {
            await model.MoveSelectedAsync(folder);
        }
    }

    // MARK: The tile

    private void TileClicked(object sender, RoutedEventArgs e)
    {
        if (model.Editor is not { } editing)
        {
            return;
        }
        ShowTileChoices(editing);
        PictureNote.Text = PictureHint(editing);
        TilePopup.IsOpen = true;
        Dispatcher.BeginInvoke(DispatcherPriority.Input, () => TilePicker.Focus());
    }

    private static string PictureHint(LoginEditor editing) =>
        !editing.Abilities.WebsiteIcons ? "Pictures on tiles need your server on 0.27.0 or later."
        : editing.HasTileImage ? "Paste another picture here with Ctrl+V to replace it."
        : "Or paste a picture here with Ctrl+V.";

    /// The picker's colours and symbols, the chosen ones marked.
    private void ShowTileChoices(LoginEditor editing)
    {
        ColorSwatches.Children.Clear();
        Button Swatch(string name, Brush fill, string label)
        {
            var swatch = new Button
            {
                Template = (ControlTemplate)FindResource("SwatchTemplate"),
                Background = fill,
                // The templates' triggers compare it as text.
                Tag = editing.TileColor == name ? "True" : "False",
                Margin = new Thickness(0, 0, 6, 0),
                ToolTip = label,
                Cursor = Cursors.Hand,
            };
            System.Windows.Automation.AutomationProperties.SetName(swatch, label);
            swatch.Click += (_, _) =>
            {
                editing.TileColor = name;
                ShowTileChoices(editing);
            };
            ColorSwatches.Children.Add(swatch);
            return swatch;
        }
        var rainbow = new LinearGradientBrush(
            new GradientStopCollection(new[] { "#E81123", "#FF8C00", "#FFB900", "#107C10", "#0078D4", "#881798" }
                .Select((hex, index) => new GradientStop((Color)ColorConverter.ConvertFromString(hex), index / 5.0))),
            new Point(0, 0), new Point(1, 1));
        Swatch("", rainbow, "Automatic, from its website");
        foreach (var name in Tiles.ColorNames)
        {
            Swatch(name, Tiles.ColorBrush(name), CultureInfo.CurrentCulture.TextInfo.ToTitleCase(name));
        }

        SymbolGrid.Children.Clear();
        Button Symbol(string icon, string text, FontFamily font, string label)
        {
            var button = new Button
            {
                Template = (ControlTemplate)FindResource("SymbolTemplate"),
                Content = new TextBlock { Text = text, FontFamily = font, FontSize = 15, FontWeight = icon.Length == 0 ? FontWeights.SemiBold : FontWeights.Normal },
                Tag = !editing.HasTileImage && editing.TileIcon == icon ? "True" : "False",
                ToolTip = label,
            };
            System.Windows.Automation.AutomationProperties.SetName(button, label);
            button.Click += (_, _) =>
            {
                editing.TileIcon = icon;
                // Picking a symbol or the letter puts the picture away, as on the Mac.
                if (editing.HasTileImage)
                {
                    editing.TileImage = null;
                }
                ShowTileChoices(editing);
            };
            SymbolGrid.Children.Add(button);
            return button;
        }
        Symbol("", editing.Initial, Tiles.LetterFont, "Letter");
        foreach (var name in Tiles.SymbolNames)
        {
            Symbol($"symbol:{name}", Tiles.SymbolGlyph(name), Tiles.IconFont, CultureInfo.CurrentCulture.TextInfo.ToTitleCase(name));
        }

        var site = Site(editing.Url);
        SiteIconButton.Content = editing.HasTileImage ? "Get from website" : "Use site icon";
        SiteIconButton.IsEnabled = editing.Abilities.WebsiteIcons && site is not null && IconBar.Visibility != Visibility.Visible;
        SiteIconButton.ToolTip = !editing.Abilities.WebsiteIcons ? "Site icons need your server on 0.27.0 or later"
            : site is null ? "Give the login a website first"
            : editing.HasTileImage ? $"Fetches a fresh copy of {site}'s icon from {site}"
            : $"Uses the icon another of your logins keeps for {site}, or else fetches it from {site}, and keeps it with this login";
        ChooseImageButton.IsEnabled = editing.Abilities.WebsiteIcons && IconBar.Visibility != Visibility.Visible;
        ChooseImageButton.ToolTip = editing.Abilities.WebsiteIcons ? "Puts a picture from a file on the tile" : "Pictures on tiles need your server on 0.27.0 or later";
        // White behind a site's icon, as the tile draws it; an empty well until there's one.
        PictureWell.SetResourceReference(Border.BackgroundProperty, editing.HasTileImage ? "SolidBackgroundFillColorBaseBrush" : "SubtleFillColorSecondaryBrush");
        if (editing.HasTileImage)
        {
            PictureWell.Background = Brushes.White;
        }
        ResetTileButton.IsEnabled = editing.TileColor.Length > 0 || editing.TileIcon.Length > 0 || editing.HasTileImage;
    }

    /// The login's site, as its website says; null without one.
    private static string? Site(string url)
    {
        var trimmed = url.Trim();
        return trimmed.Length > 0
            && Uri.TryCreate(trimmed.Contains("://") ? trimmed : "https://" + trimmed, UriKind.Absolute, out var uri)
            && uri.Host.Length > 0
            ? uri.Host
            : null;
    }

    private async void SiteIconClicked(object sender, RoutedEventArgs e)
    {
        if (model.Editor is not { } editing)
        {
            return;
        }
        await UsePictureAsync(editing, () => model.WebsiteIconAsync(editing.Url.Trim(), fresh: editing.HasTileImage));
    }

    /// Reads the one-time code secret from a screenshot or image of the site's QR code, as
    /// the Mac does. It opens where the Snipping Tool keeps screenshots, if there is one.
    private async void ReadQrCodeClicked(object sender, RoutedEventArgs e)
    {
        if (model.Editor is not { } editing)
        {
            return;
        }
        var dialog = new OpenFileDialog
        {
            Title = "Choose a screenshot or image of the site's QR code",
            Filter = "Pictures|*.png;*.jpg;*.jpeg;*.gif;*.bmp;*.webp|All files|*.*",
        };
        var screenshots = System.IO.Path.Combine(
            Environment.GetFolderPath(Environment.SpecialFolder.MyPictures), "Screenshots");
        if (System.IO.Directory.Exists(screenshots))
        {
            dialog.InitialDirectory = screenshots;
        }
        // Locked, or the editor gone, while the dialog was open: nothing to read it into.
        if (dialog.ShowDialog(this) != true || model.Editor != editing || model.Phase != Phase.Unlocked)
        {
            return;
        }
        await model.ReadOneTimeCodeQrAsync(editing, dialog.FileName);
    }

    private async void ChooseImageClicked(object sender, RoutedEventArgs e)
    {
        if (model.Editor is not { } editing)
        {
            return;
        }
        TilePopup.StaysOpen = true;
        var dialog = new OpenFileDialog
        {
            Title = "Choose a picture for the tile",
            Filter = "Pictures|*.png;*.jpg;*.jpeg;*.gif;*.bmp;*.ico;*.tif;*.tiff|All files|*.*",
        };
        var chosen = dialog.ShowDialog(this) == true;
        TilePopup.StaysOpen = false;
        // Locked, or the editor gone, while the dialog was open: nothing to go back to.
        if (model.Editor != editing || model.Phase != Phase.Unlocked)
        {
            return;
        }
        TilePopup.IsOpen = true;
        if (!chosen)
        {
            return;
        }
        await UsePictureAsync(editing, async () =>
        {
            var picture = new BitmapImage();
            picture.BeginInit();
            picture.CacheOption = BitmapCacheOption.OnLoad;
            picture.UriSource = new Uri(dialog.FileName);
            picture.EndInit();
            picture.Freeze();
            return await AppModel.TilePictureAsync(picture);
        });
    }

    /// Escape closes the picker; Ctrl+V puts a picture from the clipboard on the tile.
    private async void TilePopupKeyDown(object sender, KeyEventArgs e)
    {
        if (e.Key == Key.Escape)
        {
            TilePopup.IsOpen = false;
            TileButton.Focus();
            e.Handled = true;
        }
        else if (e.Key == Key.V && Keyboard.Modifiers == ModifierKeys.Control && !EmojiBox.IsKeyboardFocused
            && model.Editor is { Abilities.WebsiteIcons: true } editing && SecureClipboard.HasPicture)
        {
            e.Handled = true;
            // Reading it fails if another app keeps the clipboard; that shows under the choices.
            await UsePictureAsync(editing, () => Clipboard.GetImage() is { } picture
                ? AppModel.TilePictureAsync(picture)
                : throw new InvalidOperationException("the clipboard's picture can't be read"));
        }
    }

    /// Puts a picture on the tile, saying what went wrong if it can't be.
    private async Task UsePictureAsync(LoginEditor editing, Func<Task<byte[]>> picture)
    {
        IconBar.Visibility = Visibility.Visible;
        ShowTileChoices(editing);
        try
        {
            var png = await picture();
            if (model.Editor == editing)
            {
                editing.TileImage = png;
                editing.TileIcon = "";
                PictureNote.Text = PictureHint(editing);
            }
        }
        catch (Exception error)
        {
            PictureNote.Text = $"That picture can't be used: {AppModel.Describe(error)}.";
        }
        finally
        {
            IconBar.Visibility = Visibility.Collapsed;
            if (model.Editor == editing)
            {
                ShowTileChoices(editing);
            }
        }
    }

    private void ResetTileClicked(object sender, RoutedEventArgs e)
    {
        if (model.Editor is not { } editing)
        {
            return;
        }
        editing.TileColor = "";
        editing.TileIcon = "";
        if (editing.HasTileImage)
        {
            editing.TileImage = null;
        }
        PictureNote.Text = PictureHint(editing);
        ShowTileChoices(editing);
    }

    /// The last emoji typed or pasted goes on the tile; the box empties for the next.
    private void EmojiTyped(object sender, TextChangedEventArgs e)
    {
        if (model.Editor is not { } editing || EmojiBox.Text.Length == 0)
        {
            return;
        }
        var emoji = LastEmoji(EmojiBox.Text);
        Dispatcher.BeginInvoke(() => EmojiBox.Text = "");
        if (emoji is null)
        {
            return;
        }
        editing.TileIcon = "emoji:" + emoji;
        if (editing.HasTileImage)
        {
            editing.TileImage = null;
        }
        ShowTileChoices(editing);
    }

    /// The last character that's an emoji: one in the emoji blocks, or asking to be drawn
    /// as one (with U+FE0F), or a keycap.
    private static string? LastEmoji(string text)
    {
        string? last = null;
        var elements = StringInfo.GetTextElementEnumerator(text);
        while (elements.MoveNext())
        {
            var element = (string)elements.Current;
            if (element.EnumerateRunes().Any(rune => rune.Value is >= 0x1F000 and <= 0x1FAFF or >= 0x2600 and <= 0x27BF
                    or 0xFE0F or 0x20E3 or >= 0x2B00 and <= 0x2BFF or >= 0x2190 and <= 0x21FF))
            {
                last = element;
            }
        }
        return last;
    }

    // MARK: Asking

    private TaskCompletionSource<int>? asking;
    private Func<string, string?>? askCheck;
    private int askDefault;
    /// The open dialog's last button, Cancel.
    private int askCancel;

    /// Asks in a dialog over the window, as Windows' own dialogs ask: the first button does
    /// it, the last cancels, Enter is `accent`'s (the first unless said), and Escape the last.
    private Task<int> AskAsync(string title, string text, string[] buttons, int accent = 0) =>
        Ask(title, text, buttons, accent, input: null, check: null);

    /// Asks for a few words, such as a name: the answer and what's typed.
    private async Task<(int Answer, string Text)> AskForTextAsync(
        string title, string text, string current, string hint, string action,
        Func<string, string?>? check = null, bool optional = false)
    {
        var answer = await Ask(title, text, [action, "Cancel"], 0, (current, hint),
            check ?? (typed => optional || typed.Trim().Length > 0 ? null : "Type a name first."));
        return (answer, AskInput.Text);
    }

    private Task<int> Ask(string title, string text, string[] buttons, int accent, (string Text, string Hint)? input, Func<string, string?>? check)
    {
        // One open already takes Cancel, its own last button, never an answer meant for this one.
        if (asking is { } open)
        {
            asking = null;
            open.TrySetResult(askCancel);
        }
        askCancel = buttons.Length - 1;
        AskOption.Visibility = Visibility.Collapsed;
        askOptionChanged = null;
        AskTitle.Text = title;
        AskText.Text = text;
        AskText.Visibility = Visible(text.Length > 0);
        AskInput.Visibility = Visible(input is not null);
        AskInput.Text = input?.Text ?? "";
        Hint.SetText(AskInput, input?.Hint ?? "");
        AskProblem.Text = "";
        AskProblem.Visibility = Visibility.Collapsed;
        askCheck = check;
        askDefault = accent;
        AskButtons.Children.Clear();
        // As wide as Windows' own dialogs make them, and wider for a longer label: they share
        // the width evenly, the dialog widening for them up to the 548 Windows' widen to.
        var typeface = new Typeface(FontFamily, FontStyles.Normal, FontWeights.Normal, FontStretches.Normal);
        var pixelsPerDip = VisualTreeHelper.GetDpi(this).PixelsPerDip;
        var each = Math.Max(130, buttons.Max(label => new FormattedText(label, CultureInfo.CurrentUICulture,
            FlowDirection.LeftToRight, typeface, TryFindResource("ControlContentThemeFontSize") as double? ?? 14,
            Brushes.Black, pixelsPerDip).WidthIncludingTrailingWhitespace) + 34);
        AskButtons.MinWidth = buttons.Length * each;
        AskBox.Width = Math.Clamp(buttons.Length * each + 8 * (buttons.Length - 1) + 48, 480, 548);
        for (var index = 0; index < buttons.Length; index++)
        {
            var answer = index;
            var button = new Button
            {
                Content = buttons[index],
                HorizontalAlignment = HorizontalAlignment.Stretch,
                Margin = new Thickness(index == 0 ? 0 : 4, 0, index == buttons.Length - 1 ? 0 : 4, 0),
            };
            if (index == accent)
            {
                button.SetResourceReference(StyleProperty, "AccentButtonStyle");
            }
            button.Click += (_, _) => Answer(answer);
            AskButtons.Children.Add(button);
        }
        AskOverlay.Visibility = Visibility.Visible;
        asking = new TaskCompletionSource<int>();
        Dispatcher.BeginInvoke(DispatcherPriority.Input, () =>
        {
            if (input is not null)
            {
                AskInput.Focus();
                AskInput.SelectAll();
            }
            else
            {
                (AskButtons.Children[accent] as Button)?.Focus();
            }
        });
        return asking.Task;
    }

    /// The dialog's answer; the first, with a box, once what's typed will do.
    private void Answer(int answer)
    {
        if (asking is not { } waiting)
        {
            return;
        }
        if (answer == 0 && AskInput.Visibility == Visibility.Visible && askCheck?.Invoke(AskInput.Text) is { } problem)
        {
            AskProblem.Text = problem;
            AskProblem.Visibility = Visibility.Visible;
            AskInput.Focus();
            return;
        }
        asking = null;
        AskOverlay.Visibility = Visibility.Collapsed;
        waiting.TrySetResult(answer);
    }

    private void AskInputKeyDown(object sender, KeyEventArgs e)
    {
        if (e.Key == Key.Enter)
        {
            Answer(0);
            e.Handled = true;
        }
    }

    private void AskInputChanged(object sender, TextChangedEventArgs e) => AskProblem.Visibility = Visibility.Collapsed;

    /// The dialogs' keys: Escape is the last button, Enter the one marked; nothing behind
    /// them acts. False when none is open.
    private bool DialogKeyPressed(KeyEventArgs e)
    {
        if (PasswordKeyPressed(e) || JobKeyPressed(e))
        {
            return true;
        }
        if (AskOverlay.Visibility == Visibility.Visible)
        {
            if (e.Key == Key.Escape)
            {
                Answer(askCancel);
                e.Handled = true;
            }
            else if (e.Key == Key.Enter && !AskInput.IsKeyboardFocused && Keyboard.FocusedElement is not Button)
            {
                Answer(askDefault);
                e.Handled = true;
            }
            return true;
        }
        if (PickOverlay.Visibility == Visibility.Visible)
        {
            if (e.Key == Key.Escape)
            {
                Picked(null);
                e.Handled = true;
            }
            return true;
        }
        return HistoryKeyPressed(e) || ShareKeyPressed(e) || PortKeyPressed(e) || HelpKeyPressed(e) || GroupKeyPressed(e);
    }

    /// Locking takes the questions and lists away, unanswered.
    private void CloseDialogs()
    {
        model.CancelPassword();
        if (SetPasswordOverlay.Visibility == Visibility.Visible)
        {
            CloseSetPassword();
        }
        if (asking is { } waiting)
        {
            asking = null;
            AskOverlay.Visibility = Visibility.Collapsed;
            waiting.TrySetResult(askCancel);
        }
        Picked(null);
        CloseShare();
        CloseHistory();
        portBusy = false;
        ClosePort();
        if (HelpOverlay.Visibility == Visibility.Visible)
        {
            CloseHelp();
        }
        GroupOverlay.Visibility = Visibility.Collapsed;
        TilePopup.IsOpen = false;
    }

    // MARK: Picking a folder or a login

    /// A folder or a group, or a login, which shows the letters typed in bold, as quick search does.
    /// Folders step in by how deep they are; one that can't be picked shows greyed.
    internal sealed record PickItem(string Id, string Title, string Detail, string Glyph = "", ItemSummary? Login = null, string Query = "",
        int Depth = 0, bool Enabled = true, bool ShowsDetail = true)
    {
        private bool TwoLines => Login is not null || (ShowsDetail && Detail.Length > 0);
        public Thickness Indent => new(Depth * 16, TwoLines ? 4 : 0, 0, TwoLines ? 4 : 0);
        public double LinesHeight => TwoLines ? 36 : 0;

        /// A login, for what's typed.
        public static PickItem Of(ItemSummary login, string query) => new(login.Id, login.Name, "", Login: login, Query: query);

        /// Itself only, not one with the same values: `found` is one of them and changes when
        /// a row is drawn, and a list that can't find what it had selected keeps it selected.
        public bool Equals(PickItem? other) => ReferenceEquals(this, other);
        public override int GetHashCode() => System.Runtime.CompilerServices.RuntimeHelpers.GetHashCode(this);

        private SearchHighlight? found;

        /// Why a login came up: worked out only for the rows drawn.
        private SearchHighlight? Found => Login is { } login ? found ??= new SearchHighlight(login, Query) : null;

        public IReadOnlyList<TextRun> TitleRuns => Found?.Name ?? [new TextRun(Title, false)];

        /// A login's username and where it is, as quick search has them, and Archived if it is.
        public IReadOnlyList<TextRun> DetailRuns => Found is not { } why ? [new TextRun(Detail, false)]
            : Login is { ArchivedAt: null } ? why.Detail
            : [.. why.Detail, new TextRun(why.Detail.Count > 0 ? " · Archived" : "Archived", false)];

        public Visibility GlyphVisibility => Login is null ? Visibility.Visible : Visibility.Collapsed;
        public Visibility TileVisibility => Login is null ? Visibility.Collapsed : Visibility.Visible;
        public Visibility DetailVisibility => ShowsDetail && DetailRuns.Any(run => run.Text.Length > 0) ? Visibility.Visible : Visibility.Collapsed;
        public Brush? TileFill => Login is { } login ? Tiles.Fill(login) : null;
        public string TileText => Login is { } login ? Tiles.Face(login).Text : "";
        public FontFamily TileFont => Login is { } login ? Tiles.Face(login).Font : Tiles.LetterFont;
    }

    /// Folders to pick from as a tree, as the navigation pane and File Explorer's show them:
    /// each by its own name under the one it's inside, stepped in, rather than by its whole
    /// path. One that can't be picked but holds one that can shows greyed, so the tree still
    /// reads. Searching finds them by name, each with where it is under it. No folder last.
    private static List<PickItem> FolderPicks(IEnumerable<string?> targets)
    {
        var all = targets.ToList();
        var names = all.OfType<string>().ToHashSet();
        var shown = new HashSet<string>(names);
        foreach (var name in names)
        {
            for (var above = AppModel.ParentFolder(name); above is not null; above = AppModel.ParentFolder(above))
            {
                shown.Add(above);
            }
        }
        var inside = shown.ToLookup(AppModel.ParentFolder);
        var order = StringComparer.Create(CultureInfo.CurrentCulture, CompareOptions.IgnoreCase | CompareOptions.NumericOrdering);
        var picks = new List<PickItem>();
        void Add(string? parent, int depth)
        {
            foreach (var name in inside[parent].OrderBy(AppModel.LastPart, order))
            {
                var where = AppModel.ParentFolder(name) is { } above ? $"In {above}" : "";
                picks.Add(new PickItem(name, AppModel.LastPart(name), where, Glyph: "\uE8B7", Depth: depth,
                    Enabled: names.Contains(name), ShowsDetail: false));
                Add(name, depth + 1);
            }
        }
        Add(null, 0);
        if (all.Contains(null))
        {
            picks.Add(new PickItem("", "No folder", "", Glyph: "\uE8B7"));
        }
        return picks;
    }

    private TaskCompletionSource<string?>? picking;
    private List<PickItem> pickAll = [];
    /// For a list of logins, those found for what's typed, as quick search finds them.
    private Func<string, IEnumerable<ItemSummary>>? pickLogins;
    private string pickEmpty = "";

    private Task<string?> PickAsync(string title, string text, string action, string empty, List<PickItem> items,
        Func<string, IEnumerable<ItemSummary>>? logins = null)
    {
        picking?.TrySetResult(null);
        PickTitle.Text = title;
        PickText.Text = text;
        PickText.Visibility = Visible(text.Length > 0);
        PickButton.Content = action;
        pickAll = items;
        pickLogins = logins;
        pickEmpty = empty;
        PickSearch.Text = "";
        FilterPicks();
        PickOverlay.Visibility = Visibility.Visible;
        picking = new TaskCompletionSource<string?>();
        Dispatcher.BeginInvoke(DispatcherPriority.Input, () => PickSearch.Focus());
        return picking.Task;
    }

    /// A login, from all yours but this one and those already chosen, searched as quick search
    /// searches.
    private Task<string?> PickLoginAsync(string title, string text, string except, IEnumerable<string> leavingOut)
    {
        var left = leavingOut.ToList();
        return PickAsync(title, text, "Choose", "No logins match", [],
            query => model.LoginsToChoose(except, left, query, limit: 250));
    }

    /// Logins as quick search finds them, the best first; anything else whose name or detail
    /// has every word typed. The first is chosen, for Enter to take.
    private void FilterPicks()
    {
        var query = PickSearch.Text;
        var words = query.Split(' ', StringSplitOptions.RemoveEmptyEntries | StringSplitOptions.TrimEntries);
        // Searching a tree lists what's found flat, each saying where it is.
        List<PickItem> shown = pickLogins is { } find
            ? [.. find(query).Select(login => PickItem.Of(login, query))]
            : words.Length == 0 ? pickAll
            : pickAll
                .Where(item => item.Enabled && words.All(word => item.Title.Contains(word, StringComparison.CurrentCultureIgnoreCase)
                    || item.Detail.Contains(word, StringComparison.CurrentCultureIgnoreCase)))
                .Select(item => item with { Depth = 0, ShowsDetail = true })
                .ToList();
        PickList.ItemsSource = shown;
        PickList.SelectedIndex = shown.FindIndex(item => item.Enabled);
        PickEmpty.Text = pickLogins is null && pickAll.Count == 0 ? "There's nowhere else for it to go." : pickEmpty;
        PickEmpty.Visibility = Visible(shown.Count == 0);
        PickButton.IsEnabled = shown.Any(item => item.Enabled);
    }

    private void PickSearchChanged(object sender, TextChangedEventArgs e) => FilterPicks();

    /// The arrows choose while the box keeps the typing; Enter takes the one chosen.
    private void PickSearchKeyDown(object sender, KeyEventArgs e)
    {
        var count = PickList.Items.Count;
        switch (e.Key)
        {
            case Key.Down when count > 0:
                StepPick(+1);
                e.Handled = true;
                break;
            case Key.Up when count > 0:
                StepPick(-1);
                e.Handled = true;
                break;
            case Key.Enter:
                Picked(PickList.SelectedItem as PickItem);
                e.Handled = true;
                break;
        }
    }

    /// The next one that can be picked, up or down, past the greyed ones.
    private void StepPick(int step)
    {
        for (var index = PickList.SelectedIndex + step; index >= 0 && index < PickList.Items.Count; index += step)
        {
            if (PickList.Items[index] is PickItem { Enabled: true })
            {
                PickList.SelectedIndex = index;
                PickList.ScrollIntoView(PickList.SelectedItem);
                return;
            }
        }
    }

    private void PickListKeyDown(object sender, KeyEventArgs e)
    {
        if (e.Key == Key.Enter)
        {
            Picked(PickList.SelectedItem as PickItem);
            e.Handled = true;
        }
    }

    private void PickClicked(object sender, RoutedEventArgs e) => Picked(PickList.SelectedItem as PickItem);

    private void PickDoubleClicked(object sender, MouseButtonEventArgs e)
    {
        if ((e.OriginalSource as FrameworkElement)?.DataContext is PickItem item)
        {
            Picked(item);
        }
    }

    private void PickCancelClicked(object sender, RoutedEventArgs e) => Picked(null);

    private void Picked(PickItem? item)
    {
        if (picking is not { } waiting || item is { Enabled: false })
        {
            return;
        }
        picking = null;
        PickOverlay.Visibility = Visibility.Collapsed;
        waiting.TrySetResult(item?.Id);
    }

    // MARK: Helpers

#if DEBUG
    /// The menu opened last, for snapshots to draw.
    private ContextMenu? openMenu;
#endif

    /// Opens a menu under its button, as a drop-down's menu opens: from its left edge, or
    /// for a button at the window's right, from its right edge, as Windows' More menus do.
    private void Open(ContextMenu menu, FrameworkElement under, bool fromRight = false)
    {
        menu.PlacementTarget = under;
        if (fromRight)
        {
            menu.Placement = PlacementMode.Custom;
            menu.CustomPopupPlacementCallback = (popup, target, _) =>
                [new CustomPopupPlacement(new Point(target.Width - popup.Width, target.Height), PopupPrimaryAxis.Vertical)];
        }
        else
        {
            menu.Placement = PlacementMode.Bottom;
        }
        menu.IsOpen = true;
#if DEBUG
        openMenu = menu;
#endif
    }

    /// Text for a menu as it's written: a menu takes "_" as marking its access key.
    private static string Literal(string text) => text.Replace("_", "__", StringComparison.Ordinal);

    /// At most as long as a name of the password's or an account's may be.
    private static string Shortened(string name) =>
        name.Length <= LoginEditor.LongestName ? name : name[..LoginEditor.LongestName];

    private static T? Descendant<T>(DependencyObject parent) where T : DependencyObject
    {
        for (var index = 0; index < VisualTreeHelper.GetChildrenCount(parent); index++)
        {
            var child = VisualTreeHelper.GetChild(parent, index);
            if (child is T found)
            {
                return found;
            }
            if (Descendant<T>(child) is { } deeper)
            {
                return deeper;
            }
        }
        return null;
    }

#if DEBUG
    /// What a snapshot draws over the window, as Windows draws it on screen: the tile
    /// picker or a menu that's open, where it shows; null for none.
    internal (FrameworkElement Visual, Point At)? DemoPopup()
    {
        var list = SignInBox.IsDropDownOpen ? (SignInBox.Template.FindName("PART_Popup", SignInBox) as Popup)?.Child as FrameworkElement : null;
        FrameworkElement? shown = TilePopup.IsOpen ? TilePicker : openMenu is { IsOpen: true } menu ? menu : list;
        if (shown is null || PresentationSource.FromVisual(shown) is null)
        {
            return null;
        }
        var dpi = VisualTreeHelper.GetDpi(this);
        var at = shown.PointToScreen(new Point(0, 0)) - PointToScreen(new Point(0, 0));
        return (shown, new Point(at.X / dpi.DpiScaleX, at.Y / dpi.DpiScaleY));
    }

    /// Editing for `--snapshot`: options `edit`, `newlogin`, `duplicate`, `filled`, `changed`,
    /// `signin=<how>`, `showpassword`, `shownotes`, `adddescription`, `related`, `addrelated=<typed>` (its list
    /// of logins open, searched), `editend`, `tilepicker`,
    /// `generatemenu`, `passwordname`, `signinlist`, `clickaway=<login>` (clicked in the list), `moremenu`, `loginmenu`,
    /// `ask=<delete, archive, move, share or leave>`, `rolemenu` (with `ask=share`).
    internal async Task ShowDemoEditingAsync(string[] options)
    {
        string? Option(string name) =>
            options.FirstOrDefault(option => option.StartsWith(name + "=", StringComparison.Ordinal))?[(name.Length + 1)..];
        if (options.Contains("newlogin"))
        {
            model.NewLogin();
            await Task.Delay(200);
        }
        if (options.Contains("duplicate"))
        {
            model.Duplicate();
            await Task.Delay(300);
        }
        if (options.Contains("edit"))
        {
            await model.EditAsync();
        }
        if (options.Contains("changepassword"))
        {
            await model.ChangePasswordAsync();
        }
        Update();
        UpdateLayout();
        if (model.Editor is { } editing)
        {
            if (options.Contains("filled"))
            {
                editing.Name = "Office router";
                editing.Url = "192.168.1.1";
                editing.Username = "admin";
                editing.Password = PasswordGenerator.Generate();
                editing.AddField(new EditedField("Wi-Fi password", "orange-kettle-42"));
            }
            if (options.Contains("changed"))
            {
                editing.Password = "new-and-better-password-1";
                editing.AddField(new EditedField("", "4096"));
            }
            if (Option("signin") is { } how)
            {
                editing.SignIn = how;
            }
            if (options.Contains("related"))
            {
                editing.AddRelated("15", "Recovery email");
                editing.AddRelated("10");
            }
            if (Option("addrelated") is { } typed)
            {
                // Add Related Login… clicked, then the letters typed.
                AddRelatedClicked(AddRelatedButton, new RoutedEventArgs());
                PickSearch.Text = typed;
                PickSearch.CaretIndex = typed.Length;
                if (options.Contains("chosen"))
                {
                    // Enter, a moment later as someone would press it: the best match chosen,
                    // its row's label ready to type.
                    await Task.Delay(300);
                    Picked(PickList.SelectedItem as PickItem);
                }
            }
            if (options.Contains("showpassword"))
            {
                PasswordSecret.Shown = true;
            }
            if (options.Contains("shownotes"))
            {
                editing.OpenNotes();
            }
            if (options.Contains("adddescription"))
            {
                AddDescriptionClicked(AddDescriptionButton, new RoutedEventArgs());
            }
            await Task.Delay(150);
            UpdateLayout();
            if (options.Contains("editend"))
            {
                EditorScroll.ScrollToEnd();
            }
            if (options.Contains("tilepicker"))
            {
                TileClicked(TileButton, new RoutedEventArgs());
            }
            if (options.Contains("generatemenu"))
            {
                GenerateMenuClicked(GenerateMenuButton, new RoutedEventArgs());
            }
            if (options.Contains("passwordname"))
            {
                PasswordNameClicked(PasswordNameButton, new RoutedEventArgs());
            }
            if (options.Contains("signinlist"))
            {
                SignInBox.IsDropDownOpen = true;
            }
        }
        if (Option("clickaway") is { } away)
        {
            // A click in the list, as the mouse makes it.
            LoginList.SelectedItem = model.Rows.First(row => row.Name == away);
            await Task.Delay(150);
        }
        if (options.Contains("moremenu"))
        {
            MoreClicked(MoreButton, new RoutedEventArgs());
        }
        // The selected login's right-click menu, under its row.
        if (options.Contains("loginmenu") && LoginList.ItemContainerGenerator.ContainerFromItem(model.Selected) is ListViewItem { ContextMenu: { } loginMenu } loginRow)
        {
            loginMenu.PlacementTarget = loginRow;
            loginMenu.Placement = PlacementMode.Bottom;
            loginMenu.IsOpen = true;
            openMenu = loginMenu;
        }
        switch (Option("ask"))
        {
            case "delete":
                _ = AskToDeleteAsync();
                break;
            case "archive":
                ArchiveClicked(this, new RoutedEventArgs());
                break;
            case "move":
                MoveClicked(this, new RoutedEventArgs());
                break;
            case "share":
                await ShowShareAsync();
                UpdateLayout();
                // The first role that can change, its menu open.
                var roleButton = new[] { SharePeople, ShareGroups }
                    .SelectMany(list => Enumerable.Range(0, list.Items.Count)
                        .Select(index => list.ItemContainerGenerator.ContainerFromIndex(index))
                        .OfType<DependencyObject>()
                        .Select(Descendant<Button>))
                    .FirstOrDefault(button => button is { IsVisible: true });
                if (options.Contains("rolemenu") && roleButton is not null)
                {
                    AccessRoleClicked(roleButton, new RoutedEventArgs());
                }
                break;
            case "leave":
                // A change, then another login clicked.
                if (model.Editor is { } changed)
                {
                    changed.Description = "Changed";
                    model.Selected = model.Rows.FirstOrDefault(row => row.Id != changed.Item.Id);
                }
                break;
        }
        await Task.Delay(250);
        UpdateLayout();
    }
#endif
}
