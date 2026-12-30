# Changes

What each release changes, newest first. The release workflow puts a version's section at the top of its GitHub release, above the install notes. GitHub shows line breaks there as they are, so each paragraph and item is one line. Releases before 0.16.0 have their notes on the [releases page](https://github.com/elquimista/keystead/releases).

## 0.62.0

New keyboard shortcuts in the Windows app. The server and the Mac app work as in 0.61.1, so updating them is optional.

**Windows app**

- Ctrl+D duplicates the selected login, as ⌘D does on a Mac. The right-click and More menus show it.
- Ctrl+1 to Ctrl+8 go to the pages in the navigation pane, from All logins to Groups, as ⌘1 to ⌘8 do on a Mac. Point at a page to see its shortcut. While you're editing a login with unsaved changes, it asks first, as a click on the page does.

## 0.61.1

Fixes for Macs that unlock with a Keystead password. The server and the Windows app work as in 0.61.0, so updating them is optional.

**Mac app**

- Keystead no longer locks itself after the server restarts, or a day after it last signed in. It signs in again on its own while it's unlocked. Macs that unlock with Touch ID or the Mac password still lock then, rather than macOS asking out of nowhere.
- A wrong Keystead password shakes the field, even when macOS fails with an error of its own, such as "LAContext.externalizedContext failed". If macOS can't check any password, a message says so.
- Choosing a Keystead password longer than macOS accepts, 128 characters, says so. Before, it showed "User interaction required".

## 0.61.0

A folder you move by dragging goes to its new place at once and shows that it's on its way, and when the server can't be reached, the apps say why in plain words. The server works as in 0.60.0, so updating it is optional.

**Mac and Windows apps**

- A folder dragged into another, or out to the top, moves there as soon as you let go, with a spinner beside it until the server has moved it too. Before, nothing showed that the move was under way. If it can't be moved, or you cancel, it goes back, and a note says why if something went wrong.
- Moving a folder takes less time: about a quarter less for one folder, and 30% less for one with three folders inside.
- The folder you drag is shown on a card with its icon and name, and the highlight no longer goes out between one row and the next.
- When there's no answer from the server, the message says what happened: the connection was lost, you may be offline, the server may not be running, it didn't answer in time, or what's wrong with its certificate. Before, it showed the server's full address and technical details. The `keystead` command says the same.

**Mac app**

- Folders you had open stay open after you rename or move them and open Keystead again.

**Windows app**

- While you drag a folder or a login, the sidebar scrolls when you come near its top or bottom.

## 0.60.0

The Windows app's copy shortcuts work the same everywhere, going between folders keeps your selected login, and folders and custom fields now move smoothly. Neither app says "Copied" any more when there was nothing to copy. The server works as in 0.59.0, so updating it is optional.

**Mac and Windows apps**

- Copying from a login that has no password, or from an empty custom field, used to empty the clipboard and say it was copied. The app now says there's nothing to copy. Quick search and the menu bar or notification area panel stay open when that happens, and close once something is copied.

**Windows app**

- The copy shortcuts are the same in the main window, quick search and the notification area panel: Ctrl+C or Enter copies the password, Ctrl+B or Shift+Enter the username, Ctrl+T or Alt+Enter the one-time code, Ctrl+Shift+U or Ctrl+Shift+Enter the website, and Ctrl+Enter the field a search found the login by. Quick search and the panel used to ignore the Ctrl ones, and Shift+Enter in the main list copied the password.
- Ctrl+C right after Ctrl+F copies the login's password, not the words in the search box, and Ctrl+L locks from the panel too.
- Going to another folder and back keeps the login you had selected. Before, each folder's first login took its place.
- Pressing Escape in a list no longer selects its first row. In the auto-lock setting, that used to choose the shortest time.
- Folders in the sidebar slide open and closed. If "Animation effects" is off in Windows' settings, they open at once.
- While you edit a login, a custom field dragged by its handle lifts up and follows the pointer, and the others slide out of its way. Escape puts it back. The handle now lines up with the labels above it.
- Tab goes to a hidden password, one-time code or custom field before its eye button. Before, typing a value with a space in it straight after Tab could show the value on screen.
- The boxes for hidden values have names that screen readers can read out.
- The list of folders you choose from when moving a login is spaced like the sidebar.

## 0.59.0

Search finds logins from every page, People and Groups included, and the Mac's Archive can be searched. The Windows app's login page is laid out like the Mac's, and editing a login takes less room in both apps. The server works as in 0.58.0, so updating it is optional.

**Mac and Windows apps**

- A search started in People or Groups now finds logins too, with the people and groups that match above them. Choosing a person or group opens it on its own page. Escape takes you back to where you started.
- Searching the Archive also finds the logins in the folders archived under it.
- When nothing matches in Recently Deleted or the Archive, Search All Logins looks for the same words in all your logins.
- Editing a login no longer shows empty boxes for a description, notes or related logins it hasn't got. Buttons beside + Field add them, ready to type in.

**Mac app**

- The Archive, and each folder archived under it, now search their own logins. Before, a search there went to All Logins, which leaves archived logins out, so it never found one.
- How many logins a list has shows under its title, or how many a search found.
- In the narrowest window, Cancel is no longer cut off while you edit a login.

**Windows app**

- A login's page has its labels at the left and its values at the right, in the middle of the pane, so a custom field's long name is no longer cut off. Recently deleted, People and Groups are laid out the same way.
- While you edit a login, Save and Cancel are beside its name, or under it in a narrow window, and Edit no longer moves the page.
- A search started in a folder now looks in all your logins, and Escape goes back to the folder, as on the Mac.
- Ctrl+F works in People and Groups.
- When you searched for a related login, or for the login one signs in with, Enter or Choose could take the first login found instead of the one highlighted. It now takes the highlighted one.

## 0.58.0

Folders are quicker to get around: double-click one to open or close it, and click the folder on a login's page to go there. The Windows app's sidebar now has the same rows as the Mac's, in the same order. The server works as in 0.57.0, so updating it is optional.

**Mac and Windows apps**

- Double-click a folder in the sidebar that has others inside it to open or close it, as its arrow does. Archive does the same when it holds archived folders. On the Mac, hold Option to open or close the folders inside it too.
- A login's page shows its folder with a folder icon, and a click there goes to that folder, with the login still selected. If you were searching, the search ends, so the whole folder is listed. While you edit a login, it only says which folder it's in.

**Windows app**

- The sidebar's rows are in the Mac app's order: Recently deleted and Archive are now above your folders, with Password health below them.
- Shared with me, Archive and No folder always show, even when they're empty, so the other rows no longer move as your logins change. An empty one says what goes there.

## 0.57.0

Connecting no longer waits on a server address that doesn't answer, setting up a Windows PC shows it's working until the next page comes, and lists let go of what's selected with a click below them. The server works as in 0.56.0, so updating it is optional.

**Mac and Windows apps**

- When a server has several addresses and one doesn't answer, as IPv6 ones don't on some networks, every new connection could wait 5 seconds or more for it. The addresses are now tried side by side and the first to answer is used. The command line does the same.
- A click in the empty space below a list's last row deselects, in the lists of logins, Recently Deleted, People and Groups. If you're editing a login with unsaved changes, Keystead asks first.
- Right-click Recently Deleted in the sidebar, or the empty space below its list, for Delete All…. It shows what would go, then asks.

**Mac app**

- A login's notes are above its related logins, on its page and while editing.

**Windows app**

- Recovering an account could sit with nothing happening after its spinner had stopped, for as long as the check of the Recovery Kit itself took, on a PC without a TPM. The next page now comes as soon as the kit is checked, and every setup page shows a spinner until then.
- The list no longer selects its first login after a sync if you had deselected on purpose.
- With several deleted logins selected, Recover in the right-click menu did nothing. It now recovers them all.
- While editing a login, its notes are above its related logins, as on its page.

## 0.56.0

A Recovery Kit that doesn't work now says why, an owner can no longer be locked out by an unfinished change of theirs, and both apps get a round of fixes. Update the server and the apps in any order: each works with the other's older versions. The exact reasons, and the change that lapses, need the server updated.

**Mac and Windows apps**

- Recovering with a Recovery Kit that doesn't work says so before you choose how to unlock, and why: a newer kit replaced it, it isn't in effect yet, it's being replaced, or its account was removed. With an older server, the apps say what it may be.
- If a change of your Recovery Kit ends without being done, your devices say so, and why. Signing out of the device that started it, or removing that device, ends it; the apps warn you first.
- If the connection drops just as you start a change of your kit, the new kit is kept, and the next sync settles whether the change started. Before, it could be thrown away while the server was already waiting for it.
- A mouse's back and forward buttons, and the keys for Back and Forward, work on the setup pages too.

**Mac app**

- The menu bar panel opens at its full height after unlocking. If it was closed meanwhile, it could stay as short as it was locked. On small screens, its bottom is no longer cut off.
- Locked, the panel is laid out as the lock screen, with your picture over the way in, and says why Keystead locked itself.
- Sheets keep their buttons in view in a low window: a long list scrolls above them. A new Recovery Kit's Print and Done could be cut off even at the usual window size.
- The lock screen no longer gets a solid title bar after locking from the menu bar panel.
- A Recovery Kit's words no longer stay in their boxes once you leave the page.

**Windows app**

- The lock and welcome screens show the version and have Check for updates, with Install and restart when there's one.
- On the setup pages, Tab goes through the fields and buttons in the order they're laid out, and a page that asks for a password starts in its box.
- The welcome screen scrolls in a low window rather than losing its top.

**Command line**

- `keystead devices remove` asks first if removing the device would end a change of your Recovery Kit; `--yes` skips that. Signing out says so too.
- `keystead sync` says why a change of your Recovery Kit ended.

**Server**

- Says why it refuses a Recovery Kit.
- An owner's change of their Recovery Kit lapses a week after it was due, if the device that started it hasn't finished it, and the kit from before works again. Before, an owner who lost their only device meanwhile was locked out for good. It also means that someone who has seen the old kit could use it again after a change lapses, so finish a change you started because of that.

## 0.55.1

Fixes a crash in the Windows app when something was copied while another app was using the clipboard. The Mac app and the server work as in 0.55.0, so updating them is optional.

**Windows app**

- Copying while another app, such as a clipboard manager or Remote Desktop, had the clipboard open froze Keystead for a few seconds, then closed it. That could happen with Copy beside the code shown when adding a PC, and wherever else Keystead copies. It now waits up to 3 seconds without freezing, then says which app is using the clipboard, if Windows tells it, so you can try again.
- Clearing a copied password when Keystead locks, when it quits or after 30 seconds could fail the same way, and so could pasting a picture. Locking now always finishes, and the password is cleared as soon as the other app is done.
- Cut in a password field removes the text only once it's copied.
- On a PC without a TPM, Keystead closed if there wasn't enough free memory to use its password, which takes 256 MB for a moment. It now says so.

## 0.55.0

Keystead runs on Windows PCs without a TPM, if the team's owner allows it, and folders can be dragged into one another. Update the server before adding a PC without a TPM; otherwise update the server and the apps in any order. The server upgrades its database as it starts, so take a backup first.

**Mac and Windows apps**

