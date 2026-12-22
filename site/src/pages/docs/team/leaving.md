---
title: When someone leaves
description: Take someone out of a Keystead team, a folder or a group; how new keys protect what's saved afterwards, and how the To Change list tracks the passwords they could still know.
---

# When someone leaves

When someone leaves the team, a folder or a group, Keystead does two things: it gives what they lost **new keys**, and it lists the **passwords they could still know**, so they get changed.

## Taking someone out

| To take them out of… | Who | Mac | Windows | Command line |
| --- | --- | --- | --- | --- |
| The team | The owner | Under **People**, on their page | **People**, on their page | `keystead remove-user 3` |
| A folder | Its managers | The folder's **Access…** | The folder's **Share…** | `keystead folder remove Production 3` |
| A group | The owner and its managers | **Groups** | **Groups** | `keystead group remove Engineering 3` |
| A single login | Its managers | The login's **Share…** | The login's **Share** | `keystead unshare Bank 3` |

Removing someone from the team stops their devices working at once, and they lose every folder and login. Every app keeps the owner's signed removal, shares nothing with them again, and ignores any change they sign afterwards.

## New keys

Taking someone out of a folder or a group gives it a new key, so they can't read anything saved there afterwards: a manager's Keystead makes it on its next sync, in the background, and older logins still open for everyone who stays. Removing someone from the team does the same for every folder and group they were in. Nobody has to share anything again.

## To Change {#to-change}

New keys can't take back what someone already saw. So when someone loses access, Keystead lists the passwords they could see under **To Change**, for everyone who can change them, until a new password is saved:

- each such login shows a warning at the top of its page: who may still know the password, and since when;
- **Change Password** opens the login with its password ready to edit. Change it at the website first, then save it in Keystead: the login leaves the list;
- **Keep It** keeps the password as it is, for one that doesn't matter or can't be changed;
- **Keep All**, on the person's page, keeps everything they could see, for someone who only moved teams.

!pair mac-tochange win-tochange | A login's page in Keystead for Mac with a warning that Pat may still know its password, and Change Password, Keep It and Ignore buttons | AWS root's page in Keystead for Windows with a warning that Pat Morgan may still know its password, and Change password, Keep it and Ignore | A login on To Change. The same warning shows what Password Health found.

```sh
keystead to-change                       # who lost access, and which passwords they could see
keystead edit "AWS root"                 # a new password takes it off the list
keystead to-change dismiss Bank          # keep a password as it is
keystead to-change dismiss --user 3      # everything user 3 could see, if they only moved teams
```

## A lost or stolen computer

If someone loses a computer but not their account, they remove that device from their account, from another device: see [Devices](/docs/account/devices/#removing-a-lost-device). Its sessions end at once.

If they've lost every device and their Recovery Kit too, the owner can help them back in: see [Recovering with the owner's help](/docs/account/recovery-kit/#recovering-with-the-owners-help).
