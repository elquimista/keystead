# Keystead for Windows

The Windows app: WPF on .NET 10, with the same Rust core as the Mac app and the CLI,
through UniFFI's C# bindings. It sets a PC up with an account (joining a team with an
invite, claiming a new server, adding this PC from another device, or recovering an
account), unlocks with Windows Hello or a Keystead password, and locks when you step away.
The welcome page offers those four as cards, as Settings lays out choices, each with an
icon and a line on what it's for, as the Mac's welcome does; each page of setting up has
the app's icon centred over it, as the Mac's (Recover's gives way when the window is too short for the page).
A wait shows a spinning ring, as Windows 11's ProgressRing (`ProgressRing.cs`). Pages move
as Windows 11's do (`MainWindow.Motion.cs`): setting up slides each page in from the right
going on and from the left going back, while the app's icon goes from where it was to its
place on the next page, shrinking from the welcome page's size or growing back to it, the
page keeping to its foot, as the Mac's does; the welcome page and the lock screen rise into
place a part at a time; once unlocked, the window and each page of another kind (the
logins, People, Groups, Recently deleted, your account) rise in. Motion follows Windows'
"Animation effects" setting.

Unlocked, it shows your logins the way Windows 11's own apps lay things out, not the way
the Mac app does: a navigation pane (the Mac's rows in its order, always all of them, empty
or not, so none moves; your account at its foot, with Sync now and Lock beside your name as the Mac's
sidebar ends, Lock its own row only when the pane is folded to icons), whose edge drags it
wider or narrower, as File Explorer's does, which collapses to icons in a narrow
window; the list, each login's username and, outside a folder's own list,
where it lives (its folder, whose it is, or who it's shared with), or in the Archive why
and when it was archived, as the Mac's lists say, its edge dragged to make it wider or
narrower (the same in People and Groups, and kept, as the pane's width is, in
`settings.json`), short of crowding the login beside it; and the selected login, with a command bar
(Edit, Share and more) and its details in a card, each row with its own copy and open buttons,
as on the Mac: labels at the left and values at the right (`LabelledRow.cs`), so a custom
field's long name fits, in a column in the middle of the pane, at most 640 wide, so on a wide
screen a value and its buttons stay near its label. While editing, what's typed is at the right
too. Recently deleted, People and Groups are laid out alike. Password health's Ignored is a row at the end of its
list rather than a group, which would have WPF make every row, not only those in view. The page's search is in the title bar, as Windows 11's own apps put it, its
hint saying how many there are ("Search 14 logins") or, in People and Groups, that it finds
both ("Search logins and people"), with what the page makes beside it: a
new login, an invite, a group, or Delete all in Recently deleted. Spacing is compact. The window runs up into its title bar over Mica,
as Settings does (`MainWindow.TitleBar.cs`): the pane's button, Back and Forward, the
app's icon and name, and Windows' own minimize, maximize and close, with their snap
layouts; before Windows 11 22H2 or in a high contrast theme, Windows' title bar stays and
the buttons have a row under it. There's no status bar: Sync now's tooltip says when it last
synced (F5 syncs too), and what was just done, as copying, floats over the window's foot
for a few seconds, or until the clipboard clears, as the Mac's notice does. What went wrong, or what to know, shows in an InfoBar at the window's
foot, a warning or (as after joining) information, with ✕ to close it, as the Mac's banner;
every question is asked in the window's own dialog. Menus show each command's icon, as Windows 11's do;
folders to move a login to (or share) are a tree, each by its own name, searched by name;
settings that are on or off are toggle switches, as in Settings, and each card on the
account page has its icon; a password's eye is inside its box where you type one to get
in, as Windows' own password boxes have it. When the pane's entries don't all fit, they
scroll under a line over Lock, as in Windows 11's navigation view.

- Passwords, one-time codes and custom fields copy to this PC's clipboard only: marked so
  Windows leaves them out of its clipboard history (Win+V) and doesn't sync them to your
  other devices, and cleared after 30 seconds if they're still there (`SecureClipboard`).
  If another app has the clipboard open, as clipboard managers and Remote Desktop can,
  copying waits up to 3 seconds without holding up the window, then says who has it; locking
  clears our copy as soon as it can. `--editcheck` tries both. Copy only through
  `SecureClipboard`: WPF's own `Clipboard` freezes the window meanwhile, then throws.
  Usernames, websites and custom fields shown rather than hidden copy as they are.
- Passwords, hidden custom fields and notes are decrypted only when shown or copied, and
  forgotten when you leave the login or Keystead locks. A custom field whose value isn't
  secret, such as an account number, can be shown instead: while editing, the lock on its
  row opens it, and its value is then on the login's page as the username is, and found
  by search. A field's handle drags it up or down, and Alt+Up or Alt+Down in its name moves
  it too; the order is saved. As on the Mac, the row itself lifts onto a card and follows the
  pointer while the others slide out of its way, and Escape puts it back
  (`MainWindow.FieldDragging.cs`). A long name ends in … on the login's page, whole in its
  tooltip. New fields start locked; shown ones need a 0.27.0 server, as related logins
  do, and apps before 0.45.0 keep them without showing them.
- Shortcuts follow KeePass's, which Windows users of password managers know: Ctrl+C copies
  the password, Ctrl+B the username, Ctrl+T the one-time code, Ctrl+U opens the
  website and Ctrl+Shift+U copies its address, as KeePass's Copy URL. Ctrl+F searches, F5
  syncs, Ctrl+D duplicates and Ctrl+L locks. Ctrl+1 to Ctrl+8 go to the pane's pages in
  order, from All logins to Groups, as the Mac's ⌘1 to ⌘8 (`PageKeys` in `VaultRows.cs`),
  and their tooltips say so.
- **The keys that copy** are the same in the window, quick search and the notification-area
  panel (`CopyKeys` in `QuickList.cs`): those above, and Enter for the password, Shift+Enter the
  username, Alt+Enter the one-time code, Ctrl+Enter the field a search found the login by and
  Ctrl+Shift+Enter the website, as the Mac's Return does; in the window, Enter's work in the
  list and the search. Text you select in a box copies as text; what Ctrl+F selects there, to
  type over, doesn't. The last copy asked for is what's on the clipboard, even if a password
  asked for before it takes longer to decrypt. The notice at the window's foot says each copy,
  the same one twice too, that one is still coming, or why nothing was copied: the login has no
  such value, or several are selected.
- **Searching**, as on the Mac (`AppModel.Searching.cs`): a search looks in All logins,
  wherever it's started, and clearing it (Escape) goes back there, to the login that was
  selected. Started in People or Groups, it finds those too, above the logins: people by name
  or by a whole word of their status ("removed"), groups by name; a click or Enter opens one
  on its own page. Another row picked in the pane while searching keeps the search, but for
  People and Groups, which end it. Recently deleted, the Archive and each folder archived
  under it search their own lists, whose logins All logins leaves out, the Archive with the
  logins of every folder under it; when nothing there matches, Search all logins looks for
  the same there.
- **Switching between places** in the pane, as on the Mac (`AppModel.Several.cs`): the login
  you have stays selected if the new list has it; otherwise the one you last had there comes
  back, or several, or none, and is scrolled into view. A list you haven't picked in shows
  its first login, which gives way on going on or back until you use it: click it or its
  page, or copy from it. What each place had is kept by ID while Keystead is locked, and
  forgotten on signing out or quitting.
- **Syncing** on its own, as the Mac does, as soon as something you can see changes (a
  login shared with you, someone's change to one), with a server on 0.31.0 or later: while
  unlocked, the PC waits on the server, one request at a time answered within a minute,
  away from the window, and syncs when it says something changed, and at least every 15
  minutes. If waiting fails, it tries again after 5 seconds, then 10, 20 and so on up to 5
  minutes, and syncs every 5 minutes meanwhile. With an older server, every 5 minutes, or
  every minute while the owner has invites out. Also when the window comes back to the
  front after a minute or more; Sync now and F5 sync at once. A sync asked for while one
  runs waits for it and then runs once.
- The folder on a login's page, with the folder's symbol before its name, is a button that goes
  there (`AppModel.ShowFolderOf`), as on the Mac: opened in the pane, the search cleared, the
  login still selected. While editing it only says which.
- **Back and forward**, as the Mac's View › Back and Forward (`AppModel.Visits`): ← and →
  beside the navigation pane's button in the title bar, Alt+Left and Alt+Right, a keyboard's Back and
  Forward keys or a mouse's side buttons, as File Explorer goes back, go through the
  logins shown, each in the place it was shown in: a click in the list, a related login
  followed or quick search. Logins deleted or no longer shared since are passed over;
  while a login is edited they wait. Locking forgets them. While setting up, the same go
  through its pages (`AppModel.Setup`): Back as the page's Back button does, and Forward to
  the page gone back from, or on to choosing how to unlock as the form's Continue does. A
  page that waits has Cancel instead, which gives something up, so they leave it alone.
- Tiles are drawn as on the Mac, so a login gets the same colour on both, in Windows'
  accent colours and Segoe Fluent Icons.
- **Adding and editing** work as on the Mac (`LoginEditor`, `AppModel.Editing`): Edit
  (Ctrl+E) beside the login's name turns its rows into fields where they stand, with Save
  (Ctrl+S, or Enter in a field) and Cancel (Escape) where the copy buttons were; + beside
  the search (Ctrl+N) adds a login the same way, at the top of the list, in the folder
  shown. Every field the Mac edits is there: the tile's colour, symbol, emoji or picture
  (the site's icon, a file, or one pasted), the website, how it signs in (the password,
  a code or link by email, or an account such as Google, with that mailbox's or
  account's login), the password with what it's called and Generate (its length and
  characters kept per PC in `generator.json`), the one-time code's secret, custom fields,
  the description, the notes, hidden until shown, and related logins. The list that
  chooses a related login, or the login of the mailbox or account it signs in with,
  searches as quick search does, the typed letters in bold, the best match first and
  chosen as it's typed, so Enter takes it; a related login chosen gets a row whose label
  is ready to type, and its page lists each with its tile, label and username. A click on
  one shows it in the list shown if it's there, else where it lives, as on the Mac: its
  folder, opened in the pane; No folder or Shared with me; the Archive for an archived one. Copying from a
  shown secret goes through the same clipboard as the copy buttons. Leaving a login with
  changes, or closing the window, asks whether to save them; locking drops them, as on
  the Mac. A server too old for a field says so on it instead of failing on Save.
- **A device added with the Recovery Kit** (with a 0.38.0 or later server): the kit's words
  alone add a device, with no other device asked, so whoever has them may have. A warning
  bar over every page says so on the account's other devices, with the device's name and
  when, until it's removed (Remove…) or the person says they added it (It was me), as the
  Mac says it. The account page's devices list says "with the Recovery Kit" beside it.
  Sign out… on this PC's row of the devices, where another device's row has Remove…, as on
  the Mac, asks as the Mac's Sign Out does (Enter cancels): this PC forgets the account and
  its keys, and the server forgets this PC.
  With a 0.39.0 server, a Windows notification says so too, also while Keystead is locked
  (`KitAlerts`): every minute the app asks with this PC's check token, which an unlocked
  sync keeps in the profile (at the first after each unlock, and hourly until the server
  takes it) and which opens nothing else. To show its notifications, the
  app names itself to Windows under the current user's classes (`AppUserModelId`), as apps
  not installed from a package do. `Keystead.exe --kitalerttest` (Debug) shows one.
- More (⋯) beside Edit, and the list's right-click menu, show a login's History…, move it
  to another folder, asking first when that changes who has it besides you; archive it,
  with why, or bring it back; and delete it (Delete), saying who loses it; Recently
  deleted keeps it for 30 days. Viewing shows the logins one goes with and the one it
  signs in through, a click away. Editing, as on the Mac, has Save and Cancel beside the name
  (under it in a narrow pane) and leaves out what the login hasn't got: + Description, + Notes
  and + Related login…, beside + Field, open each part below, ready to type
  (`LoginEditor.DescriptionOpen`, `NotesOpen`). The QR code button by the one-time code reads its
  secret from a screenshot or image of the site's QR code (opening in Pictures\Screenshots,
  where the Snipping Tool keeps them), in memory, through the core (`keystead_client::qr`,
  as Windows has no QR reader of its own); the link it holds is kept, settings and all.
- **History** (`MainWindow.History.cs`, `AppModel.History.cs`), as the Mac's History sheet:
  History… in More or the right-click menu (Ctrl+H) shows a login's versions on the left,
  newest first, with who saved each, when and what it changed (the server keeps the last
  10 earlier ones); on the right, every field of the one picked, in the order the login's
  page shows them and hidden as there, with what it changed marked "Changed" and scrolled
  to. Its secrets can be shown or copied, cleared after 30 seconds as the page's are, and
  are forgotten when another version is picked or the dialog closes. A version from before
  the login was shared with you can't be opened. Restore this version… asks, then saves it
  as a new version and closes; the login's page shows it, its secrets hidden again.
  Editors and managers only. `--check` restores a login's first version.
- **Sharing a login**, as the Mac's Share sheet (`MainWindow.Sharing.cs`,
  `AppModel.Sharing.cs`): Share beside Edit, and Share… in the list's right-click menu,
  share it with an approved person or a group, as Can view, Can edit or Can manage,
  without the rest of its folder. The dialog lists who has it directly and its groups;
  each row's role is a menu for the login's managers, to change it or remove them. Who
  made a login outside folders always manages it, so their row says "Made it". For
  everyone else the button is Access, showing the same lists. Several selected share
  together (see Several at once). `--check` shares a login with the
  guest it invites, then with a group they're in, changing the role and taking it away.
- **People and Groups**, as on the Mac (`AppModel.People.cs`, `MainWindow.People.cs`), under
  Team at the foot of the navigation pane, where People counts, for the owner, who's
  waiting for approval, as the Mac's sidebar does. People lists the team, with who's waiting for
  approval, recovering, changing their Recovery Kit or removed, and the invites nobody has
  used. The owner invites someone (a line to send them, copied out of clipboard history),
  revokes an invite, approves someone once the fingerprint they read out matches, helps
  someone who lost everything recover (a line, then their new device's fingerprint,
  checked every few seconds until it's ready), approves a changed Recovery Kit, and
  removes someone. Anyone sees how many passwords someone who lost access could see, with
  Keep all… and Show. Share a folder… shares one of yours with them. Groups lists the
  team's groups: the owner makes them (New group, with who's in it), and their managers
  add people, make managers, take people out, rename and delete them; anyone in one can
  leave it. `--check` makes and revokes an invite, makes a group and changes it, helps
  the guest recover and approves their new kit through the same calls, and removes them.
- **Import and export**, as the Mac's File menu has them (`AppModel.ImportExport.cs`,
  `MainWindow.ImportExport.cs`), on the account page. Import… reads a KeePass file (.kdbx)
  from KeePass or KeePassXC, or a Passbolt export, with its passphrase, in memory; shows
  how many logins go into which folders (new ones marked), which are already here and left
  out, and can put those in no folder into a folder of their own; then imports them, with
  how far it's got and Stop. Export… asks for a passphrase twice and where to save, then
  Windows Hello, and writes every login you can open to a KeePass file, folders as groups
  and one-time codes kept. `--check` exports, refuses a wrong passphrase, reads the file
  back and has the guest import it.
- **Folders**, as on the Mac (`AppModel.Folders.cs`, `MainWindow.Folders.cs`): New folder,
  the + by the Folders heading in the navigation pane (Ctrl+Shift+N), makes one only you can see
  until you share it. A folder's right-click menu has New folder inside… (named "Parent /
  Name", starting out shared like its parent unless that's unticked), Share… (Access… for
  someone who doesn't manage it), Rename… (the folders inside it you manage follow) and
  Delete folder… (its logins go to Recently deleted; a box deletes the folders inside it
  you manage too, and the dialog says what's forgotten from To change). Share… lists who's
  in it and its groups with their roles, which its managers change or take away; anyone
  can leave. Folders inside folders show as a tree (`AppModel.FolderTree.cs`), each inside
  the one it's in, with a chevron to open it, as Windows 11's navigation view has; a
  double-click opens and closes one too, and Right and Left the one selected. The rows below
  slide as they do there (`MainWindow.Folding.cs`), the folder's own fading in as they're
  uncovered, or out as they're covered. They start closed, and those you open stay
  open after locking and restarting, kept in `settings.json` by folder ID, never by name.
  Showing a folder, such as one just made inside another, opens those it's inside. A level
  that's no folder of its own, as older imports left above the folders they made, shows
  too, with New folder inside….
- **Several folders at once**, as on the Mac: Ctrl- or Shift-click folders in the
  navigation pane to select them together, as Mail's mailboxes; the list shows their
  logins together, under "2 folders", and right-clicking one of them offers Delete 2
  folders…, which asks once for all of them (their managers only). Any other row, or a
  level, goes alone.
- **Archiving a folder**, as on the Mac (`AppModel.FolderArchive.cs`): Archive folder… in a
  folder's right-click menu, for its managers, archives it as a whole, with its logins and
  the folders inside it, after saying what that takes and asking once for why. It then
  leaves Folders and shows under Archive, as Mail nests mailboxes, with the folders inside
  it (Archive's chevron hides them), and lists its logins, in grey; Archive itself lists
  only the logins archived on their own. Logins you can only view stay in use and keep the
  folder in Folders; those already archived on their own keep when and why. Unarchive
  folder in its menu brings it back with the logins archived with it. An empty folder
  can't be archived, only deleted. Which folders are archived comes from the core
  (`archived_folders`), from the logins themselves. Unlike the Mac, a folder's list
  doesn't keep logins archived one at a time folded at its end: they're in Archive.
- **Dragging to a folder**, as on the Mac (`MainWindow.Dragging.cs`): logins dragged from
  the list onto a folder in the navigation pane, or No folder, move there; a selected login
  brings the rest of the selection. The folder highlights while the drag is over it, and a
  closed one opens after a moment. When that changes who has them besides you, a drop asks
  first, as Move to folder… does. Logins you can't move don't drag, and folders you can
  only view, and levels, don't take them. The drag carries their IDs, never their names.
  A folder you manage drags onto another, or onto the Folders heading to go out to the top:
  it slides there at once, with a ring on its row until the server has it there too, and goes
  back, saying why, if it can't (`FolderMoving` in `AppModel.Folders.cs`).
  `--check` makes a folder, shares it, makes one inside it, renames both, changes a role,
  has the guest leave, and deletes both.
- **Several at once**, as on the Mac (`AppModel.Several.cs`, `MainWindow.Several.cs`):
  Ctrl- and Shift-clicks (and Ctrl+A) select several logins, a click below the last one
  selects none (in every list, as in File Explorer), and the pane beside the list
  says how many, with Share…, Move to folder…, Archive… (Unarchive when they're all
  archived), Icon (Use site icons, Paste image, Reset icons) and Delete…, one under
  another; the right-click menu has them too, and the Delete key deletes them. Each acts on
  those it can and says which stayed (ones you can only view, or that someone changed
  first). Share… lists the logins, saying why any stays; Move to folder… asks first when
  that changes who has them; deleting, sharing and moving show how far they've got, and
  icons change in the pane, with Stop. Recently deleted selects several too, to recover
  them or delete them for good. `--check` shares two logins at once, deletes and recovers
  two at once, and puts a picture on one that the other's site reuses.
- **To change** and **Password health**, as on the Mac (`AppModel.Health.cs`,
  `MainWindow.Health.cs`): always near the top of the navigation pane, each with how
  many logins need something done beside its name. To change lists the logins you can
  change whose password someone who lost access may still know (removed from the team, or
  from a login or folder), saying who and when, from the last sync. Password health lists
  those whose password is weak, reused or over a year old, saying which beside each name
  (more in its tooltip): the check runs in memory after unlocking and each reload, never
  kept. A login on either shows a warning bar on its page with what's wrong, each login
  sharing its password a link to it, and Change password (the editor, on the password),
  Keep it (off To change, password unchanged) or Ignore (on each of your devices, whatever
  the password is from then on). Ignored logins fold at the end of Password health
  (Ignored, opened by a click), and their page says so, with Stop ignoring. Old passwords
  need a 0.13.0 server and ignoring on each device a 0.24.0 one; with older ones the list
  and the page say so. `--check` lists a login on To change once its guest loses it and
  takes it off with Keep it, and has Password health find three logins sharing a password.
- **Recently deleted**, as on the Mac (`AppModel.Deleted.cs`, `MainWindow.Deleted.cs`):
  above Archive in the navigation pane, it lists the logins deleted in the last 30 days that
  you could edit, with who deleted each and when, fetched from the server when it's shown
  and after each sync while it is. It searches its own list (Ctrl+F there), and when nothing
  there matches, Search all logins looks for the same in All logins. Recover brings
  the selected login back for everyone who had it, as it was, and shows it in All logins
  (or the Archive); Delete… (also the Delete key) deletes it for good, and the bin beside
  the search, Delete all… (also in the right-click menu of Recently deleted in the
  navigation pane, and below its last login), deletes everything there, in a dialog with how
  far it's got and Stop. Both ask first, and Enter cancels. Several selected recover or
  delete together, from the right-click menu too.
  Needs a 0.9.0 server; with an older one, the list says so. `--check`
  recovers a deleted login, then deletes one for good and another as Delete all… does.
- **Finish** (`MainWindow.Polish.cs`), as Windows 11's own apps have it: each page starts
  with the keyboard where you'd type first (the welcome page's first choice, each form's
  first field, Unlock, and once unlocked the search box), and Enter presses each form's
  main button; on Recover, Show comes after the 24 words in the Tab order. Tab passes by
  the eye inside a password's box, as in Windows' own, so it goes from a password to its
  repeat; Alt+F8 shows the password, as at Windows' sign-in. Elsewhere Tab
  goes as the window is laid out: the title bar, the navigation pane top to bottom, the
  list, the login. Screen readers read each row of a list by its words ("Bank of Example,
  sam.rivera, Finance"; a hidden secret by its name alone, never its value) and each
  button by what it does. Dialogs ease in
  and give the keyboard back where it was when they close. A login's details ease in as
  it's picked, all following Windows' Animation effects setting. Copy buttons turn into a
  checkmark for a moment. An empty list says why, with a way on (Clear search, New login).
  The window opens where you left it, maximised or not, and unlocking brings you back to
  the folder and login you were on. Quick search and the panel show their keys as keycaps.
- **Quick search**, as on the Mac (`QuickSearchWindow`): Ctrl+Shift+Space (the account
  page's General section: Ctrl+Alt+K, Ctrl+Alt+Shift+K or off; it says so if another app
  has the shortcut) opens a search box over any app, a third of the way down the screen
  with the pointer. Before anything is typed, the logins you copied lately come first,
  under Recent, then the rest, so Enter copies the last one again. Type, pick with the
  arrows, and Enter copies the password (Shift+Enter the username, Alt+Enter the one-time
  code, Ctrl+Enter the field it came up by, Ctrl+Shift+Enter the website, as the Mac's
  ⇧⌘Return copies the URL) and closes it, giving the keyboard back to the
  app you were in. It searches as the Mac's does (`FuzzyMatch.cs`, ported from the Mac's):
  every word as typed first, then letters spread out ("gacc" finds Google account), then a
  word running on from one place into another ("payoneer007" finds payo-007 at
  login.payoneer.com), the letters typed in bold. The main window's search finds logins
  the same way, in the place shown, the best first while something's typed. Locked, Enter
  unlocks with Windows Hello. The shortcut is `RegisterHotKey`'s, which needs no other
  permission.
- **The notification area** (`Tray`, `PanelWindow`, `NotificationArea`), as the Mac's menu
  bar icon: Keystead's icon by the clock opens a panel to search and copy without the
  window, headed by you and your server. Windows 11 keeps a new icon in the overflow (the
  ^ by the clock) until it's dragged out, or turned on in Settings › Personalization ›
  Taskbar › Other system tray icons; the panel opens beside it either way. The arrows or the pointer pick a login, which
  shows buttons to copy its username, password, one-time code and the field it came up
  by; a click copies its password, and a right-click has every copy, every field and Open
  in Keystead. Each copy closes it; opened again, the row of what was just copied says so,
  with the seconds until the clipboard clears. Locked, it unlocks with Windows Hello. Its
  foot opens the window, syncs, locks, opens the account page and quits. The icon's
  right-click menu (Windows' own) has Open, Quick search, Lock and Quit. Closing the window
  keeps Keystead running by the clock, as the Mac app keeps running with its window closed
  (the first time, a notification says so), unless the General section turns that off;
  starting Keystead again shows the window instead of a second copy (`SingleInstance`).
- **Your picture**, as on the Mac (`AppModel.Pictures.cs`, `MainWindow.Pictures.cs`,
  `PersonCircle.cs`): the account page opens with you, as Windows Settings' Accounts page
  does: your picture, name, role and server. Change picture takes a file (Browse files…), a
  picture you copied (Paste a picture), or your Windows account picture (where Windows keeps
  it, if Keystead can read it); a picture dropped on yours works too, and Remove picture
  brings back your initials. The core draws it 128 pixels square from its middle,
  keeping nothing else of the original, and signs it with your keys; everyone in the team
  sees it beside your name, in People, groups, sharing and the notification icon's panel,
  once their Keystead has checked it against your approved keys. The lock screen is laid
  out as Windows' sign-in screen: your picture (your initials), name and "Keystead is
  locked · your server", read from the profile, which keeps them unencrypted, then Unlock
  with Windows Hello, with its face, as the Mac's says Unlock with Touch ID. Windows Hello
  waits for it, a click or Enter, rather than asking as soon as the window opens. Needs a
  0.28.0 server; with an older one, the section says so. `--check` sets the owner's
  picture, has the guest see it after a sync, and removes it.
- **Auto-lock**, as on the Mac (`AutoLock`): Keystead locks after 5 minutes without a
  click, key press or scroll in its windows, whatever you do in other apps (the account
  page's Security section: 1 minute to 4 hours, or only when Windows locks, kept in `settings.json` beside the
  account's files), and at once when Windows locks, the PC sleeps, its display turns off,
  another user is switched to, or a remote session is left. Locking clears the clipboard
  if it still holds a password Keystead copied. Input after the time was up locks rather
  than reaching the window, and stepping away while Windows Hello asks locks as soon as
  unlocking finishes.
- **Unlocking with a Keystead password** (0.44.0 and later), as the Mac's Settings ›
  Security › Use a Keystead Password: for Remote Desktop, where Windows Hello can't be
  used, and PCs without Windows Hello (`AppModel.Password.cs`). Every page that sets up a
  PC (Set up, Join, Add this PC, Recover and Recover with help) continues to Choose how to
  unlock Keystead: Windows Hello, or Windows Hello or a Keystead password; where Windows
  Hello isn't set up, or can't be used, the password alone. What that page needs to know
  (Windows Hello, the TPM, whether the team takes PCs without one) is looked up as the form
  opens and while its Recovery Kit is checked, and Continue shows a ring until the page
  comes. The account secret is then also
  wrapped (or only, without Windows Hello) for an RSA key in the TPM made with the
  password as its usage authorisation (`TpmPasswordKey`, Windows' Platform Crypto
  Provider): the TPM checks the password and its dictionary-attack protection stops
  guessing; nothing made from the password is stored (docs/format.md). The lock screen,
  quick search and the panel ask for it, with Use Windows Hello where that unlocks too;
  exporting, the Recovery Kit, sending your account to a new device and letting the owner
  keep your key ask in a dialog, as the Mac's does. A wrong one clears the field and says
  so; from the fifth in a row, each try waits longer (30 seconds, doubling, up to 15
  minutes), since the TPM counts wrong passwords for the Windows Hello PIN too. The account
  page's Security section sets it (at least 8 characters, asking first as the PC unlocks
  now), changes it (a new key, the old one deleted once the new one is saved), goes back
  to Windows Hello only, or, on a PC set up without it, adds Windows Hello. Changing the
  Recovery Kit asks for the password, then Windows Hello, as its new secret is wrapped for
  each. Forgot it? Windows Hello still unlocks, and the Recovery Kit brings the account
  back. `--check` makes such a key, has a wrong password refused and opens the vault with
  the right one.
- **PCs without a TPM** (0.55.0 and later). Choose how to unlock looks for the TPM first
  (`TpmStatus`: Windows' TPM service, then whether it keeps keys in it) and says whether
  there's none, it's a TPM 1.2, or Windows can't use it now, with how to turn one on and
  Check again. If the team takes such PCs (`software_devices` in `/v1/health`, the owner's
  setting on the account page under Devices; a new team always does, and an owner can always
  recover on one), the PC can go on with a Keystead password alone: at least 15 characters
  and hard to guess, or five random words from Suggest a password. The sign-in key is then an
  Ed25519 one kept in the Rust core (`SoftwareSignInKey`), sealed with the account secret for
  that password in `device.json`'s `software_keys` (docs/format.md, Keys without a security
  chip). Windows Hello isn't offered there. Such devices say No TPM in the device list, and
  the owner sees under People who has one. An older server says to update it.
- **Updates**, as on the Mac (`Updates`): 10 seconds after opening, then whenever a day has
  passed (asked hourly, and when you come back to the window), the app asks GitHub for this
  repository's latest release, sending only its name and version as the user agent
  (`Keystead-Windows/0.52.0`): its feed for this PC's processor,
  `updates-windows-x64.json` or `-arm64.json`, which the core takes only if it's signed with
  the release key (`keystead-client`'s `updates.rs`; see Signing updates in the repository's
  README). Then an InfoBar over the window's pages says so on one line, as the Mac's notice
  does, and the tray panel too, with Install and restart; a closed notice stays closed until a
  newer version. The account page's Updates section shows the version, the last check and
  What's new (the release's page), checks now, and turns checking on its own off. The welcome
  and lock screens, which can't reach it, say the same on a line at their foot, with Check for
  updates, then Install and restart, as the Mac's menu has it locked or not. Install and
  restart downloads the installer, for a Keystead installed with it (its folder is the one its
  entry in Settings › Apps names), or the portable zip, showing how far it's got with Stop;
  the core keeps it only if its length and SHA-256 are the signed feed's, and the app only if
  the file says it's that version. Then Keystead quits as its Quit does, asking about anything
  being edited, and as it quits runs the new installer without its pages (`/relaunch=yes`,
  which opens Keystead again once it's done), or puts the portable zip's Keystead.exe in its
  own place (the old one, renamed, is deleted by the new one, started with
  `--after-update <id>` to wait for it to quit) and starts it. Cancelled at that question, it
  installs when Keystead next quits; not as Windows shuts down. What it found and when stay
  in `updates.json` beside the account's files, nothing secret, and stay when Keystead is
  removed from the PC. Debug builds take `--updatetest <base> <key> [--install]`: a test
  server's feed and files, checked with a test key, as the core's debug builds allow; sign
  the feed with `cargo run -p keystead-client --example sign_update_feed -- --test-key …`.

Recovering works as on the Mac:

- **The Recovery Kit** is the account secret as 24 words, with the server and the owner's
  fingerprint. It shows after setting up a new server, since the owner's account then
  exists only on that PC, and after recovering with help, since the old kit stops
  working; and on the account page, after Windows Hello or the Keystead password. Its
  words stay hidden until
  shown, copy the way passwords do, and print through Windows' print dialog, where
  Microsoft Print to PDF saves it, on the same page the Mac app prints. Nothing keeps
  them, and they close when Keystead locks.
- **Changing the Recovery Kit** (0.40.0 servers and later), as on the Mac: Change… on the
  account page asks first, then Windows Hello (and the Keystead password, if it unlocks),
  and shows the new kit. The new secret is wrapped for Windows Hello beside the account's
  in `device.json` (`new_account_secret`, and `new_password_secret` for the password), with
  the same signature, before the server hears of it; unlocking opens both. Bars over
  every page say what's next, that a change was started elsewhere (to cancel it), that it's
  done or ended without being done, that the owner changed theirs, and which invites that
  stopped. Signing out of the PC that started a change, or removing it from another device,
  says first that this cancels the change. If the server's answer to starting one never
  comes, the PC keeps the new kit until a sync says whether it started, and starts no other
  meanwhile. The new kit carries its own keys' fingerprint.
- **Recover your account** on the welcome page takes the kit's words in 24 numbered
  boxes laid out like the kit, as on the Mac, hidden as passwords are until shown. Continue
  checks the kit with the server before asking how to unlock, so an old kit, or a new one
  whose change isn't done, says so there; the
  account page then lists your devices, to remove the one you lost.
- **Recovering with the owner's help**, for someone who lost every device and the kit:
  the owner's line, new keys whose fingerprint is read to the owner, a wait for their
  approval, then Windows Hello. An approval that couldn't be finished stays to try again.
- The account page lets someone who isn't the owner have the owner keep their key
  (escrow), after Windows Hello, and cancel a recovery started for them that they didn't
  ask for. Starting and approving someone else's recovery needs the owner's People page,
  which the Windows app doesn't have yet: the Mac app or the CLI does it.

Moving your account to another device works as on the Mac, without the Recovery Kit:

- **Add this PC** on the welcome page takes the line another device shows (a PC's Add a
  device, a Mac's People › You › Add a Device, or `keystead add-device` on the command
  line), shows a code to type there (Copy puts it on the clipboard as it is: it isn't
  secret), and waits up to ten minutes for the account, sealed for this PC. Then Windows
  Hello asks twice, as for joining.
- **Add a device** on the account page shows a line to paste on the new device and, once
  it has joined, asks for the code it shows. A wrong code changes nothing; the right one,
  after Windows Hello, sends the account to that device only. The line copies to this PC
  only, as secrets do, and stops working if you cancel. The list of devices follows once
  the new one has added itself, after its own prompts.
- **Rename…** beside each device on the account page names it as it shows in Keystead
  on all your devices, this PC too; Windows' own name for the PC stays. Needs a 0.46.0
  server; an older one says to update it. Names are kept and shown without characters
  that could make one device look like another, as on the Mac.

As on the Mac, the app holds no client logic of its own. It supplies the account secret and
the device's sign-in key:

- **The account secret** is wrapped with a key from Windows Hello's signature over a random
  challenge, which Windows Hello gives only after the person's PIN, face or fingerprint
  (`windows-hello-hkdf-sha256-xchacha20poly1305` in docs/format.md; `prototypes/windows-hello`
  checked the signature is the same every time). Resetting Windows Hello's PIN deletes its
  key, and the PC is added to the account again.
- **The sign-in key**, `TpmSigner`, is an ECDSA P-256 key in the TPM, through Windows'
  Platform Crypto Provider, which can't be exported. The server takes it as it takes the
  Mac's Secure Enclave key. On a PC without a TPM it's a `SoftwareSignInKey` instead (see PCs
  without a TPM above).

Everything else stays in `%LOCALAPPDATA%\Keystead`: the core's `profile.json` and the app's
`device.json` (`DeviceStore`). Debug builds are "Keystead Dev", with their own folder
(`%LOCALAPPDATA%\Keystead Dev`), TPM key and Windows Hello key (`AppIdentity`), as the
Mac's Debug app has its own app id: a Debug build never touches a Release build's account.

## Installing

Each release on GitHub has the app for x64 PCs and for PCs with an ARM processor, such as a
Snapdragon (Settings › System › About says which a PC has), two ways:

- **Installed** (0.50.0 and later): `Keystead-<version>-windows-x64-setup.exe`, or
  `-arm64-setup.exe`, installs Keystead for you alone, without an administrator, to
  `%LOCALAPPDATA%\Programs\Keystead`, with a shortcut in the Start menu and an entry in
  Settings › Apps to uninstall it (`installer\Keystead.iss`). To update, open the next
  version's setup: it closes Keystead first if it's running.
- **Portable**: `Keystead-<version>-windows-x64.zip`, or `-arm64.zip`, holds one file,
  `Keystead.exe`. Drag it out of the zip to a folder of its own, open it there, and pin it to
  Start or the taskbar if you like. To update, replace the exe with the new version's.

Either way .NET is inside, so nothing else needs installing, and when a newer version is out,
Keystead says so (in versions after 0.36.0).
It needs Windows 10 version 2004 or later, or Windows 11, with
Windows Hello (a PIN is enough) and a TPM 2.0, which every Windows 11 PC has; without a TPM,
see PCs without a TPM above.

It isn't signed yet, so the first time each version's setup or portable exe opens, Windows
says it protected your PC: choose **More info**, then **Run anyway**. The portable exe's first
start also takes a moment longer, while it unpacks its libraries to `%TEMP%\.net\Keystead`;
the installed app is a folder that needs no unpacking. Your account isn't in either: it stays
in `%LOCALAPPDATA%\Keystead`, so updating, uninstalling, moving the exe or going from one to
the other keeps it. The two are the same app, so only one runs at a time.

## Building

On a Windows 10 or 11 PC, ARM64 or x64, with:

- [Rust](https://rustup.rs) and the Visual Studio 2022 Build Tools with the C++ workload
  (ARM64 tools too on an ARM PC), and on ARM64 their "C++ Clang tools for Windows"
  component: `ring`, which TLS uses, builds with Clang there;
- the .NET 10 SDK (`winget install Microsoft.DotNet.SDK.10`);
- the C# bindings generator at the version matching the workspace's UniFFI (0.32.2):

  ```powershell
  cargo install uniffi-bindgen-cs --git https://github.com/NordSecurity/uniffi-bindgen-cs --tag "v0.12.1+v0.32.2" --locked
  ```

Then, in the repository:

```powershell
powershell -ExecutionPolicy Bypass -File apps\windows\scripts\build-core.ps1
dotnet build apps\windows\Keystead\Keystead.csproj
```

`build-core.ps1` builds `keystead_ffi.dll` and writes the bindings to
`Keystead\Generated` (not committed, as on the Mac); run it again whenever the core changes.
`-Configuration Release` builds the core optimized, for `dotnet build -c Release`.
`-ExecutionPolicy Bypass` lets Windows run the script this once, without changing its setting.

The generated bindings need `AllowUnsafeBlocks`, as UniFFI's scaffolding needs `unsafe` in
`keystead-ffi`; the app's own code doesn't use it.

`global.json`, at the top of the repository, picks the newest .NET 10 SDK installed, even
where a newer .NET is too. The app's version is the workspace's, read from the root
`Cargo.toml`, so a release changes it with everything else.

### Packaging

```powershell
powershell -ExecutionPolicy Bypass -File apps\windows\scripts\package.ps1
```

makes the zip and the installer a release has, for the PC's kind of processor, in
`apps\windows\build\publish`: it builds the core optimized, publishes `Keystead.exe` on its
own with .NET inside it (self-contained and single-file, as `Keystead.csproj` explains),
checks that `Keystead.exe --version` loads the core and reports the workspace's version, then
zips it with its SHA-256 checksum; then publishes it again as a folder, checks that the same
way, and makes the installer from it with Inno Setup 6 (`winget install JRSoftware.InnoSetup`,
or `-Iscc <path to ISCC.exe>`), with its checksum. The
[Windows workflow](../../.github/workflows/windows.yml) runs it on an x64 and an ARM64 runner
for every pull request and release. `Keystead.exe
--version` prints the app's version, the core's and the processor it runs as.

The icons, `Keystead\Assets\Keystead.ico` and `Keystead-Dev.ico` (with the Mac's Dev
badge, for Debug builds), are made from the Mac app's by `scripts/make-icons.sh`, on a Mac
with ImageMagick; run it again if the Mac icon changes.

## Checking it without the window

With a server that's just been set up, such as one started on another port for the check:

```powershell
$out = "$env:TEMP\keystead-check.txt"
Start-Process apps\windows\Keystead\bin\Debug\net10.0-windows10.0.19041.0\Keystead.exe `
  -ArgumentList '--check', 'http://127.0.0.1:18090', '<setup code>' `
  -Wait -RedirectStandardOutput $out
Get-Content $out
```

It wraps an account secret as Windows Hello's signature does (with a stand-in, as Windows
Hello itself would ask), makes a sign-in key in the TPM, claims the server, adds a login,
opens the vault again with the same key, syncs and reads the login back; then makes an
invite, reads it back from the line the owner sends, as the join page does, joins with it
with a second TPM key, and checks the owner's sync approves the new person on its own;
then recovers the owner's account on a third key from its Recovery Kit's words; adds a
fourth device to it with a line and the code that device shows, after checking a wrong
code is refused; recovers the new person's account with the owner's help (claim,
approval by fingerprint, finishing); and changes that account's Recovery Kit (asked from
its device, approved by the owner, finished by a sync). In between, it adds, edits, moves, archives and
deletes logins through the calls the window makes, restores one's first version from its
history, checks their passwords as Password health does, recovers one from Recently
deleted and deletes two there for good, and lists the shared login on To change once its
guest loses it. It prints each step and `PASSED`, or
`FAILED` and why (exit code 1). It keeps nothing: its keys have their own names, and it
deletes them, the profiles and their folder afterwards. The server stays claimed, so use a
throwaway one.

`--snapshot <file.png> [page] [options]` draws the window to a picture and quits: the page
it would open on, or `welcome`, `jointeam`, `newserver`, `recover`, `recoverwithhelp`,
`waitingforowner`, `addthispc`, `addingthispc`, `locked`, `working` or, in Debug builds,
`unlocked`, which shows made-up logins. The options set it up: `dark` or `light`,
`narrow`, `collapsed`, `account`, `member` (the account page as someone who isn't the
owner), `recovering`, `section=<name>`, `search=<text>`, `select=<login>`,
`follow=<login>` (a related login of the selected one followed; with `back`, Back to it
again, or `mouseback` and `mouseforward`, the mouse's side buttons), `reveal` (shows
the selected login's secrets, made up too), `kit` and `aftersetup` (the Recovery Kit, of an
all-zero secret), `words` (the kit's words shown), `typed` (a made-up kit's words pasted on
the recover page), `approved` (waiting for the owner, approved), `printpage` (the printed
kit, on US Letter), `adddevice` with `joined` (the Add a device dialog, waiting or with
the new device joined), `kitdevice` (a device added with the Recovery Kit, today at 14:02),
`kitchangehere`, `kitchangeelsewhere`, `ownerkitchange`, `kitchangeended`, `kitchangelapsed`, `kitchanged` and
`ownerchanged` (changing the Recovery Kit: waiting on this PC or another, the owner's, ended
without being done, done, and the owner's change heard), `end` (the account page scrolled to its foot), and
`update=<state>` (what a check for updates found: `available`, `downloading`, `uptodate`, `failed`,
`checking` or `unchecked`, without asking GitHub; on `welcome` and `locked` too). Editing has its own: `edit` (the
selected login), `newlogin`, `duplicate` (a copy of the selected login), `filled` (a new login typed in), `changed`, `signin=<how>`
(such as `google`), `showpassword`, `shownotes`, `related`, `addrelated=<typed>` (Add
related login's list open, searched; with `chosen`, the best match chosen and its row's
label ready to type), `editend` (scrolled to the
foot), `dragfield` (three custom fields more, one lifted by its handle), `changepassword` (as the warning bar's Change password opens it), `tilepicker`, `generatemenu`, `passwordname`, `signinlist`, `moremenu`, `loginmenu` (the selected login's right-click menu), and
`ask=<delete, archive, move, share or leave>` (the dialog that asks first; `rolemenu` with
`share` opens the first role's menu). `history` opens the selected login's History, with
`pick=<version>`, `historyreveal` (its secrets shown) or `ask=restore`. Recently deleted
(`section=Recently deleted`) has
`ask=purge`, `ask=purgeall` and `purging` (Delete all… part way). Folders have `newfolder`,
`newfolderin=<folder>`, `renamefolder=<folder>`, `deletefolder=<folder>`,
`sharefolder=<folder>` and `foldermenu=<folder>`. Import and export have `export`,
`exported`, `import` (asking for the passphrase), `importwrong`, `importpreview`,
`importunfiled` and `imported`, with a made-up file that opens with "correct horse battery
staple". People (`section=People`) has `person=<name>`, then `invite`, `invited`, `approve`,
`help`, `helpline` or `personmenu`; Groups (`section=Groups`) has `group=<name>`, then
`newgroup` or `groupmenu`. The demo's people read out "1234-5678". `quicksearch` or
`panel` draws quick search or the notification icon's panel instead of the window, with
`query=<text>` typed and `copied=<login>` copied first; with `locked`, as they are locked.
`nested` adds folders inside folders, `expand=<folder>` opens one and `dropon=<folder>` (or
`none`, or `heading` for the Folders heading) shows a drag over one, and `dragging=<folder>`
with it the card of the one dragged;
`movefolder=<folder>|<parent>` drops a folder into another (nothing after the bar: out to
the top), asking first if anyone else can open it; `archivefolder=<folder>` archives one first, and
`askarchive=<folder>` asks to; `folders=<name>,<name>` selects several together. `picture`
sets a made-up picture of yours (with `locked`, the lock screen shows it), `lockedme`
shows the lock screen with your initials, and `picturemenu` opens Change picture's menu.
`unlock=password` unlocks with a Keystead password beside Windows Hello, and
`unlock=passwordonly` with it alone, on the lock screen, quick search, the panel and the
account page's Security section, with `wrongpassword` (a wrong one typed) and
`askpassword` (its dialog); `setpassword` opens Use a Keystead password's dialog, and `signout` Sign out's. The page
`chooseunlock` is Choose how to unlock Keystead, with `choosepassword` choosing the
password.
`message=<text>` shows a message in the InfoBar at the window's foot, and `notice=<text>`
what was just done, floating over it. Snapshots draw without motion, unless `motion=<ms>` keeps it on and draws that long
after the page shows, or after `then=<page>` follows it, to see it part way. `several=<login>,<login>,…`
selects several (in Recently deleted too), with `ask=deleteseveral`, `ask=archiveseveral`,
`severalmenu`, `iconmenu`, `sharing`, `icons` (their icons changing part way) or `job` (a
job's dialog part way). Password health
(`section=Password health`) has `ignoredopen` (Ignored opened), `checking` (its first check
still running) and `oldserver` (a server before 0.13.0 and 0.24.0). It draws what's inside
the window, on the colour Windows puts behind it, with a pop-up or menu that's open drawn
where it shows, and the title bar's buttons and name; Windows' minimize, maximize and
close, and Mica, need a screen capture.

`Keystead.exe --demo --shufflefolders <seed>` (Debug builds, on the PC's desktop) opens,
closes and moves folders and locks and unlocks at random for 40 seconds, and prints any row of
the navigation pane that shows another folder than it should, has its icon at another
depth's indent or is left out of place by the motion, as the Mac's `-shuffleFolders` does.

`Keystead.exe --editcheck` (Debug builds) goes through To change and Password health
(Keep it, Ignore, Stop ignoring, and Change password taking a login off), then adds,
edits (reading a one-time code from a picture of a QR code that macOS drew among it),
moves, archives and deletes the
made-up logins as clicks in the window would, through its model, including the question
about unsaved changes, then recovers one in Recently deleted and deletes the rest for good,
restores an earlier version from a login's history, changes several logins at once,
makes, shares, renames and deletes folders, exports and imports, and goes through People
and Groups,
and prints each step: `ok`, or `FAILED` (exit code 1).

`Keystead.exe --demo` (Debug builds) opens the window on those made-up logins, without a
server or Windows Hello, with a made-up newer version found, to try it by hand. Copying from it puts its made-up passwords on
the clipboard. What's added or changed there stays until the window closes. It has the notification icon and quick search too,
with its window's settings, so try them there. `--demo nested` has folders inside folders;
`--demo slow` too, moving them as slowly as with a distant server, and `--demo failing`, where
the move then fails. `--demo
--autolocktest` writes the time since the window was last used to stderr every second and
locks after 5 seconds of it, as the Mac's `-autoLockTest` does. `--nohello` runs the app as
on a PC without Windows Hello, so setting up with a throwaway server offers the Keystead
password alone, and nothing shows Windows Hello's prompts. `--notpm` runs it as on a PC
without a TPM (`--notpm tooold` with a TPM 1.2, `--notpm notready` with one Windows can't
use). `--notpmcheck <server> <setup code>` goes through setting up, unlocking, changing the
password and the Recovery Kit, joining, signing out and recovering as on such PCs, and prints
each step: start its throwaway server with `KEYSTEAD_OWNER_CHANGE_WAIT=4`, so the kit's
change is done in seconds. `--passwordtest` makes a
Keystead password's TPM key, signs with the right password and a wrong one, and deletes it.

To see how the window copes with a big team, as the Mac's `-demo big -measure` does,
`--demo big` adds 5,000 logins (a tenth on To change, a tenth on Password health), and
`--demo big --measure` prints how long the list's search takes per keystroke (its own work,
and until the window has drawn the list, with how many rows it made), quick search per
keystroke, a click that picks or follows a login or picks a place, each step of opening the
window and the memory used, then quits; `--demo --measure` does it with the demo's 15.
Build optimized, in folders of its own, for numbers that mean something:

```powershell
dotnet build apps\windows\Keystead\Keystead.csproj -c Debug -p:Optimize=true -p:OutputPath=bin\Measure\ -p:IntermediateOutputPath=obj\Measure\
Start-Process apps\windows\Keystead\bin\Measure\Keystead.exe '--demo', 'big', '--measure' -Wait -RedirectStandardOutput measure.txt
```

It needs the PC's desktop, as snapshots do. `--demo --importtest` imports the demo's
made-up file from the account page, a third of a second a login, and prints how long the
window took to answer meanwhile, asked from another thread: the core's vault is one lock,
which an import holds throughout (the demo's holds one too), so anything the window asks it
directly waits until the import is done; reading whether the server keeps pictures that way
once froze the account page for a whole import. `--synctest <server> <setup code>`, with a
throwaway server, claims it as Alice and has Bob join, in code as `--check` does, opens the
window as Bob, and prints how long a login Alice shares with him takes to show in his list,
and to leave it when she takes it back, with nobody pressing Sync; it deletes its keys and
profiles at the end. The Rust core's side, opening and listing a
vault with that many logins, is `cargo run --release -p keystead-client --example vault_bench -- 5000`.

From a Mac, the throwaway server can stay on the Mac's localhost: `ssh -R
18090:127.0.0.1:18090 <user>@<pc>` makes it `127.0.0.1:18090` on the PC for that
connection. Windows Hello's prompts and the window need the PC's desktop, not an SSH
session; the check works over SSH, as it never asks.