- Drag a folder you manage in the sidebar onto another to put it inside, or onto the Folders heading to take it out to the top. The folders inside it that you manage go with it, and who can open each stays the same. If anyone else can open it, Keystead asks first, as they see it move.
- The owner decides whether the team takes PCs without a TPM: on the account page under Devices on Windows, and under People on your own page on a Mac. It's off until then. Such a PC is marked in your list of devices, and the owner sees under People who has one.

**Windows app**

- Setting up a PC whose TPM can't be used now says why: none found or turned off, a TPM 1.2, or one Windows can't use at the moment. It says what to look for in the PC's settings, links to Microsoft's guide, and has Check again.
- Without a TPM, a Keystead password alone protects the PC's keys, and Windows Hello can't unlock Keystead there. It has at least 15 characters and must be hard to guess; Suggest a password picks five random words. It's weaker than a TPM: someone with a copy of the PC's disk can try passwords as long as they like, though each try is slow. Turn on BitLocker or device encryption if the PC has it.
- An owner left with only their Recovery Kit can recover on such a PC either way.

**Mac app**

- After unlocking, a folder in the sidebar could be drawn at another's indent, or twice. The folders are now drawn as one list, so each stays at its own.

**Command line**

- `keystead folder move <folder> --into <parent>` moves a folder; without `--into`, it goes to the top.
- `keystead devices without-tpm` shows whether the team takes PCs without a TPM and who has one; the owner changes it with `allow` or `refuse`.

**Server**

- Keeps how each device protects its keys, as the device says, and the owner's setting. A PC without a TPM is refused unless the team takes them.
- The database gets two new columns as the server starts. Take a backup first: going back to 0.54.0 means restoring it.

## 0.54.0

Both apps unlock, sync and search faster with a big vault, and the server does less work for each device. Update the server and the apps in any order: each works with the other's older versions. The server upgrades its database as it starts, so take a backup first; the sample nginx configuration changed too.

**Mac and Windows apps**

- Unlocking fills the window from this device's own copy of the vault, without waiting for the server, and syncs after. The lock screen reads only a small file kept beside that copy.
- A sync that finds nothing new leaves the window's lists as they are, and searching thousands of logins is quicker.
- Changing many logins at once, such as moving, archiving or sharing them or using their sites' icons, saves them in bigger batches.
- Exporting to KeePass no longer holds up the rest of the app while it makes the file's key.

**Mac app**

- Switching sections and editing keep long lists in place rather than rebuilding them, and pictures on tiles and of people are cached up to a limit.

**Windows app**

- Unlocking while the server can't be reached no longer hangs.
- The tray panel, quick search, and the lists for sharing and picking logins draw only the rows on screen, so they open quickly with thousands of logins. The window redraws once for a change, not once for each part of it.

**Server**

- Syncs and waits for changes are answered from indexes, never by reading encrypted logins, with separate connections for reading and writing. Settings, pictures and password ages answer `304 Not Modified` when unchanged, and a change wakes only the devices it concerns.
- `keystead-server backup <file>` copies the database while the server runs. `deploy/backup.sh` uses it, so a backup no longer stops the server.
- Optional settings: `KEYSTEAD_SQLITE_SYNC=normal` writes faster, at the risk of losing the last moments' changes if the machine loses power (the default is `full`), and `KEYSTEAD_READERS` sets how many connections read (24 unless set).
- The database gets new columns and indexes as the server starts. Take a backup first: going back to 0.53.0 means restoring it.

**Deploying**

- `deploy/keystead.nginx.conf` speaks HTTP/2, compresses JSON answers, keeps waits for changes open for 65 seconds, allows more per address (30 requests a second for signing in, 200 for everything), and takes 16 MB for the requests that save many logins at once. Copy it to nginx again, with your domain. With the old one, apps still work, but a change to very many logins saves them one by one. For thousands of devices, raise `worker_connections` in `/etc/nginx/nginx.conf`, as the file says.
- `compose.yaml` raises the server's open-file limit, for many devices waiting at once.

## 0.53.0

Both apps can duplicate a login. The server works as in 0.52.1, so updating it is optional; the server image is published again as 0.53.0.

**Mac and Windows apps**

- Duplicate starts a copy of a login as New Login starts one: at the top of the list, with everything the login keeps, from its password, one-time code, notes and custom fields to its colour and icon, and its name selected to type over. It's added only when you save it, and Cancel drops it.
- The copy goes in the same folder, or is yours alone if you can't add logins there. It isn't shared with the people the original was shared directly with; a folder's people have it as they have the folder. A login you can only view can be duplicated too, as its password can already be copied.

**Mac app**

- Duplicate is in the Login menu (⌘D), a login's right-click menu and the toolbar's More menu. The copy is named "… copy", as Finder names copies.

**Windows app**

- Duplicate is in a login's right-click menu and the More menu beside Edit, which now opens for logins you can only view. The copy is named "… - Copy", as File Explorer names copies.

## 0.52.1

The Windows app's 0.52.0 wasn't published: its release job couldn't sign its update feeds. This release has it, with everything [0.52.0](https://github.com/elquimista/keystead/releases/tag/v0.52.0) brings, chiefly Check for Updates installing updates itself. Nothing else changed; the server works as in 0.52.0, so updating it is optional, and the server image is published again as 0.52.1.

**Windows app**

- Install it by hand this once: Keystead 0.51.x tells you about it and opens its page. From this version on, Keystead installs updates itself. What's new is in 0.52.0's notes.

**Mac app**

- Nothing new. Keystead 0.52.0 offers this version as the first update it installs itself.

## 0.52.0

Both apps install updates themselves: Check for Updates downloads the next version and installs it, only if it's signed with Keystead's release key. This is the first version that does, so install it by hand this once. The server works as in 0.51.1, so updating it is optional; the server image is published again as 0.52.0.

**Mac and Windows apps**

- An update is installed only if its release's feed, signed with Keystead's release key, lists it: the right version, for the right app, and the very file the release built. A file changed since, or another release's feed, isn't installed.
- Keystead 0.51.x tells you about this version and opens its page: download and install it by hand this once. A Mac with 0.50.0 or earlier doesn't offer it: download Keystead-0.52.0-macos.zip from this page.

**Mac app**

- Install…, in Settings › Updates, the menu bar panel and the window's notice, shows what changed, downloads the update, installs it and relaunches Keystead, with Sparkle. An update found by the daily check shows as those notices rather than a window over whatever you're doing.
- Settings › Updates can download and install updates automatically, installing them when Keystead quits.

**Windows app**

- Install and restart, in the notice over the window, the tray panel and the account page's Updates, downloads the update, showing how far it's got (Stop stops it), and quits as Quit does, asking about anything you're editing. An installed Keystead then runs the new setup without its pages, which opens Keystead again; the portable Keystead.exe puts the new one in its own place and starts it. Cancelled at the question about editing, the update is installed when Keystead next quits.
- What's new, under the account page's Updates, opens the release's page.

## 0.51.1

Quick search on the Mac unlocks in place. The server and the Windows app work as in 0.51.0, so updating the server is optional; the server image is published again as 0.51.1.

**Mac app**

- Locked, quick search unlocks as the menu bar panel does, so Keystead stays behind the app you're in: on a Mac that unlocks with a Keystead password, its field is in quick search, with Use Touch ID under it if that's set up; otherwise Unlock with Touch ID. Before, it asked for the Keystead password in a dialog that brought Keystead and its main window to the front. Return unlocks with what's typed, a wrong password shakes the field, and quick search stays open while macOS asks for Touch ID.
- If your Mac has Keystead 0.50.0 or earlier, it won't offer this update, as the Mac download was renamed in 0.51.0: download Keystead-0.51.1-macos.zip from this page once by hand.

## 0.51.0

The Windows app syncs on its own as soon as something you can see changes, and stays responsive while it imports a KeePass file; the Mac app's download is named for the Mac. The server works as in 0.50.0, so updating it is optional; the server image is published again as 0.51.0.

**Mac app**

- The download is now **Keystead-0.51.0-macos.zip**, named for the Mac as the Windows app's files are named for Windows.
- Keystead 0.50.0 or earlier on a Mac looks for the old name to tell you about an update, so it won't offer this one or any after it: download Keystead-0.51.0-macos.zip from this page once by hand. From 0.51.0 on, Keystead tells you about updates again.

**Windows app**

- Keystead syncs on its own as soon as something you can see changes, as the Mac app does: a login someone shares with you shows within a second or two, and one they take back leaves your list, without pressing Sync. While unlocked it waits on the server (0.31.0 or later) and syncs when the server says something changed, and at least every 15 minutes; with an older server, every 5 minutes. Before, it synced only when you unlocked, pressed Sync or F5, or came back to the window after a minute.
- Importing a KeePass file no longer leaves the window not responding until the import is done, which took minutes for a big file: the window answers and shows the import's progress throughout.

## 0.50.0

The Windows app can be installed: a setup beside the portable zip. The server and the Mac app work as in 0.49.0, so updating the server is optional; the server image is published again as 0.50.0.

**Windows app**

- Each release has **Keystead-<version>-windows-x64-setup.exe** and **-arm64-setup.exe**. Setup installs Keystead for you alone, without an administrator, to `%LOCALAPPDATA%\Programs\Keystead`, with a shortcut in the Start menu and an entry in Settings › Apps to uninstall it. Installed, Keystead starts without unpacking itself to `%TEMP%` first, as the portable exe does, and Windows asks about it once, when setup opens, rather than each time a new version's exe opens.
- To update, open the next version's setup. If Keystead is open, setup says so and closes it first, as its Quit does, which asks about anything you're editing and haven't saved; uninstalling does the same once you've said to remove it.
- Your account stays in `%LOCALAPPDATA%\Keystead` whether you install, update, uninstall, or move between the setup and the portable exe, which remains in each release's zip as before.

## 0.49.0

Auto-lock's Never is named for what it does, with 2 and 4 hours before it, and the Windows app works with screen readers and the keyboard, keeps up with thousands of logins, and gets a round of fixes. The server works as in 0.48.0, so updating it is optional; the server image is published again as 0.49.0.

**Mac and Windows apps**

- Never, among the times Keystead may go unused before it locks, only ever turned the timer off: Keystead still locked when the screen locked or the computer slept. It now says so: "Only when the screen locks" on the Mac and "Only when Windows locks" on Windows, and the note under it adds that locking is then left to the computer's own settings. If you chose it, it stays chosen.
- 2 hours and 4 hours join the choices, for those who find an hour too short; 60 minutes reads "1 hour" beside them. The default stays 5 minutes.

**Windows app**

- Screen readers such as Narrator read each login in the list by its name and the line under it, each place in the navigation pane by its name and count, and each row of a login's details by what it is and its value, a hidden secret by its name alone, never its value. They used to read the app's internal names ("Keystead.LoginRow"). Edit, Share, Approve, Add field and other buttons of an icon and words have names too.
- Tab goes through the window as it's laid out: the title bar, then the navigation pane top to bottom, the list and the login.
- Password health keeps up with a big team: with 500 logins listed, it shows them and follows each key typed in its search in about 20 ms, rather than over a quarter of a second. Its Ignored logins still fold at the end of its list.
- On a wide screen, a login's details stop at the account page's width, beside the list, so a value's copy and show buttons stay near it.
- Typing in a search box shows its clear button beside the magnifier, not on top of it.
- A login's icon can be any of the Mac's 40: server, database, router, bank, money, building, computer, laptop and chart showed only as the login's letter on Windows.
- A custom field shown, such as a PIN, is in the password's typewriter font, as on the Mac and in History. While editing, a custom field's name and a related login's label no longer run under the box beside them.
- A person's Escrow, and an invite's dates, line up where a login's values go; History's Changed badge stays on its value's line; Add a device's buttons read Send, then Cancel, as the other dialogs'.

