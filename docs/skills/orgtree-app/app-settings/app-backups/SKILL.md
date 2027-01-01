---
name: orgtree-app-backups
description: "Explain App settings > Backups: where backups go, what is in them, restoring everything, the database or single files, and going back after an update."
---

Up: [orgtree-app-settings](../SKILL.md)

# Backups

Orgtree saves its whole data folder to a folder the user chooses, once a night and on a button, while it and the agents keep working. Backups run at lowered CPU and disk priority (and throttle with brief pauses between reads while the computer is busy) so ordinary work can continue. After the first one, only what changed is stored again. Everything is encrypted. Nothing is saved until the user has chosen a place in App settings > **Backups**.

Agents explain these controls; the user operates them. An agent with the Org-modifying tools can start a backup and read the state with `orgtree_backup` (`orgtree-tool-backup`, orgtree-working › runtime), and nothing more. The tab isn't there in a window of an organization on a remote engine.

## Setting it up

**Place** suggests the internal disk with the most free space that holds neither the data nor Windows. The user can choose another folder, also on a network drive. On the disk with the data, a warning stays: if that disk fails, the backups are gone too.

Orgtree then shows the **recovery key** once. It opens the backups on another computer, so it belongs somewhere else than on this one, such as a password manager. **Show…** displays it again later. A folder that already has backups asks for their key. If that is another key than the one in use, Orgtree asks once more, and **Show…** then lists the earlier key too.

| Row | What it does |
| --- | --- |
| **Back up now…** | Asks which organizations' files to save, with their sizes, and remembers the choice. **Stop** ends a running one; what it had saved so far helps the next one. |
| **Back up every night** | On, at 04:00. If the computer was off then, the backup is made when Orgtree runs again. |
| **Organizations** | The nightly backup's own choice. A new organization is included until it is unticked. |
| **Keep** | 7 daily and 4 weekly ones. When less than a tenth of the disk is free, the oldest go first, but never the last two. When there's no room for the next one, it fails and says how much is missing. |

## What is in a backup

The database (chats, tickets, agents, settings), the agents' folders and shared folders, the hosted mail hub, custom apps, and the sign-ins that Orgtree keeps.

**Not in it:**

- project folders outside Orgtree's data folder
- the sign-in and conversations that a CLI keeps in the user's own folder (the default login, such as `~/.claude`)
- logs, and folders that programs make again, such as `node_modules`
- the files and CLI conversations of organizations that the user left out; their chats, tickets and settings are in it, because the database is saved as a whole
- the `temp` folders of agents, teams, projects and orgs, which are for files that can be made again

A run counts as a backup only after what was written has been read back. If a stored piece turns out to be damaged, Orgtree makes no new backup in that folder and deletes nothing there; the user checks the disk and chooses a new folder.

A backup made by hand without an organization that the nightly one includes doesn't replace that day's complete one.

In a network folder that can't be locked, old backups are never deleted, and the tab says so.

"Complete except for 3 files" means that those files couldn't be read; the backup names them.

## Bringing something back

**Open…** on a saved backup shows what it holds and offers:

- **Check**: reads back everything that is stored and starts the saved database as a test. Orgtree also does this by itself: a thirtieth of the data after each backup, and the database once a month.
- **Copy files out…**: single files and folders into a new or empty folder the user chooses; live files are untouched.
- **Restore everything…**: into a new, empty folder, while Orgtree keeps running. When it is done and checked, **Switch to it…** closes the windows and starts Orgtree on the restored data. The data that was in use stays untouched on disk, and can be deleted under Runtime > [Data location](../app-runtime-desktop/SKILL.md).
- **Restore the database…**: chats, tickets, agents and settings alone; the files stay as they are now. It takes effect at the next start, and the database that was in use is set aside beside it (`pg/replaced`) for 30 days rather than overwritten (only the newest replaced database is kept).
- **Delete…**

Unlike background backups, a full **Check** or **Restore everything…** runs at full speed rather than throttled: with a lot of data, it can take hours and the computer is busy meanwhile. An interrupted restore goes on where it stopped when it is started again into the same folder.

**After a restore every organization starts stopped** (as with **Stop all**), so that no agent acts on mail that was answered long ago. What happened since the backup is missing. On another computer, access tokens for mail hubs and watchdog credentials have to be entered again, and CLIs may have to be signed in again.

A backup from a newer Orgtree can't be restored by an older one; the message names the version it needs.

## Before an update

**Copy the database before an update changes it** is on. The first start after such an update takes a little longer, and the last two copies stay in the data folder. **Go back…** puts the copy back and quits; the user then installs the version from before. When a new version doesn't start, the error box offers the same. What happened since the update is missing then; the newer database is kept beside it (`pg/replaced`) for 30 days (only the newest replaced database is kept).

In the older version every organization starts stopped. If that version is older than 4.20.0, the mail hub on this computer stays off there, because apps could otherwise lose newer messages. Orgtree says so before the user confirms. The hub's mail is safe, and the hub starts again when a newer version is installed.

Without enough space for the copy, the update goes on without one. Orgtree says so once at the start, with the missing space and a button to this tab. A backup made then helps if something goes wrong.

## Without the desktop

`orgtree-engine backup help` lists the commands of the standalone engine (`orgtree-standalone-engine`, orgtree-working › runtime).
