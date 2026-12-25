---
title: Folders, sharing and groups
nav: Folders, sharing and groups
description: Share whole folders or single logins in Keystead, with people or groups, as view, edit or manage; nest folders; move logins and folders; and let groups carry access to people who join later.
---

# Folders, sharing and groups

Keystead shares in three ways, which work together:

- **Folders** share many logins at once, with everyone who can open the folder.
- **Single logins** can be shared on their own, from a folder or not, without the rest of the folder.
- **Groups** stand for several people at once. Share with a group, and everyone in it has access, including people added later.

A login you add outside folders, or a folder you make, is **yours alone until you share it**.

## Roles

Everyone who can open a folder or a login has a role there:

| Role | Can |
| --- | --- |
| **View** | Open and copy what's there |
| **Edit** | Also add, change and delete logins, and see and restore their earlier versions |
| **Manage** | Also share, change people's roles, remove people, and rename, archive or delete the folder |

Anyone can leave a folder they're in. Whoever made a login outside folders always manages it.

Roles aren't just the server's word: in a folder they're signed by its managers, and on a login shared directly by whoever manages it. Apps go by those signatures, so a change made by someone who may only view is ignored, and the sync says so.

## Sharing a folder

::: tabs
@tab Mac
- **New Folder…** at the end of Folders in the sidebar makes one. **New Folder Inside…**, in a folder's right-click menu, makes one inside it, which starts out shared like its parent, or private.
- **Access…**, in a folder's right-click menu or the toolbar, lists who's in it with their roles. Its managers share it with a person or a group, change roles and remove people there.

@tab Windows
- The **+** by the Folders heading in the navigation pane (<kbd>Ctrl</kbd><kbd>Shift</kbd><kbd>N</kbd>) makes one. **New folder inside…**, in a folder's right-click menu, makes one inside it, starting out shared like its parent unless you untick that.
- **Share…** in a folder's right-click menu (**Access…** if you don't manage it) lists who's in it and its groups, with their roles, which its managers change or take away.

@tab Command line
```sh
keystead folder create Production
keystead folder share Production 3 --role view       # with user 3
keystead folder share Production --group Engineering --role edit
keystead folder members Production
keystead folder create Databases --inside Production  # "Production / Databases"
```
:::

Folders inside folders are named like "Production / Databases" and show nested. After it's made, each has its own access: sharing one never shares another.

!pair mac-access win-access | The Access sheet for a folder in Keystead for Mac, listing its members and their roles | The Share dialog for the Production folder in Keystead for Windows, listing its members and their roles | A folder's members, and as what.

## Sharing a single login

**Share…** (the toolbar or the right-click menu on a Mac; **Share** beside **Edit** on Windows) shares one login with an approved person or a group, without the rest of its folder. Select several logins to share them all at once: any you don't manage, or that the person already has, stay as they are, and the sheet says why.

!pair mac-share win-share | The Share sheet for a login in Keystead for Mac, choosing a person and a role | The Share dialog for GitHub in Keystead for Windows: with Jordan Lee, Can edit | Sharing one login, without the rest of its folder.

```sh
keystead share Bank 2 --role view
keystead share Bank 2 --also Mail --also VPN      # several at once
keystead unshare Bank 2
```

## Groups

The **owner** makes groups; a group's **managers** add and remove people, rename it and change its managers. Folders and logins are shared with a group as with a person, and reach everyone in it, including people added later.

- **Mac:** **Team › Groups** in the sidebar (<kbd>⌘</kbd><kbd>8</kbd>).
- **Windows:** **Groups** under Team in the navigation pane.
- **Command line:** `keystead group create Engineering 2 3`, then `keystead group add`, `remove`, `manager`, `rename`, `leave` and `delete`.

Taking someone out gives the group, and the folders shared with it, new keys, in the background. Deleting a group takes away what only the group gave its members.

## Moving logins and folders

**Move To…** (the toolbar's folder button, or the right-click menu), or drag logins onto a folder in the sidebar, as messages onto a mailbox in Mail. A move asks first when it changes who has the logins besides you, saying who gains and who loses them.

Whoever had a login only through its old folder loses it, and its password goes on their [To Change](/docs/team/leaving/#to-change) list. People and groups it's shared with directly keep it.

A folder you **manage** moves the same way: drag it onto another folder to put it inside, or onto the **Folders** heading to take it out to the top. The folders inside it that you manage go with it. Who can open each folder stays the same: moving one into a shared folder doesn't share it. Everyone who can open it sees it move, so the app asks first when that's anyone besides you. Archived folders stay where they are.

```sh
keystead folder move "Work / AWS" --into Clients
keystead folder move "Clients / AWS"              # out to the top
```

## Archiving

A login whose account is no longer in use, closed or blocked, can be **archived** rather than deleted: it's kept as it is, with its folder, sharing and history, but leaves the lists, search and quick search for everyone who has it, and shows under **Archive**. A whole folder can be archived too, with its logins and the folders inside it. **Unarchive** brings either back.

```sh
keystead archive "Old CRM" --reason "Account closed"
keystead folder archive "Old Agency" --reason "Contract ended"
```