## 0.48.0

The Windows app gets a thorough finish, closer to Windows 11's own apps and to the Mac app: the page's search in the title bar, panes you can drag wider or narrower, motion between pages, and Windows Hello waiting for you to unlock. The server and the Mac app work as in 0.47.1, so updating the server is optional; the server image is published again as 0.48.0.

**Windows app**

- The window runs up into its title bar over Mica, as Windows 11's own apps do: the navigation pane's button, Back and Forward at the left, and the page's search in the middle, its hint saying how many there are ("Search 14 logins"), with what the page makes beside it: a login, an invite, a group, or Delete all in Recently deleted. On Windows 10 or in a high contrast theme, Windows' own title bar stays, with these in a row under it.
- More room for your logins: no status bar (what was just done, as copying, floats over the window's foot for a moment, as on the Mac, and Sync now's tooltip says when it last synced), no line over each list repeating the pane's choice, and no Copy password, Copy username and Open website row over a login's details, whose rows each have those buttons, as on the Mac.
- The navigation pane and the list can be dragged wider or narrower, and keep their widths; the list stops short of crowding the login beside it. Sync now and Lock sit beside your name at the pane's foot, as the Mac's sidebar ends, and New folder is a + by the Folders heading. When folders don't all fit, they scroll under a line over Lock.
- Pages move as Windows 11's do: setting up slides each page in, the app's icon shrinking or growing into its place as on the Mac; the welcome page and the lock screen rise into place; once unlocked, each page of another kind rises in. Placeholder text moves and fades with its box. Motion follows Windows' Animation effects setting.
- Windows Hello waits for Unlock with Windows Hello, a click or Enter, rather than asking as soon as Keystead opens.
- The welcome page offers its four ways in as cards saying what each is for, with the Mac's note on where the keys are kept. Setting up shows the app's icon over each page, keeps Continue dimmed until the boxes are filled, and shows a spinning ring while it waits, as every wait now does.
- The list says where each login lives, as the Mac's does: its folder, whose it is, or who it's shared with; in the Archive, why and when it was archived. A related login shows its own icon, and following one, or the login sharing a password, opens it in its folder when it isn't in the list shown.
- Sign out… (as the Mac says it, not Remove) is on this PC's row of your devices and asks as the Mac's does, offering to show your Recovery Kit first and warning an owner on their only device. Every question is asked in the window's own dialog, and what went wrong shows in an InfoBar you can close.
- Move to folder and sharing a folder list folders as a tree, each by its own name. People counts who waits for your approval, as the Mac's sidebar does.
- Menus show each command's icon; settings that are on or off are toggle switches; the account page's cards each have an icon; a password's eye is inside its box where you type one to get in; the update notice is a one-line bar; and a copy another app's hold on the clipboard stops says so in words.

## 0.47.1

Fixes for changing a Recovery Kit: your picture stays, and an app that locked while the change was finishing no longer says "decryption failed" when unlocked again. The server works as in 0.47.0, so updating it is optional; the server image is published again as 0.47.1.

**Mac and Windows apps**

- Your picture stays when you change your Recovery Kit. It was signed with your old keys, so everyone's apps dropped it and showed your initial instead; the device that makes the change now signs it again with the new keys. If yours is already gone, set it again once.
- Setting a picture works again after one was dropped, after a change of your kit or a recovery. It used to fail every time with "another of your devices kept setting your picture first".
- If Keystead locked, or a sync failed, while the sync that finishes a change of your kit was running, the app kept the old kit's secret. The next unlock then opened with keys that no longer fit, the lists didn't load, and the app said "decryption failed" until it was quit and opened again. The app now keeps the new secret as soon as a sync says the change is done, and an unlock that still has the old one moves to the new keys at once.

**Format**

- `docs/format.md` says how the device that changes a kit signs the person's picture again, and how it finishes a change its app never heard was done.

## 0.47.0

Back and Forward go through the logins you've looked at, and related logins are quicker to add and easier to tell apart. The server works as in 0.46.0, so updating it is optional; the server image is published again as 0.47.0.

**Mac and Windows apps**

- Back and Forward go through the logins you've looked at, each in the list you saw it in: clicked in the list, followed from a related login, or opened from quick search or Keystead's panel in the menu bar or notification area. Logins deleted or no longer shared since are skipped; while a login is edited they wait, and locking forgets them. A mouse's back and forward buttons do the same.
- Choosing a related login while editing puts the keyboard in its row's label, so you can type what it is (Phone number, Recovery email) at once.
- A login's related logins show each one's username after its label, to tell apart two accounts at the same place.

**Mac app**

- View › Back (⌘[) and Forward (⌘]), with arrows before the list's title in the toolbar, as in Finder.

**Windows app**

- Back and Forward arrows beside the navigation pane's button (under it with the pane collapsed), Alt+Left and Alt+Right, and a keyboard's Back and Forward keys, as in File Explorer.

## 0.46.0

Devices can be renamed, from any of your devices, and device names can no longer hide characters that make one device look like another. Renaming needs the server updated to 0.46.0; apps on an older server say so when you try. Everything else works with older servers as before.

**Server**

- `PUT /v1/devices/{id}/name` renames one of the signed-in account's devices, this one or another, as any of them can already remove the others. `GET /v1/health` says `"device_names": true`.
- Device names are kept without control characters or the invisible ones that change how text reads, such as direction overrides and zero-width spaces, with each run of spaces as one; this applies to devices added from now on too. Names already stored are shown cleaned by the apps.

**Mac and Windows apps**

- Rename… beside each of your devices, on your page in People (Mac) or the account page (Windows), names it as it shows in Keystead on all your devices, this one too. The computer's own name stays as it is. With a server older than 0.46.0, the app says to update it.
- The apps show device names cleaned the same way, also those an older server kept as they were.

**Mac app**

- Rename… is also in each device's right-click menu. "This Mac" is now under the name, beside when it was added, so names stay on one line, with the whole name on hover.

**CLI**

- `keystead devices rename <device id> <name>` renames one of your devices.

**Format**

- Device names and their cleaning, and `PUT /v1/devices/{id}/name`, are in `docs/format.md`.

## 0.45.0

Custom fields can be shown rather than hidden, and put in any order; search finds logins everywhere as quick search does; and the apps launch faster. The server works as in 0.44.0, so updating it is optional; the server image is published again as 0.45.0.

**Mac and Windows apps**

- Custom fields can be shown rather than hidden, for values that aren't secret, such as an account number: while editing, the lock on a field's row opens it, and its value is then on the login's page as the username is, copied without clearing, found by search and shown in History. New fields start locked. Shown fields need a 0.27.0 server or later; apps before 0.45.0 keep them without showing them.
- Custom fields can be reordered while editing: drag a field by its handle, or press ⌥⌘↑ or ⌥⌘↓ (Alt+Up or Alt+Down on Windows) in its name. On the Mac the row lifts with a tint of your accent colour and the others slide out of its way.
- The main window's search finds logins as quick search does: every word, or each word's letters in order ("dreg" for Domain registrar), the best matches first. So do the lists that choose a related login, or the login of the mailbox or account a login signs in with.
- Launching is faster: a sync asks the server for its lists at once rather than one after another, and the Mac syncs once after unlocking rather than three times. With a distant server, the Mac's launch went from 4.2 to 1.4 seconds.

**Mac app**

- A custom field with a long name keeps its value beside it, the name ending in … with the whole name on hover.
- Add Field puts the keyboard in the new field's name.

**Windows app**

- A custom field with a long name has the whole name in its label's tooltip.

**CLI**

- `show --fields` and `show --field` include fields shown rather than hidden, and `edit --field` and `--remove-field` change and remove them, a shown one staying shown.

**Format**

- `shown_fields` in a login's overview holds the custom fields shown rather than hidden, with their values and places among the hidden ones (format 8, which servers store from 0.27.0).

## 0.44.0

The Windows app catches up with the Mac's quick search, folders and pictures, and can unlock with a Keystead password; both apps copy a login's website with a key. The server and the CLI work as in 0.43.0, so updating them is optional; the server image is published again as 0.44.0.

**Windows app**

- Quick search: Ctrl+Shift+Space (or Ctrl+Alt+K, Ctrl+Alt+Shift+K, or off, on the account page) opens a search box over any app, with what you copied lately under Recent; Enter copies the password, Shift+Enter the username, Alt+Enter the one-time code, Ctrl+Enter the field a login came up by, and Ctrl+Shift+Enter its website. An icon by the clock opens the same as a panel, with the logins' buttons and a right-click menu; closing the window keeps Keystead running there, until you quit it from the icon's menu.
- Folders inside folders show as a tree in the navigation pane, opening and closing, and logins drag onto a folder to move there. A folder's right-click menu archives it as a whole, with the folders inside it and their logins; archived folders show under Archive. Ctrl- and Shift-clicks select several folders, to delete them together.
- Pictures: set yours on the account page, from a file or your Windows account's picture; everyone's shows beside their name, and yours on the lock screen.
- Unlocking with a Keystead password, as on the Mac: for Remote Desktop, where Windows Hello can't be used, and PCs without Windows Hello. Every page that sets up a PC goes on to Choose how to unlock Keystead; the account page's Security section sets, changes and stops the password, or adds Windows Hello. The password opens a key in the PC's TPM, which checks it and stops guessing; nothing made from it is stored. The lock screen, quick search and the panel ask for it, with Use Windows Hello beside it, and approvals ask in a dialog.
- Ctrl+Shift+U copies the selected login's website, beside Ctrl+U, which opens it, as in KeePass.
- Polish: each page starts with the keyboard in its first field, Enter does each page's main action and Escape closes dialogs; the window opens where you left it, and back on the folder and login you were on after unlocking; empty lists say what to do; copying shows a checkmark; dialogs and the login pane fade in.

**Mac app**

- The menu bar panel's arrows move the highlight again with logins under Recent, the list follows it and going back up shows Recent's title; the panel opens with the login picked in view, takes the arrows and Return whatever has the keyboard, and only lets the pointer take the pick once it moves.
- Copy URL (⇧⌘U) in the Login menu and a login's right-click menu, and ⇧⌘Return in quick search, the menu bar panel and the list, copies a login's website.
- A line sets the menu bar panel's keys off from its list.

**Format**

- `windows-password-hkdf-sha256-xchacha20poly1305` wraps the account secret for a Keystead password on Windows, in that PC's own device file; nothing the server keeps changes.

## 0.43.0

The Windows app manages folders, imports and exports KeePass files, has the People and Groups pages, and locks itself after a while without use, as the Mac app does. The server is the same as 0.42.0, so updating it is optional; its image is published again as 0.43.0. The Mac app and the CLI are unchanged.

**Windows app**

