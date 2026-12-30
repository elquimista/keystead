---
title: Copying and quick search
description: How Keystead copies passwords and clears them after 30 seconds, quick search over any app, the menu bar and notification area panels, and every keyboard shortcut on Mac and Windows.
---

# Copying and quick search

Most of the time, Keystead is a search and a copy: find the login, copy its password, paste it where you were. Everything here is built for that.

## Copying a password

On a Mac, double-click a login, or press <kbd>Return</kbd> or <kbd>⌘</kbd><kbd>C</kbd>. On Windows, double-click it, or press <kbd>Enter</kbd> or <kbd>Ctrl</kbd><kbd>C</kbd>. Each row of a login's page has its own copy button too.

A copied password:

- **stays on this computer.** On a Mac it never goes to your other devices through Universal Clipboard, and is marked as concealed for clipboard managers. On Windows it's left out of clipboard history (<kbd>Win</kbd><kbd>V</kbd>) and isn't synced to your other devices.
- **is cleared after 30 seconds**, if it's still on the clipboard. On a Mac, what was there before you copied comes back. Locking Keystead because you stepped away clears it at once.
- **says so.** A notice at the window's foot names what was copied, and the panels count down the seconds until it clears. If a login has nothing of the kind, such as one saved without a password, it says that instead, and the clipboard keeps what it held.

One-time codes and hidden custom fields copy the same way. Usernames, websites and fields that aren't secret copy as they are.

!shot mac-panel | Keystead's menu bar panel with Bank picked and "Password copied · clears in 29 s" | The menu bar panel, just after copying: the row says so, and counts down.

## Quick search

Press <kbd>⇧</kbd><kbd>⌘</kbd><kbd>Space</kbd> on a Mac, or <kbd>Ctrl</kbd><kbd>Shift</kbd><kbd>Space</kbd> on Windows, over any app. Type a few letters, pick with the arrows, and press <kbd>Return</kbd>: the password is copied and quick search closes, so the app you were in is still in front, ready to paste into. With nothing to copy, it stays open, with the alert sound.

- **Before you type**, the logins you copied lately come first, under Recent, so <kbd>Return</kbd> copies the last one again.
- **Letters spread out find a login too**: "gacc" finds *Google account*. Logins with every word as typed come first, closest first, then scattered letters, then a word that runs on from the site into the account, as people type them: "payoneer007" finds *payo-007* at *login.payoneer.com*.
- **Locked**, it unlocks in place, with Touch ID, Windows Hello or your Keystead password, without bringing Keystead's window to the front.
- Another shortcut, or none: **Settings › General** on a Mac (<kbd>⌥</kbd><kbd>⌘</kbd><kbd>K</kbd> or <kbd>⌃</kbd><kbd>⌥</kbd><kbd>⌘</kbd><kbd>K</kbd>), the account page's General section on Windows (<kbd>Ctrl</kbd><kbd>Alt</kbd><kbd>K</kbd> or <kbd>Ctrl</kbd><kbd>Alt</kbd><kbd>Shift</kbd><kbd>K</kbd>).

!pair mac-quicksearch win-quicksearch | Keystead's quick search on a Mac: a search field over a list of logins, and the keys for copying each field | Keystead's quick search on Windows, with "aws" typed and AWS root found, and the keys for copying each field | Quick search, over any app. The hints at its foot say which key copies what.

The main window's search and the panels search the same way.

## The menu bar and the notification area

Keystead's icon in the Mac's menu bar, or by the Windows clock, opens a small panel to search and copy without the window. Your picture, name and server head it. Pick a login with the arrows or the pointer for buttons that copy its username, password or one-time code; click a login to copy its password, or right-click for every field. Each copy closes the panel.

On Windows, closing the window keeps Keystead running by the clock, so the panel and quick search keep working.

## Every shortcut

### In quick search and the panels

