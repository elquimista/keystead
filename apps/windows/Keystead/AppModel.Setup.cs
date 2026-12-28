namespace Keystead;

/// Back and forward through the pages of setting up this PC: the pages' Back buttons, a
/// mouse's side buttons and the Back and Forward keys.
internal sealed partial class AppModel
{
    /// The pages gone back from, the next one forward on top.
    private readonly Stack<Phase> setupAhead = new();

    /// Where a setup page's Back button goes. The pages that wait have Cancel instead, which
    /// gives something up, so Back leaves them alone.
    private Phase? BackFrom(Phase page) => page switch
    {
        Phase.JoinTeam or Phase.NewServer or Phase.AddThisPc or Phase.Recover => Phase.Welcome,
        Phase.RecoverWithHelp => Phase.Recover,
        Phase.ChooseUnlock => unlockForm,
        _ => null,
    };

    public void GoBackInSetup()
    {
        if (BackFrom(Phase) is { } back)
        {
            Message = null;
            Phase = back;
        }
    }

    /// The page Forward goes to: the one last gone back from, until another way is taken.
    /// Choosing how to unlock is gone on to with the form's own Continue, for what it says now.
    public Phase? SetupForward => setupAhead.TryPeek(out var next) ? next : null;

    /// Counts the pages shown, so what waited on something can tell if its page was left.
    public int SetupPage { get; private set; }

    /// Keeps the pages gone back from as the page changes.
    private void NoteSetupPage(Phase from, Phase to)
    {
        SetupPage++;
        if (BackFrom(from) == to)
        {
            setupAhead.Push(from);
        }
        else if (SetupForward == to)
        {
            setupAhead.Pop();
        }
        else
        {
            setupAhead.Clear();
        }
        if (to is Phase.JoinTeam or Phase.NewServer or Phase.AddThisPc or Phase.Recover or Phase.RecoverWithHelp)
        {
            LookAhead();
        }
    }
}