- New folder, under the folders in the navigation pane (Ctrl+Shift+N), makes one only you can see until you share it. A folder's right-click menu has New folder inside… (shared like its parent unless you untick it), Share… (Access… for those who don't manage it), Rename… (the folders inside it you manage follow) and Delete folder… (its logins go to Recently deleted, and a box deletes the folders inside it you manage too). Share… lists who's in the folder and its groups, with their roles, which its managers change or take away; anyone can leave.
- Import… and Export… on the account page, as the Mac's File menu has them. Import… reads a KeePass file from KeePass or KeePassXC, or a Passbolt export, in memory; shows how many logins go into which folders and which are already here, and imports them, with Stop. Export… asks for a passphrase twice, then Windows Hello, and writes every login you can open to a KeePass file, folders as groups and one-time codes kept.
- People and Groups, under Team in the navigation pane. The owner invites people, revokes invites nobody has used, approves people once the fingerprint they read out matches, helps someone who lost everything recover, approves a changed Recovery Kit, and removes people. Anyone sees how many passwords someone who lost access could see, with Keep all… and Show, and shares a folder with someone from their page. The owner makes groups; their managers add and take out people, make managers, rename and delete them, and anyone in a group can leave it.
- Keystead locks after 5 minutes without a click, key press or scroll in its window, whatever you do in other apps; the account page's new Security section sets 1 to 60 minutes, or never. Besides when Windows locks or the PC sleeps, it now also locks at once when the display turns off, another user is switched to or a remote session is left, and, if that happens while Windows Hello asks, as soon as unlocking finishes. Locking clears the clipboard if it still holds a password Keystead copied.
- The buttons above a login, a person or a group are greyed out when they don't apply, as on the Mac.
- Not there yet: folders inside folders shown as a tree, dragging logins onto a folder, archiving a whole folder, quick search and an icon in the notification area. The Mac app does those.

## 0.42.0

The Windows app reads one-time code QR codes and changes several logins at once, as the Mac app does. The server is the same as 0.41.0, so updating it is optional; its image is published again as 0.42.0. The Mac app and the CLI are unchanged.

**Windows app**

- Read QR code… beside a login's one-time code, while editing it, reads the secret from a screenshot or image of the site's QR code, opening where the Snipping Tool keeps screenshots. Keystead's core reads it, in memory, as Windows has no QR reader of its own: codes blurred by a display's scaling, small ones, JPEGs and dark mode's light-on-dark ones too. The link it holds is kept, settings and all.
- Ctrl- and Shift-clicks (and Ctrl+A) select several logins. The pane beside the list then says how many, with Share…, Move to folder…, Archive… (Unarchive when they're all archived), Icon (Use site icons, Paste image, Reset icons) and Delete…; the right-click menu has them too, and the Delete key deletes them. Each acts on those it can and says which stayed, such as ones you can only view. Deleting, sharing and moving show how far they've got.
- Recently deleted selects several too, to recover them or delete them for good, with Stop.
- Not there yet: the owner's People and Groups pages, which approve recoveries and changed Recovery Kits. The Mac app and the CLI do those.

## 0.41.0

The Windows app shares logins, keeps Recently deleted, shows a login's history, and has To change and Password health, as the Mac app does. The server and the CLI are the same as 0.40.0, so updating them is optional; the server image is published again as 0.41.0. The Mac app is unchanged.

**Windows app**

- Share a login with an approved person or a group, without the rest of its folder: Share beside Edit, or Share… in the list's right-click menu, as Can view, Can edit or Can manage. The dialog lists who has it directly and its groups, and each row's role is a menu for the login's managers, to change it or take it away. Everyone else sees the same lists under Access.
- Recently deleted, last in the navigation pane, lists the logins deleted in the last 30 days that you could edit, with who deleted each and when. Recover brings one back for everyone who had it, as it was; Delete… deletes it for good, and Delete all… everything there, showing how far it's got, with Stop. It needs a 0.9.0 server.
- History… in More or the right-click menu (Ctrl+H) shows a login's versions, with who saved each, when and what it changed, and every field of the one picked, its secrets hidden until shown and copied as the login's own are. Restore this version… brings it back as a new version. Editors and managers only.
- To change and Password health, near the top of the navigation pane with how many logins need something done: To change lists the passwords people who lost access may still know, saying who and when; Password health those that are weak, reused or over a year old, saying which beside each login. A login on either has a warning on its page, each login sharing its password a link to it, with Change password, Keep it and Ignore. What you ignore folds into Ignored at the end of Password health, for each of your devices.
- Not there yet: the owner's People and Groups pages, which approve recoveries and changed Recovery Kits, selecting several logins at once, and reading a one-time code's secret from a QR code. The Mac app and the CLI do those.

## 0.40.0

Update the server, then the apps. Changing a Recovery Kit needs a 0.40.0 server; with an older one, 0.40.0 apps say the server needs updating, and everything else works as before. Older apps keep working with a 0.40.0 server, but the owner can change their own kit only once every device on the team has opened Keystead 0.40.0 since the server was updated: older apps can't follow the owner's new keys. The server adds what it needs to its database when it starts.

**Server**

- A member's change of their Recovery Kit waits up to seven days for the owner to approve the new fingerprint, as a recovery does. Meanwhile the old kit adds no device, no device is added from another, and only the device that started the change makes changes for the account. Once it's approved, the account's other devices are signed out.
- The owner's change of their kit takes effect 72 hours after it starts, and any of the owner's devices can cancel it meanwhile. The server won't start or finish one while a device on the team runs an app older than 0.40.0, and names those devices: apps now send their version, which the server records as they sign in. When it's done, the owner's other devices are signed out and invites nobody has used stop working.
- `GET /v1/owner/keys` lists every change of the owner's keys, each signed by the old keys and the new, so apps follow them from the fingerprint they started with.

**All apps**

- Change your Recovery Kit if someone may have seen its words: on the Mac in Settings › Account or People › You, on Windows on the account page, with the CLI `keystead recovery-kit --change`. You get 24 new words at once, and from then on the old ones add no device.
- A member reads the new kit's fingerprint to the owner, who approves it with Approve New Kit… under People on the Mac, or `keystead recovery approve`; the Windows app doesn't approve yet. The device that made the change keeps everything you had, shared folders and groups included; your other devices are signed out, to add again from it.
- The owner's change takes effect after 72 hours, at the next sync of the device that started it. Everyone's apps then follow the owner's new keys and say so, and Recovery Kits printed before, with the owner's old fingerprint, still work. Invites nobody had used stop working, and the owner's app lists them to send again.
- While a change waits, every device of the account says so, with Cancel Change…: if you didn't start it, someone has your kit's words. Cancelling, from any of your devices, keeps your current kit.
- The People lists say who is changing their Recovery Kit.

**Mac app**

- Notifications about devices added with your Recovery Kit now show while Keystead is the app in front, such as with its locked window on screen; macOS kept them out of sight then.

## 0.39.1

Update the apps; the server is the same as 0.39.0's, and its image is published again as 0.39.1.

**Mac app and Windows app**

- Notifications about devices added with your Recovery Kit come within a minute while Keystead is locked, not up to 15 minutes later: the apps ask every minute. The Mac asks only while locked, as its unlocked window already hears from the server at once; Windows asks locked or not, as its window syncs only when it comes to the front.
- A device unlocked while its server was updated to 0.39.0 couldn't ask while locked until it was locked and unlocked again: the server hadn't taken its check token. While no server has taken it, the device now gives it again at a sync, at most hourly.

## 0.39.0

Update the server and everyone's apps in any order. Notifications about devices added with your Recovery Kit come once the server and the apps are on 0.39.0; with an older server, 0.39.0 apps say so only inside the app, as 0.38.0 does. The server adds what it needs to its database when it starts.

**Server**

- Each device can give itself a check token (`PUT /v1/devices/watch`). With it alone, in the `Keystead-Watch` header, `GET /v1/devices/kit` lists the account's devices added with the Recovery Kit since that device, and nothing else: it can't sign in or open anything. The server keeps only the token's hash, and forgets it with the device.

**Mac app and Windows app**

- A notification says when a device was added to your account with your Recovery Kit, also while Keystead is locked or its window is closed: "A device was added with your Recovery Kit. 'MacBook Pro' was added to your account today at 2:02 PM. If it wasn't you, open Keystead to remove it." Every 15 minutes, and after each sync, the app asks with this device's check token, which it keeps in its profile beside the list of such devices it keeps already. Each device is told about once on each computer; while you're looking at the unlocked window, the notice there says it instead. The Mac app asks whether it may send notifications the first time there's something to tell. Keystead still has to be running: on the Mac it keeps running in the menu bar with its window closed.

## 0.38.0

Update the server and everyone's apps in any order. Your devices tell you a device was added with your Recovery Kit once the server and their apps are on 0.38.0. Older apps keep working with a 0.38.0 server, and 0.38.0 apps with an older one, which just says nothing; the server adds to its database what it needs when it starts.

**Server**

- Each device's entry says how it was added: setting up the server, an invite, the Recovery Kit, another of the account's devices, or the owner's help. A device added from another one counts as that only if it names the transfer it came through, of the same account, claimed in the last ten minutes; anything else counts as the Recovery Kit. Devices added before 0.38.0 say nothing.
- A sync lists the account's devices added with the Recovery Kit since the device syncing was added, and a device waiting for changes hears of one at once.
- Devices added in the same second are listed in the order they were added.

**All apps**

- The Recovery Kit's words alone add a device, with no other device asked, so whoever has them may have. Your other devices now say so: "'MacBook Pro' was added to your account with your Recovery Kit today at 2:02 PM. If it wasn't you, remove it: whoever added it has your kit's words." The Mac app and the Windows app show it on every page, with Remove… and It Was Me, until you do one; the CLI warns after a sync, and `keystead devices was-me <id>` stops it. A device only hears of ones added after it, and It Was Me holds for the device you say it on.
- The devices lists say which devices were added with the Recovery Kit; the CLI's `keystead devices` lists how each was added.
- A Mac or PC added from another device now says so as it registers, so it isn't taken for one added with the kit. One added by an app before 0.38.0 is, on the newer apps' devices.

## 0.37.0

The Windows app adds and edits logins, and says when a newer Keystead is out. The server and the CLI are the same as 0.36.0, so updating them is optional.

**Windows app**

- Add and edit logins as on the Mac: Edit (Ctrl+E) beside a login's name turns its rows into fields where they stand, with Save (Ctrl+S) and Cancel (Escape), and + beside the search (Ctrl+N) adds one the same way, in the folder you're looking at. Every field the Mac edits is there: the tile's colour, symbol, emoji or picture, the website, how it signs in (a password, a code or link by email, or an account such as Google, with that account's login), the password with what it's called and Generate, the one-time code's secret, custom fields, the description, related logins and the notes. Leaving a login with unsaved changes, or closing the window, asks whether to save them.
- More (⋯) beside Edit, and the list's right-click menu, move a login to another folder, asking first when that changes who has it besides you; archive it, with why, or bring it back; and delete it (Delete), saying who loses it.
- A login shows the logins it goes with and the one it signs in through, a click away, and where it lives and who has it, as on the Mac.
- Keystead tells you when a newer version is out: a notice above your account in the navigation pane, with Download… opening its page. The account page's Updates section shows the version, checks now, and turns checking on its own off. 0.36.0 doesn't check, so update from it by hand.
- Not there yet: sharing a login, its history, Recently Deleted and the owner's People page. The Mac app and the CLI do those.

**Mac app**