| | Mac | Windows |
| --- | --- | --- |
| Open quick search | <kbd>⇧</kbd><kbd>⌘</kbd><kbd>Space</kbd> | <kbd>Ctrl</kbd><kbd>Shift</kbd><kbd>Space</kbd> |
| Copy the password | <kbd>Return</kbd> | <kbd>Enter</kbd> or <kbd>Ctrl</kbd><kbd>C</kbd> |
| Copy the username | <kbd>⇧</kbd><kbd>Return</kbd> | <kbd>Shift</kbd><kbd>Enter</kbd> or <kbd>Ctrl</kbd><kbd>B</kbd> |
| Copy the one-time code | <kbd>⌥</kbd><kbd>Return</kbd> | <kbd>Alt</kbd><kbd>Enter</kbd> or <kbd>Ctrl</kbd><kbd>T</kbd> |
| Copy the field it was found by | <kbd>⌘</kbd><kbd>Return</kbd> | <kbd>Ctrl</kbd><kbd>Enter</kbd> |
| Copy the website | <kbd>⇧</kbd><kbd>⌘</kbd><kbd>Return</kbd> | <kbd>Ctrl</kbd><kbd>Shift</kbd><kbd>Enter</kbd> or <kbd>Ctrl</kbd><kbd>Shift</kbd><kbd>U</kbd> |
| Close | <kbd>Esc</kbd> | <kbd>Esc</kbd> |

### In the main window

| | Mac | Windows |
| --- | --- | --- |
| Copy the password | <kbd>⌘</kbd><kbd>C</kbd> or <kbd>Return</kbd> | <kbd>Ctrl</kbd><kbd>C</kbd> or <kbd>Enter</kbd> |
| Copy the username | <kbd>⇧</kbd><kbd>⌘</kbd><kbd>C</kbd> | <kbd>Ctrl</kbd><kbd>B</kbd> or <kbd>Shift</kbd><kbd>Enter</kbd> |
| Copy the one-time code | <kbd>⌥</kbd><kbd>⌘</kbd><kbd>C</kbd> | <kbd>Ctrl</kbd><kbd>T</kbd> or <kbd>Alt</kbd><kbd>Enter</kbd> |
| Copy the website's address | <kbd>⇧</kbd><kbd>⌘</kbd><kbd>U</kbd> | <kbd>Ctrl</kbd><kbd>Shift</kbd><kbd>U</kbd> or <kbd>Ctrl</kbd><kbd>Shift</kbd><kbd>Enter</kbd> |
| Copy the field a search found it by | — | <kbd>Ctrl</kbd><kbd>Enter</kbd> |
| Open the website | — | <kbd>Ctrl</kbd><kbd>U</kbd> |
| Search | <kbd>⌘</kbd><kbd>F</kbd> | <kbd>Ctrl</kbd><kbd>F</kbd> |
| New login | <kbd>⌘</kbd><kbd>N</kbd> | <kbd>Ctrl</kbd><kbd>N</kbd> |
| Edit | <kbd>⌘</kbd><kbd>E</kbd> | <kbd>Ctrl</kbd><kbd>E</kbd> |
| Duplicate | <kbd>⌘</kbd><kbd>D</kbd> | <kbd>Ctrl</kbd><kbd>D</kbd> |
| Save, while editing | <kbd>Return</kbd> | <kbd>Ctrl</kbd><kbd>S</kbd> or <kbd>Enter</kbd> |
| History | <kbd>⌘</kbd><kbd>Y</kbd> | <kbd>Ctrl</kbd><kbd>H</kbd> |
| Back and Forward | <kbd>⌘</kbd><kbd>[</kbd> <kbd>⌘</kbd><kbd>]</kbd> | <kbd>Alt</kbd><kbd>←</kbd> <kbd>Alt</kbd><kbd>→</kbd> |
| Sync now | <kbd>⌘</kbd><kbd>R</kbd> | <kbd>F5</kbd> |
| Lock | <kbd>⇧</kbd><kbd>⌘</kbd><kbd>L</kbd> | <kbd>Ctrl</kbd><kbd>L</kbd> |
| Go to All Logins … Groups | <kbd>⌘</kbd><kbd>1</kbd> … <kbd>⌘</kbd><kbd>8</kbd> | <kbd>Ctrl</kbd><kbd>1</kbd> … <kbd>Ctrl</kbd><kbd>8</kbd> |

On Windows the shortcuts follow KeePass's, which Windows users of password managers know, and copy the same things in the window, quick search and the panel. <kbd>Enter</kbd>'s work in the window's list and its search.
