# Orgtree 4.21.0

## Live backups

- **Back up everything while you and your agents keep working.** Under **App settings > Backups**, pick a folder, on another disk if you can, and press **Back up now…**. After that, Orgtree makes a backup every night, and each one saves only what has changed.
- **Keep your recovery key somewhere else than on this computer.** Without it, a backup can't be opened.
- **Check and restore.** You can check a backup, copy single files out of it, or restore everything or only the database. The data you're using isn't overwritten. After a restore, all organizations start stopped, so that no agent acts on old mail.
- **Go back after an update.** Before an update changes the database, Orgtree now keeps a copy of it. If something goes wrong, **Go back…** brings it back for the older version. If you go back to a version before 4.20.0, the built-in mail hub stays off until you update again.
- The standalone engine has the same as commands: `orgtree-engine backup`.

## Temp folders and storage

- **Agents have a `temp` folder for files that can be made again,** such as caches and downloads. Backups, exports and copies leave it out, and it's deleted when the agent is retired.
- **If a folder named `temp` is already there, it now counts as one.** This applies at the top level of agents' folders and shared folders. Move anything you want to keep out of it.
- **See what takes up space.** The settings of organizations, projects and agents show the size of their folders. **Empty temp folder** shows how much it frees, and asks first.

## Also new

- **Voice notes show only their player,** as in Hubchat. **Download** is in the right-click menu.
- **Downloading works in desks opened in their own window.** Before, nothing happened there.
- **Setting up large organizations is faster.**
- **The X of tall windows works everywhere.** Its upper part sometimes did nothing.

After the update, each agent's first turn costs more than usual, because the agents get new instructions about temp folders.