- With archived folders, unlocking a second time could leave a stray row, such as Groups, drawn over a folder further down the sidebar. It's gone.

## 0.36.0

The first release of the Windows app. The server and the CLI are the same as 0.35.0, apart from a dependency update that changes nothing they do, so updating them is optional.

**Windows app**

- Keystead for Windows 10 and 11, on x64 and ARM PCs: download the zip for your PC, as the install notes below say. It sets a PC up by joining a team with an invite, setting up a new server, adding the PC from another device (a Mac or another PC), or recovering an account with its Recovery Kit or the owner's help, and unlocks with Windows Hello. Its sign-in key stays in the PC's TPM, as the Mac's stays in the Secure Enclave.
- Your logins show in Windows 11's own layout, with search. Passwords, one-time codes and custom fields copy to this PC only, kept out of Windows' clipboard history and cloud sync, and are cleared after 30 seconds. Shortcuts follow KeePass's: Ctrl+C copies the password, Ctrl+B the username, Ctrl+T the one-time code and Ctrl+U the website. Keystead locks with Ctrl+L, when Windows locks and before the PC sleeps.
- The account page shows your Recovery Kit after Windows Hello, to save or print as the Mac app's; lists your devices, to remove one you lost or add another; lets members choose whether the owner keeps their keys in escrow; and removes Keystead from the PC.
- Not there yet: adding and editing logins, and the owner's People page (inviting people, approving recoveries, groups). The Mac app and the CLI do those. The app isn't signed yet, so Windows asks once per version before opening it.

**Mac app**

- Adding a Mac from another device, the new Mac shows Copy beside the code to type there, and the code field's example has the code's five groups rather than a fingerprint's eight.
- After you send your account to a new device, Your devices lists it as soon as it has added itself, rather than only once you came back to the page.

## 0.35.0

Only the Mac app changes. The server and the CLI are the same as 0.34.0, so updating them is optional.

**Mac app**

- Unlocking brings you back where you were when Keystead locked: the same list in the sidebar, the same login selected, the list scrolled as you left it, and the same person or group under People and Groups. Each list keeps what it had selected and where it was scrolled to, as when switching between them. While locked, only IDs are kept, never names, and only in memory; what's typed in the search field, a login's unsaved changes and passwords shown still go.
- After following a link to a login in another folder (a related login, or the login used to sign in), going back to the list you came from selects the login you were on there again, instead of nothing. The same goes for opening a login from the menu bar.

## 0.34.0

Update the server and everyone's apps in any order. The new protection for logins shared with someone outside their folder needs both on 0.34.0; older apps keep working with a 0.34.0 server, and 0.34.0 apps with an older one. The database is unchanged.

**Server**

- Someone a login in a folder is shared with directly, who isn't in the folder, gets the folder's signed list of who may do what there, with their roles and with the login's people. Older apps ignore it.

**Mac app and CLI**

- Someone a login in a folder is shared with directly, without being in the folder, now goes by the folder's signed roles as its members do: their app turns away a change by someone the folder only lets view, even if the server took it. The first list a Mac is shown is taken at the server's word, unless it was added from another Mac or set up from the Recovery Kit, which pass on the list they had; after that, only additions to it count. It needs the server on 0.34.0; with an older one, nothing changes.
- Sharing many logins at once is much faster: they're saved in batches, one request each, rather than one request and one write of your local copy per login. Sharing 1,000 logins with someone went from 12 seconds to under a second, measured with the server on the same Mac; with a server across the internet, it saves a round trip per login too. Progress moves a batch at a time, as when deleting or archiving several.

## 0.33.0

Update the server and everyone's apps in any order. A Mac set up from the Recovery Kit starts from what your other devices had seen once the server and their apps are on 0.33.0: each device keeps its copy from its next sync. Older apps keep working with a 0.33.0 server, and 0.33.0 apps with an older one; the server adds a table for the copies when it starts.

**Server**

- Each device can keep a copy of what it has seen (`PUT /v1/devices/seen`), sealed so only its own account can open it, and a device of the account can fetch them (`GET /v1/devices/seen`). The server keeps a removed device's copy too, as that's the one a lost device leaves. Older apps work as before.
- Syncs and checks for changes no longer read every login entry a person sees to tell whether their roles changed. For someone with 1,000 logins shared with them directly, a sync with nothing new went from about 9 ms to under 4 ms, measured with the server on the same Mac.

**Mac app and CLI**

- A Mac set up from the Recovery Kit starts out knowing what your other devices had seen, as one added from another device has since 0.32.0: each device keeps a sealed copy on the server after a sync, at most once an hour, and the new Mac takes them in first. A server that's been broken into can't read or change them, but it can hold them back or hand back older ones, so this protects less than adding a Mac from another one. It needs the server on 0.33.0.
- Syncing with many logins shared directly is faster: each sync checked every one's signed entries again, about 0.1 ms each, and now remembers the signatures it has already found good. With 1,000 logins each shared with a person and a group, a sync with nothing new went from 98 ms to 10 ms, and so did the start of every change you make.
- Saving, sharing, moving, archiving or deleting a login, and changing folders and groups, no longer keeps you from copying a password while it waits on the server: the sync each starts with runs with your logins free, as background syncs do. If the server can't be reached, copying doesn't wait at all.
- The first Password Health check scores passwords on all of the Mac's cores: four times faster here.

**Releases**

- The Mac app is now signed only after it's built and tested, with a key that can't be exported, which exists on the build machine for that one step. Before, the build ran with the key unlocked, so code from the app's dependencies could have copied it.

## 0.32.0

Update the server and everyone's apps in any order, the apps soon after the server. The new protections need both on 0.32.0: with an older server, 0.32.0 apps work as 0.31.0 did, and older apps keep working with a 0.32.0 server, except that once a 0.32.0 app has signed whom a login is shared with, they're asked to update before changing that login's sharing or a role on it. Logins and their format are unchanged; the server adds what it keeps of the signatures to its database when it starts.

**Server**

- Removing someone from the team now keeps the owner's signature on it, with the owner's list of what they had signed by then, and the owner can sign removals made before (`PUT /v1/users/{id}/removal`); the server refuses either one the owner didn't sign. Older apps work as before.
- Adding a device from another passes on what that device has seen along with the account, sealed so the server can't read or change it. Older apps work as before.
- Logins shared directly keep signed roles: every change to whom a login is shared with, or a role on it, comes with the next entry signed by whoever made it, which the server checks against its own lists (`PUT /v1/items/{id}/entries` signs a login shared before). Once a login has them, apps before 0.32.0 are asked to update before changing its sharing.

**Mac app and CLI**

- A removal can't be taken back by a server that's been broken into. Your app signs each removal, with a list of everything that person had signed by then, and signs those made before on its next sync. Every app keeps them: it won't share anything with that person again, won't give them a folder's or group's new key even if the server lists them, and takes only what's on the list from them, so everything they saved before still counts, on a new Mac or in a folder shared later, and nothing they sign afterwards does. A manager's app gives a folder or group still naming them a new key without waiting for the server to ask.
- Roles on logins shared directly are signed too, as roles in folders are. A server that's been broken into can't have a change by someone who may only view a login taken by everyone else's app as if they could edit it. Logins shared before are signed by their owner's app on its next sync, or a manager of their folder's, and a login moved out of a folder by its mover's app at once.
- A Mac added from another device starts out knowing what that one has seen: the newest version of each login, folder and group, everyone's latest keys, removals, and that you turned escrow off. So a server that's been broken into can't show it an older password, someone's keys from before they recovered, a removal taken back, or escrow as still on. It needs the server and the other device on 0.32.0; otherwise the new Mac starts with nothing, as before, and so does one set up from a Recovery Kit.

## 0.31.0

Update the server and the apps in any order. Changes arriving at once need both on 0.31.0: with an older server, 0.31.0 apps sync every five minutes as before, and older apps work with a 0.31.0 server as they did. Logins and the data format are unchanged.

**Server**

- Apps can wait on the server for changes (`GET /v1/sync/wait`): it answers as soon as anything a person can see changes, from the logins and folders they reach to the team's people, groups and pictures, and otherwise within 55 seconds, under the 60 seconds nginx gives it. A change somewhere they can't see doesn't answer them, so waiting doesn't tell anyone when others are busy. A device may wait four times at once, and stopping the server answers every wait at once instead of being held up for a minute.

**Mac app**

- Changes arrive within a second or two instead of up to five minutes later: with a 0.31.0 server, the Mac app waits on it while unlocked and syncs as soon as something you can see changes, such as a login shared with you or its password changed, someone joining or approved, or a picture set. It still syncs at least every 15 minutes; when waiting fails it tries again after 5 seconds, then 10, 20 and so on up to five minutes, and syncs every five minutes meanwhile.

## 0.30.1

0.30.0 was tagged but never published: a new advisory against serde_json, which Keystead uses to read JSON, stopped its checks. 0.30.1 is 0.30.0 with serde_json 1.0.157, which fixes RUSTSEC-2026-0649 and RUSTSEC-2026-0650, so everything below is new since 0.29.0.

The server's code is the same as 0.29.0, and the advisories don't reach it, as it reads requests into fixed shapes, so updating it is optional. The apps and the CLI read JSON from the server and from other people's logins in the ways the advisories affect, so update them. Archived logins and related logins are item format 8, which servers have stored since 0.27.0; with an older server, 0.30.1 apps don't archive or relate logins and say to update the server. Apps from 0.27.0 to 0.29.0 keep both when they save a login, but show an archived login as one in use and don't show related ones, so update everyone's apps before people start archiving; apps before 0.27.0 leave such logins out, saying a newer Keystead saved them.

**Mac app**

- Archive a login whose account is closed or blocked by its admin instead of deleting it: Archive… in the toolbar (the archive box), the Login menu, the right-click menu or the pane shown with several selected asks once, for one login or several, with a place to say why. Archived logins move to Archive in the sidebar (⌘5; Password Health, People and Groups move to ⌘6 to ⌘8), their tiles in grey and their second line saying why and when, and leave All Logins, search, quick search and the menu bar panel. An archived login's page starts with why, with Unarchive, and its fields still show and copy. Password Health and To Change leave archived logins out, though a password the same as an archived login's still counts as reused, and History shows each archiving and why.
- A folder's list, No Folder's and Shared with Me's end with "N Archived", folded as Password Health folds the logins whose problems you ignore, so it's clear what a folder had; opened, its archived logins show in grey and can be picked, copied and unarchived there.
- Archive Folder…, in a folder's right-click menu, archives the folder as a whole, with the folders inside it: it moves under Archive in the sidebar, as Mail nests mailboxes, and lists its logins. Unarchive Folder brings back the logins archived with it; those archived on their own stay archived, and Archive's own list shows only those.
- Related logins: a login can link to others it goes with, each with a label, such as the VoIP account its phone number is on. Its page lists them under Related, a click opening one, then the logins that link to it, archived ones too, so it's clear what depends on a login before it's closed. While editing, Add Related Login… picks one from your logins.
- Following a link to a login (a related login, the mailbox or account it signs in with, Used to sign in to, Same password as) shows it in its own folder, No Folder, Shared with Me or Archive, rather than in All Logins.
- Share now works with several logins selected: Share N Logins shares them all with a person or a group at once, greying out with why those you don't manage or that already reach them, with a tick on each as it's shared.
- With several logins selected, the pane shows Move To…, Archive…, Icon and Delete N Logins… in one column, in the Login menu's order. The toolbar's History button is now a More button, as Finder's Action button, with History… and the Icon submenu.
- Quick search and the menu bar panel find a login from letters spread out, as MailMate's mailbox search does: "gacc" finds Google account, after the logins with every word as typed, the letters matched in bold. They also look in custom field names (never their values), as the main window's search field now does, and a word can run on from a login's website into its name or the other way round, so "payoneer007" finds payo-007 at login.payoneer.com. A login found by its website or a field's name says so first on the line under its name.
- When a login came up by a field's name, Command-Return copies that field, cleared after 30 seconds like a password; Return stays the password. In the menu bar panel the picked row has a button for it, and the right-click menu lists every field.
- Quick search lists the logins you copied lately first, under Recent, as the menu bar panel does, so Return copies the last one again.
- The menu bar panel closes after every copy, and when it opens the main window, as a menu closes once an item is chosen; each time it opens it starts afresh, with nothing typed.
- Long lists are quicker: with 5,000 logins, a click on a login takes 0.7 s instead of 2.4 s, and archiving or unarchiving several logins takes one sync and one batched save.

