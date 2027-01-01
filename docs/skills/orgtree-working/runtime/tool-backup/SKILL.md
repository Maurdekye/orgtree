---
name: orgtree-tool-backup
description: "Start a backup of the whole Orgtree installation, or read how it goes and when the last good one was."
---
Up: [orgtree-runtime](../SKILL.md)

# orgtree_backup

Starts a backup of this Orgtree or reads its state. A backup holds the whole installation: the database with all chats, tickets and settings, the agents' folders, sign-ins, and the hosted mail hub. Orgtree and its agents keep working meanwhile.

**Who may use it.** Agents with the **Org-modifying tools** (`orgmod`, on by default). Without them the call is refused with "disabled by your Orgtree tool group scope".

**When to use it.** Before something risky that touches many files or settings, or when the user asks for it. Orgtree also makes one every night by itself, so there's no need to start one regularly.

| Parameter | Meaning |
|---|---|
| `action` | Required. `start` or `status`. |

**`start`** returns at once with the backup's id. The backup uses the place and the choice of organizations that the user set for the nightly one. Only one runs at a time: while one runs, the answer is `already_running` with who started it and how far it is. It can take from minutes to hours. No message comes when it ends; read `status` later, or don't wait for it.

**`status`** returns:

- `set_up`: whether the user has chosen a place for backups
- `running`: what runs now, who started it, and the part it is at
- `last_good`: when the last good backup ended and how many files couldn't be read (`problem_count`)
- `failures` and `error`: failed tries in a row, and the last reason
- `tested`: when a backup's database was last restored and checked as a test
- `nightly`: the nightly schedule time (`"HH:MM"`), or `null` when nightly backups are off
- `warning`: true after two failures in a row, a failure before any good backup, or three days without a good backup

**What it can't do.** Agents can't set up backups, choose the place or the organizations, see the recovery key or the files, delete a backup, or restore one. The user does that in App settings > Backups (`orgtree-app-backups`, orgtree-app › app-settings). When `start` says that backups aren't set up yet, tell your superior or the user; don't copy the data folder yourself.

**A backup isn't a safe copy of one file.** To keep a file's earlier version, copy it in your own folder or use git.

Example: `orgtree_backup action=status`