**CLI**

- `archive` (with `--reason`) and `unarchive` put a login away and bring it back; `ls` leaves archived logins out and says how many, and `ls --archived` lists them with when and why.
- `folder archive` (with `--reason`) and `folder unarchive` archive a folder as a whole and bring it back, and `folder list` marks archived folders.
- `add` and `edit` take `--related LOGIN[=LABEL]`, `edit` takes `--unrelate`, and `show` takes `--related` and `--linked-from`.
- `share` takes `--also` for more logins at once.

## 0.30.0

Tagged but never published: CI's dependency check stopped it over serde_json, and its changes shipped in 0.30.1.

## 0.29.0

The server is the same as 0.28.1, so updating it is optional. Logins that sign in without a password are item format 8, which servers have stored since 0.27.0; with an older server, 0.29.0 apps don't offer it and say to update the server. Apps from 0.27.0 to 0.28.1 show such a login as one without a password and keep how it signs in when they save it; apps before 0.27.0 leave it out, saying a newer Keystead saved it.

**Mac app**

- A login can say how it signs in when it has no password. While editing, Sign in with, under the URL, picks Password, as before, Code or Link by Email, or an account elsewhere: Google, Apple, Microsoft, GitHub, or Other Account… for any other, such as your company's. The Username row then becomes Account (or Code or link sent to), and the password goes.
- A short pop-up links the login that holds that mailbox or account, if it's in Keystead. It offers only logins that can: those on a mail service's site (Gmail, Outlook, iCloud, Fastmail, Proton…) or at a mail. or webmail. address, or on the account's own sites, with the address you typed, each with its tile and address. Choose Another Login… opens a sheet to search them all.
- The login's page says "Sign in with Google" or "Code or link sent to" with the address, which a click copies, and a row that opens the linked login. When that's a login you can't open, the page says so, and who can help.
- The linked login lists, under Used to sign in to, every login of yours that signs in through it: what's behind it when its password changes or someone leaves.
- Lists, the menu bar panel and quick search say how such a login signs in on its second line ("Google · ops@example.com", "By email · ops@example.com"), and the list, the panel and the login's page mark its tile with a badge: a link for an account, an envelope for email.
- Return, a click or ⌘C copies its username, as it has no password, instead of emptying the clipboard; Copy Password is greyed out, and the panel shows no password button. Password Health and To Change leave such logins out, while the login they sign in through stays on them. History shows how each version signed in.

**CLI**

- `add` and `edit` take `--sign-in` (`email`, `google`, `apple`, `microsoft`, `github`, or any other account's name) and `--sign-in-login`, the login that holds the mailbox or account. `ls` shows how a login signs in after its username, and `show` says why there's no password to print.

## 0.28.1

Only the Mac app changes. The server and the CLI are the same as 0.28.0, so updating them is optional.

**Mac app**

- The menu bar panel: your picture, name and server head it, over the standard search field. Before anything is typed, the logins you copied lately come first (kept until Keystead quits), then the rest.
- In the panel, the arrows or the pointer pick a login, which shows buttons to copy its username, password or one-time code. Return copies its password, Shift-Return its username and Option-Return its code, as in quick search, and a right-click has all three with Open in Keystead. Just after a copy, the row says so, with the seconds until the clipboard clears.
- Locked, on a Mac that unlocks with a Keystead password, the panel now has the password field, and Use Touch ID when it's set up; before, it showed an Unlock with Touch ID button that did nothing visible without Touch ID.
- The panel no longer loses its footer after a search: it keeps to a third of the screen's height, as SwiftUI keeps menu bar panels, and its list scrolls past that.

## 0.28.0

Update the server first, then the apps. People can now give themselves a picture that everyone in the team sees, which only a 0.28.0 server keeps; until yours is, 0.28.0 apps don't offer it. Logins are unchanged, so apps before 0.28.0 keep working with a 0.28.0 server; they just show initials.

**Mac app**

- Your picture: click your picture in the sidebar (or on your page in People, or in Settings › Account) for a popover. Drop or paste a picture on the round well, choose one from a file, use your Mac's own picture, or remove it for your initials again. Everyone in the team sees it beside your name, in People, groups and sharing, and on your lock screen. Each picture is signed with its owner's keys and checked against the team directory before it shows, so the server can't put a picture on anyone.
- The lock screen is laid out as the Mac's login window: your picture and name, then Unlock with Touch ID or the password field, with "Keystead · your server" at the bottom. The window lets what's behind it show through, blurred, as Control Center does, right up to its top edge and on through Unlocking…. Your name, server and picture show before unlocking, right after launch too.
- Your own picture on a login's tile: the square in the tile popover takes a picture dropped or pasted on it, and Choose Image… picks one from a file, for sites that won't give their icon. For several logins at once, the Icon submenu has Paste Image, and the pane shown with several selected has the submenu in an Icon pull-down; a picture dragged onto that pane goes on all of them.
- Use Website Icon(s) is now Use Site Icon(s): it takes the icon another of your logins keeps for the site, your own picture included, or else fetches it. With an icon, the popover's Get from Website fetches a fresh copy; Get It Again, which it replaces, handed back the saved one instead.
- More sites give their icon: one that redirects elsewhere, as gmail.com does by way of mail.google.com, gets the icon of a site it passes through; a big home page is read in part rather than not at all; a bare address that gives nothing is tried again with www. (linkedin.com); and a subdomain without an icon takes its main site's, so status.example.com shows example.com's. The Public Suffix List says what the main site is, so a name such as alice.github.io never takes GitHub's.
- The login list shows a login's saved website icon, which only its page did before.

**Server**

- Keeps each person's picture as they signed it (`GET /v1/avatars`, `PUT /v1/avatar`) and says `avatars` in `/v1/health`. Removing someone from the team deletes theirs.

## 0.27.0

Update the server first, then the apps. A login can now keep its website's icon, which is a new login format that only a 0.27.0 server stores. Until yours is, 0.27.0 apps don't fetch icons and say to update it. Apps before 0.27.0 leave out logins with one, saying a newer Keystead saved them, so update everyone's apps before people start using website icons.

**Mac app**

- A login's tile can show its website's icon. While editing, click the tile: Use Website Icon, at the top of the popover, fetches the icon from the login's own site only, once, and keeps it in the login, encrypted, so everyone who has the login sees it without fetching. No icon service is asked, so nobody else learns which sites your logins are for. Another login for the same site takes it from one that has it. An icon that fills its square fills the tile; others show on white, as Safari shows its favourites. Get It Again fetches a fresh copy; picking a symbol, an emoji or the letter, or Reset, puts it away.
- An Icon submenu in the Login menu and the right-click menu, as Mail's Flag submenu, has Use Website Icons and Reset Icons for one login or all those selected; the pane shown with several selected has them too. Each site is fetched once, a few at a time, and each tile changes as its icon arrives, with a progress bar and Stop. Logins you can only view, without a website or already showing its icon are left as they are, and one note names any site that gave no icon.
- A tile's automatic colour comes from the website's whole host name, ignoring a leading "www.", rather than its last two parts, so "mail.google.com" and "accounts.google.com" get colours of their own. Some logins' automatic colours change.

**CLI**

- `keystead edit --website-icon` fetches the login's website icon the same way and keeps it in the login.

**Server**

- Stores logins in format 8, the format of a login with a website icon, and says `item_format` 8 in `/v1/health`.

From format 8, a login also keeps any fields it doesn't know, so fields that later apps add survive older apps' saves without another new format (see docs/format.md).

## 0.26.0

Update the server first, then the apps. A login's tile can now have a colour and a symbol or emoji of its own, which is a new login format that only a 0.26.0 server stores. Until yours is, 0.26.0 apps don't let a tile be changed. Apps before 0.26.0 leave out logins with one, saying a newer Keystead saved them, so update everyone's apps before people start choosing them.

**Mac app**

- A login's tile can have a colour and an icon of its own. While editing, click the tile beside the name: a popover, as Reminders chooses a list's icon, offers twelve colours (Automatic, picked from the website as before, first), then the letter, one of 39 symbols or an emoji from the Mac's emoji picker; Reset goes back to the default. Everyone who has the login sees it, wherever its tile shows. History lists "icon" when it changes.

**CLI**

- `keystead add` and `keystead edit` take `--color` and `--icon`, such as `--color indigo --icon database`, or `--icon` with an emoji; empty goes back to the default.

**Server**

- Stores logins in format 7, the format of a login whose tile has a colour or icon, and says `item_format` 7 in `/v1/health`.

A login keeps the colour and symbol as names every Keystead app knows, not anything of the Mac's own, so apps on other systems can show the same choice their own way (see "A tile's colour and icon" in docs/format.md).

## 0.25.1

Only the Mac app changes. The server and the CLI are the same as 0.25.0, so updating them is optional.

**Mac app**

- A login's toolbar has History, Move To and Delete as buttons beside Edit and Share, each one click away, instead of in a More menu. With several logins selected, Move To and Delete take them all.
- Move To opens a panel over the window, as MailMate files a message: type a few letters of a folder's name and the best match is picked ("pd" finds "Production / Databases" by its words' first letters), then Return moves the logins there. It moves them as dragging onto a folder does: at once, asking first only when that changes who has them besides you.
- The Login menu and a login's right-click menu have the same items, in the same order, greyed out the same way; the right-click menu gains History. Login › Move To was greyed out with one login selected; it works again.
- History shows a login's versions beside the one picked, as 1Password's item history does: when each was saved, by whom and what it changed on the left, and every field of the one picked on the right, hidden as on the login's page, with what that version changed marked and scrolled into view. One Restore This Version button acts on it, shows that it's under way, and closes History once it's done.
- File › Import from Passbolt or KeePass… is Import Logins…, beside Export Logins…; the Open panel says which files it takes.

## 0.25.0

Update the server first, then the apps. A login can now give its password a name of its own, such as Passcode or PIN, which is a new login format that only a 0.25.0 server stores. Until yours is, 0.25.0 apps grey out the name. Apps before 0.25.0 leave out logins with one, saying a newer Keystead saved them, so update everyone's apps before people start naming passwords.

**Mac app**

- A login can call its password something else: while editing, the password row's label is a menu, as Contacts labels a phone number, with Password, Passcode, Passphrase, PIN, and Custom… for any other name. The login's page, Login › Copy Passcode and the right-click menu, the notice after copying, the warning card and quick search's hint then use that name. It's still the login's password: Return copies it, Password Health checks it and To Change tracks it.

**CLI**

- `keystead add` and `keystead edit` take `--password-name`, such as `--password-name Passphrase`; `--password-name ""` makes it Password again. `keystead history` lists "password's name" when it changes.

**Server**

- Stores logins in format 6, the format of a login whose password has a name, and says `item_format` 6 in `/v1/health`.

## 0.24.0

Update the server and the apps in any order. The server adds one thing: keeping each person's own settings for all their devices, sealed so it can't read them, which for now holds the Password Health warnings they ignore. With an older server, the new apps keep ignored warnings on that Mac and say so. The deploy folder gains backup and restore scripts.

**Mac app**

- Logins are edited in place on their page instead of in a sheet, as Passwords and Contacts edit: each field stays where it is, in the order the login shows them, and nothing on the page moves. Cancel and Save sit beside the login's name. Clicking another login or sidebar row with changes asks whether to save them, as a document's window does on closing.
- New Login adds the login in place, in the folder shown, as Contacts adds a card: a "New Login" row at the top of the list, with the same page editing uses.
- A login can have no password, for sign-ins with an emailed code or a passkey. An empty password reads "No password", and empty notes "No notes".
- Notes and description grow with their text, so the mouse wheel scrolls the page instead of getting stuck in them. Return starts a new line in them, and typed quotes and dashes stay as typed. URL now comes first in a login, before the username.
- The one-time code row edits only the code's secret, keeping a QR code's other settings.
- Generate's arrow opens a menu of password lengths (8 to 256) and whether digits and symbols go in; the choice is kept on that Mac. A generated password stays hidden until its eye shows it.
- Drag logins from the list onto a folder or No Folder in the sidebar to move them, as messages onto a mailbox in Mail. A drop asks first only when it changes who has the logins besides you. They move at once, with a spinner until the server has them there.
- ⌘F searches all logins, wherever it's started, unless a sidebar row is picked while searching. Escape, wherever the focus is, goes back to where you started.
- Each sidebar row keeps its list scrolled where it was left, and its selection. Clicking blank space in a list no longer clears the selection, as in Mail.
- Recently Deleted takes ⌘-click, ⇧-click and ⌘A, to recover or delete several logins at once, with progress and Stop. Bring Back is now Recover, and History's Bring Back… is Restore….
- Deleting several logins lists them, each with its folder, and shows how many have gone. A level left by older imports (a folder name holding only folders) has the full folder menu.
- In the main list, Shift-Return copies the username and Option-Return the one-time code, as in quick search. Each copy says what it copied, in place of the last notice. Quick search's key hints line up, with Escape shown as ⎋.
- What's wrong with a password shows at the top of the login's page, wherever it's opened: one card for To Change and Password Health, with each login that has the same password a link to it. Password Health's rows keep their username and folder, with what's wrong on the name's line, and logins with the same name are told apart: "Same as GitHub (Work)". Password Health opens at once, checking again behind it.
- Ignore Password Health warnings you can't act on, such as a PIN that can only be six digits: Ignore on the login's card. Ignored logins leave the list and its count, for "N Ignored" folded at its end, and their page says what's ignored, with Stop Ignoring. A new kind of problem shows again. What you ignore is yours alone and follows you to each of your Macs with a 0.24.0 server.
- Setting up, joining, adding a Mac and recovering ask how to unlock Keystead in a step of their own: Touch ID or the Mac password, or a Keystead password, so a Mac used over a remote connection is never asked for the Mac password. Each setup page's first field takes the focus.
- The lock screen's password field is the standard large field, with its arrow at the end.
- Importing shows progress with Stop, and its preview is laid out like Delete Folder's, the folders in a box of their own. A wrong passphrase for a Passbolt export shakes the sheet instead of showing "Padding error".
- The sidebar sets off you, Sync and Lock with a line and a slightly darker shade, and folders that don't all fit no longer run under them. The toolbar search field's text lines up with its magnifier.

**CLI**

- `keystead health` lists ignored logins apart. `keystead health ignore <login>` stops warning about what's wrong with a login's password now, on each of your devices, and `keystead health unignore <login>` warns about it again.
- `keystead add` asks "Password (Return for none):".

**Server**

- `GET /v1/settings` and `PUT /v1/settings`: each person's settings, sealed with their personal key and bound to them and the version, so the server keeps them for all their devices without reading them. A save based on an older version answers 409. `/v1/health` says `settings`. Removing someone from the team deletes theirs.

**Deploying**

- `deploy/backup.sh` backs up the database, stopping the server for the second or so the copy takes, into a folder of its own with the `compose.yaml` and `.env` the server ran with; `--keep N` keeps the newest N, for cron. `deploy/restore.sh` puts back only the database, keeping the one it replaces. The guide's Backups section uses them.

## 0.23.0

Update the server and the apps in any order. The server adds one thing: deleting many logins in Recently Deleted for good in one request. Older apps don't use it, and new apps work with older servers, one login at a time.

**Mac app**

- Deleting several folders at once: ⌘-click or ⇧-click folders in the sidebar to select them together, as in Mail. The list shows their logins together, and right-clicking one of them offers Delete 2 Folders…, which asks once for all of them, with the folders inside them as for one.
- Deleting a folder with many logins shows a progress bar with how many have gone, instead of only a spinner.
- Delete All in Recently Deleted shows a sheet with its progress and Stop, as Finder's Empty Trash does, and logins leave the list as they go. With a 0.23.0 server it deletes a hundred logins per request instead of one, so it's much faster.
- A folder that holds only folders, as Passbolt's can, couldn't be selected or take a login after importing: the import made only the folders with logins in them. Imports now make every level a folder. A level an older import left now opens like a folder, and adding a login or a folder inside it, or moving a login there, makes it a folder of yours first.

**CLI**

- `keystead folder delete` takes several folders: `keystead folder delete Old Staging`.
- Adding a login or a folder inside a level an older import left makes it a folder first, as in the Mac app.

**Server**

- `POST /v1/deleted/purge`: deletes up to 500 logins in Recently Deleted for good in one transaction, each checked as `DELETE /v1/deleted/{id}` is, all or none.

## 0.22.1

Only the Mac app changes. The server and the CLI are the same as 0.22.0, so updating them is optional.

**Mac app**

- A wrong Keystead password works as the Mac's login window and password prompts do: the field shakes and clears, with no error message, and VoiceOver says "Wrong password". The password dialog (for exporting, your Recovery Kit and so on) shakes and stays open until the password is right or you cancel it.
- The lock screen's password field looks like the login window's: one rounded field with its arrow button inside, and a spinner in the arrow's place while the password is checked.
- A Mac that switched to a Keystead password, or changed it, while Keystead was locked kept its old sign-in key, so macOS went on asking for the Mac password whenever Keystead signed in. Now the next unlock with the Keystead password swaps in the new key, and tries again at each unlock if the server is out of reach or older than 0.22.0.
- Folders start collapsed in the sidebar, as Finder's do, so an import's or a new Mac's many folders don't fill it. What you open stays open after relaunching; what you collapsed before is forgotten once. Showing a folder, such as one just made inside another, opens the folders above it.

## 0.22.0

Update the server first, then the apps. The server only adds what a Mac needs to stop asking for the Mac password when it unlocks with a Keystead password; older apps work with it as before.

**Mac app**

- Unlock with a Keystead password instead of the Mac password: Settings › Security › Use a Keystead Password…. Remote-access apps can type the Mac password for you, so anyone in control of the computer you connect from could unlock Keystead with it. With a Keystead password, the Mac password opens nothing: Touch ID unlocks at the Mac, and the Keystead password over a remote connection or on a Mac without Touch ID. Exporting, your Recovery Kit, sending your account to a new device and signing out ask the same way. The account secret is wrapped to Secure Enclave keys that only Touch ID or the password opens (Apple's application password, which the Secure Enclave itself checks). Nothing about your account changes, and your Recovery Kit stays valid. It's per Mac, and Use Mac Password Instead… goes back.
- The first time, the Mac also gets a new sign-in key that the same unlock opens, so signing in to your team's server never asks for the Mac password. The server swaps it in only with your account's signature. With a server before 0.22.0, the old key stays and macOS asks for the Mac password whenever Keystead signs in: update the server, then change the Keystead password.

**Server**

- `PUT /v1/devices/key`: a device that's signed in registers a new sign-in key, with its account's signature over the device and the key, so a session token alone can't.

## 0.21.1

Only the apps and the CLI change. The server is the same as 0.21.0, so updating it is optional.

**Deleting folders**

- A deleted folder's logins go to Recently Deleted now, instead of being gone for good. Before deleting the folder, Keystead saves each login as yours and deletes it as any login is, so you can bring it back for 30 days; brought back, it's yours alone, without the folder or the people who had it. Only logins this Mac can't open, saved by a newer Keystead, still go for good, and the confirmation says so when there are any.
- Mac app: the confirmation gives counts and lists the folders inside by their names under the one you're deleting, each with its logins, in a box that scrolls, instead of one long sentence. A checkbox deletes the folders inside that you manage too, the deepest first; the Delete button says how many folders and logins go. In the CLI, `folder delete` takes `--with-inside`.

## 0.21.0

Update the server first, then the apps. Custom fields and descriptions need a 0.21.0 server: until yours is, a 0.21.0 app says so when saving one, and imports put them into the notes as before. Apps before 0.21.0 leave out logins that have them, saying a newer Keystead saved them, so update everyone's apps before people start using them.

**Logins**

- Custom fields: a login can keep fields of its own, such as a PIN or a recovery code. Each value is hidden like the password, with the same buttons to show it and to copy it, cleared from the clipboard after 30 seconds. Imports bring Passbolt's custom fields, and other KeePass fields, in as custom fields instead of into the notes, and exports write them back as protected KeePass fields. In the CLI, `add` and `edit` take `--field NAME`, which asks for the value hidden, `edit` takes `--remove-field NAME`, and `show` takes `--field NAME` and `--fields`.
- A description: what a login is for, in a few words, as in Passbolt. It shows without asking and search finds it, like the name, so secrets belong in the notes, which stay hidden. `--description` in the CLI. A Passbolt export can't bring descriptions in: its one notes field holds the encrypted Note when there is one, so it still goes into the notes.
- Several logins can be deleted at once. In the Mac app, select them with ⌘-click, ⇧-click or ⌘A, then press Delete, or use the right-click menu, Login › Delete N Logins… or the button in the details; logins you can only view stay. In the CLI, `rm` takes several names. With a 0.19.0 server they're deleted a batch at a time.
- Logins with custom fields or a description are item format 5.

**Mac app**

- Folders you collapse in the sidebar stay collapsed after relaunching, including levels that only hold folders, as imports make. Keystead keeps folder IDs for this, never their names, which are encrypted.
- No Folder, after your folders, lists your logins that aren't in one.

**Server setup**

- The deploy guide's optional Authenticated Origin Pulls uses Cloudflare's per-hostname option now, and says how to move a zone-level setup over.

## 0.20.3

Only the apps and the CLI change. The server is the same as 0.20.2, so updating it is optional.

**Importing**

- Passbolt's KeePass exports now import, where they failed with "Cannot parse color" and then with "range end index 8 out of range for slice of length 0". Keystead's KeePass reader now leaves out a color it can't read, as KeePassXC does, and reads an empty time, such as the expiry of a login that doesn't expire, as a missing one. If the reader fails on a file some other way, Keystead says it couldn't read the file instead of passing on the reader's own message.
- Mac app: File › Import from Passbolt or KeePass… shows the Open panel first, then asks only for the file's passphrase. The passphrase field empties each time you press Open, ready to type again after a wrong one.
- Building from source fetches the KeePass reader (keepass 0.18.2 with the two fixes) from GitHub, at elquimista/keepass-rs, until a release of it has them.

## 0.20.2

Update the server and the apps in any order. 0.20.1 was never published, so its changes come with this release.

**Security**

- The Curve25519 and Ed25519 libraries are updated (curve25519-dalek 5.1.0, ed25519-dalek 3), for RUSTSEC-2026-0620: curve25519-dalek's AVX-512 code could compute some results wrong. Keystead's builds never used that code, which needs a nightly compiler or AVX-512 turned on when building, so nothing was affected; the update keeps CI's dependency check clean. Nothing stored changes: keys, logins and sign-in signatures made by 0.19.0 still open and verify.

**Mac app**

- The setup code, the 24 recovery words and one-time codes now show in the Mac's usual font instead of a monospaced one, as Mac apps show codes like these. One-time codes keep digits of equal width, so a new code doesn't shift. Invite and command lines, fingerprints and passwords stay monospaced.
- The owner's fingerprint field on the Recover page shows a sample fingerprint, and the note below it says the fingerprint is on your Recovery Kit.

## 0.20.1

Not published: CI's dependency check found a new advisory first. 0.20.2 has its changes.

## 0.20.0

Update the server and the apps in any order. People joining with an invite line from a 0.20.0 app need Keystead 0.20.0 or later; an older app says the fingerprint doesn't match.

**Security**

- Until the owner approves an account, the server refuses its saves: no logins, not even its own, and no folders. An invite line can leak, and whoever has it shouldn't be able to store things on your server; with an invite's key, the owner's Keystead approves an honest joiner within minutes. Older apps are told why when they try.
- Fingerprints are longer: 128 bits, in eight groups, from the same calculation, so the first five groups are the fingerprint earlier versions show, and people on different versions can still compare them. One from before, on a Recovery Kit you printed or read out by an older app, still works. Invite, new-device and recovery lines made by 0.20.0 carry the longer one, so joining with them takes Keystead 0.20.0 or later; an older one says the fingerprint doesn't match.
- The encryption and database libraries are updated (hpke 0.15, p256 0.14, and sqlx 0.9 with a newer SQLite), which clears the two advisories that CI's dependency check allowed in 0.19.0. Nothing stored changes: a test checks that keys, logins and sign-in signatures made by 0.19.0 still open and verify, and a server's database from 0.16.0 opens and updates as before. Building from source takes Rust 1.94 or later.

## 0.19.0

Update the server and the apps in any order; each works with the other on an older version, without the new savings. Copy the new `deploy/keystead.nginx.conf` over yours, and `git pull` for the new `deploy/compose.yaml`, as in "Updating to 0.19.0" in `deploy/README.md`.

**Security**

- An error about a login whose content doesn't read right says where, but no longer quotes what it says, so its content never shows up in a message.
- Importing a KeePass file refuses one that asks for more than 1 GB of memory, or hours of work, to open, before trying; a file made to harm could otherwise stall or crash Keystead. KeePassXC's and Keystead's own exports are far inside that.
- The apps read at most 4 MB of a server's error answer, so a server can't make them read without end.
- In the CLI, `--otp -` asks for a one-time code setup instead of taking it in the command, where others on the computer could see it in `ps` and it stayed in your shell's history; a setup code can be left out to be asked for too. Passphrases and recovery words are wiped from memory once used, and so is the account secret the Mac app hands to Keystead's core.
- A server that says it has no groups no longer makes the next save of a login drop its groups' copies; the groups stay as they were.
- Mac app: if the screen locks or the Mac sleeps while Keystead is unlocking, it locks again as soon as unlocking finishes; and a click after the time without using it is up locks it, rather than counting as use. Locking also forgets your name and what was selected.
- Mac app: a revealed password or notes hide again a minute after they were shown.
- Mac app: invite, new-device and recovery lines are copied the way passwords are: to this Mac only, hidden from clipboard managers, and cleared after 30 seconds.
- Mac app: launch arguments no longer change the auto-lock time or put an update notice up, and the update's link is checked again before Keystead opens it.

**Speed**

- Saves no longer wait while the server tidies Recently Deleted: what logins deleted over 30 days ago kept is forgotten once an hour instead, and the list is read without holding up anyone's saves. With 30,000 logins, that's about 60 ms off every save, and a list that kept everyone's saves waiting about 100 ms now takes about 6 ms and keeps nobody waiting.
- New indexes for what saves and syncs look up, such as a login's people and a folder's members. The server adds them on its own when it starts.
- The Mac app fetches Recently Deleted when you open it, rather than after every sync.
- Copying a password or one-time code in the Mac app no longer waits for a sync in progress: the sync waits on the server without holding up the logins on your Mac. A server that can't be reached says so after 10 seconds rather than 30.
- A sync that brings nothing new downloads almost nothing: the server says which lists (people, groups, passwords to change, your roles) haven't changed instead of sending them again, and Keystead doesn't check them all over again. For someone on a 300-person team, each such sync went from about 90 KB to under 1 KB, and the work on the Mac from about 10 ms to under 3. It takes the server and the app or CLI on 0.19.0; either one alone works as before.
- Imports no longer slow down as you have more logins: the server now checks only who can reach the login being saved, rather than everything each of them can reach, and an import sends its logins 200 at a time instead of one request each. Importing into an account that already has 2,000 of its own logins went from about 3 ms a login to about a third of a millisecond, and saving a login shared with a 100-person group from about 60 ms to 25. Batches take the server and the app or CLI on 0.19.0; with an older server, an import sends one request a login as before.
- Password Health remembers which passwords it found weak, for each version of a login, so checking again only scores the ones that changed: with 20,000 logins, from about 6 seconds each time to a fifth of a second after the first. Only whether each is weak is kept, in memory, never the password. While it scores, the Mac app can still copy passwords.
- Moving a login, group actions and saving a login with a one-time code no longer open a new connection to ask the server what it can do; Keystead asks at most every five minutes.
- The server reads its database through a memory map, with a bigger cache and two connections kept ready, which makes its heavier reads up to about three times faster.
- A sync that brings nothing new no longer rewrites the copy of your logins on your Mac (with 30,000 logins, about 30 MB every five minutes); the CLI's likewise. When something changes, the file is a fifth smaller than before.

**Deployment**

- `deploy/compose.yaml` runs the server with a read-only file system (it writes only its database, in the volume), no Linux capabilities and no way to gain any, and won't start without `KEYSTEAD_VERSION` in `.env` rather than run whatever is newest. The `git pull` in the guide's update steps brings it. The server image is built from base images pinned by digest, with a pinned Rust.
- `deploy/keystead.nginx.conf` refuses requests for any domain name but yours, so another Cloudflare customer can't reach your server, past your Cloudflare rules, by pointing their own domain at it. It also keeps its connections to the server open between requests, and lets Cloudflare resume TLS sessions. Copy it over yours as in step 3 of `deploy/README.md`; nothing else changes. The guide also covers Authenticated Origin Pulls with a certificate of your own, which closes the rest of that gap.

## 0.18.0

Update the server and the apps in any order; older apps keep working with a 0.18.0 server. People joining with a new invite need Keystead 0.18.0.

**Security**

- Turning escrow off is now the last word: your app remembers it, and doesn't take your earlier agreement if the server shows it again. Turning escrow on again later works as before. Needs the server and the app on 0.18.0.
- The server refuses an agreement to escrow that was already used, as from a copied session.
- Once someone has turned escrow on with 0.18.0, their older apps show it as off and can't turn it on again; they're told to update.
- An account has at most ten devices. Adding another from a device you have says to remove one you no longer use first; a Recovery Kit still brings your account back, in place of your oldest device.
- Keystead connects only to `https://` servers when setting up, joining, recovering or adding a device; `http://` works only for a server on the same computer, so nobody on the network can read or change what it sends. Macs and CLIs already set up with an `http://` address keep it, and warn that it isn't private.
- Server certificates are checked by the operating system, as browsers do: a certificate from your company's own authority works once your Mac trusts it, so a self-hosted server doesn't need `http://`.
- On a Mac, the CLI keeps your account secret and its sign-in key in the login Keychain instead of a plain file; an existing setup moves over the next time you run a command. The first run of a newly built `keystead` may ask to use them: choose Always Allow. Elsewhere they stay in `device.json`, readable only by you.

**Invites**

- No more reading out fingerprints to join. An invite line now carries a key that never reaches the server; joining with it proves the new account's keys are theirs, and the owner's Keystead approves them on its own the next time it syncs. While invites are waiting, the owner's Mac app syncs every minute.
- If the keys on the server don't match the invite, the owner's Keystead says so and leaves them waiting: approve them only if the fingerprint they read out matches. Fingerprints stay under People for anyone who wants to compare.
- Joining with a new invite line takes Keystead 0.18.0 or later; older apps can't read it. Invites made with an older server, or before updating, work as before, with a fingerprint check.

**Fixes**

- The CLI no longer refuses an invite, new-device or recovery line whose token starts with a dash, as about one in 64 did.

## 0.17.0

Update the server first, then every app and CLI soon after, starting with the owner and the folders' managers.

**Security**

- What each person may do in a folder (view, edit, manage) is now signed by its managers, and apps go by that rather than the server's word. A change by someone who only views a folder is ignored. The first time a folder's manager opens 0.17.0, the app signs the folder's roles as they are.
- Apps keep the newest copy they have seen of every login, folder and group, and say so if the server sends an older one.
- Apps before 0.17.0 keep reading and editing, but can't share a folder whose roles are signed, change a role in it, or remove from the team someone who is a folder's only manager; the server tells them to update.

**Fixes**

- A new device's first sync, and a big folder shared with someone, no longer fail past about 10 MB: they arrive in parts.
- After a server is restored from a backup, apps warn, pick up what changes from then on, and saving a login again puts it past what anyone saw. See Backups in `deploy/README.md`.

## 0.16.0

Update the server first, then the apps. Older apps keep working with a 0.16.0 server.

**Server**

- Invites work once, for seven days, and the owner can revoke one nobody has used. Invites made before the update run out seven days after it.
- A device keeps at most eight sessions and four waiting sign-in challenges, so one device can't make the server hold more and more.
- Joining, recovery and setup check their token before queueing to write, so bad tokens don't hold up saves.
- The setup code works for a day. After that, restarting a server nobody has claimed prints a new one.
- `deploy/keystead.nginx.conf` now limits requests per client address. Copy it over yours, as in step 3 of the deployment guide.

**Apps and CLI**

- People lists who has been invited and hasn't joined yet, with Revoke Invite. In the CLI: `keystead invites` and `keystead invites revoke <ID>`.
- With a server older than 0.16.0, invites work as before, and revoking says to update the server. 
