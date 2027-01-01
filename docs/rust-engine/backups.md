# Backups

Orgtree saves its whole data folder while the engine and the agents keep working. This page is for people who change
that code. [decided: user 2026-12-29 mbf370ba21ee4, mb2406c5c0d8a, mb96f70f4d804]

| Part | Where |
| --- | --- |
| The run, what is in it, which backups are kept | `engine/rs/orgtree-engine/src/backup/mod.rs` |
| The running database | `backup/database.rs` |
| Conversations of organizations that are left out | `backup/left_out.rs` |
| The copy before an update | `backup/before_update.rs` |
| Bringing a backup back | `backup/restore.rs` |
| Talking to the helper | `backup/helper.rs` |
| Reading, storing, checking, restoring | `engine/rs/orgtree-backup` (a program of its own) |

## The helper

`orgtree-backup` ships beside the engine. The engine starts it, writes one JSON command per line and reads JSON lines
back; each command ends with `done` or `failed`. The recovery key goes through that pipe only, never on a command line.
When its input ends, the engine is gone, and the helper stops.

It is a separate program so that its memory, its low priority and its crashes stay out of the engine. It uses
`rustic_core` and `rustic_backend`, pinned exactly because they are 0.x. The repository is
[restic's format](https://restic.readthedocs.io/en/stable/100_references.html): `restic -r <folder> snapshots` opens it
with the recovery key. That is also the way out if the library is given up, and the independent check: after a change
here or a new library version, run `restic check --read-data` on a repository the helper wrote.

restic itself is not used because on Windows it blocks renaming and deleting a file while it reads it
[verified: restic 0.20.0 against rustic 0.12.1, 2026-12-29]. Replacing a file at that instant is blocked by any reader.

## Rules, and what broke without them

- **Ask each file for its size and date, never the folder listing.** While a program holds a file open, Windows' listing
  shows old values. A conversation that is still being written would pass for unchanged.
- **Read every file of the database, always** (`"database": true`). An earlier try skipped a log file that looked
  unchanged; the restored database then refused to start.
- **Write under another name, then rename** (`store.rs`). rustic writes in place, and a killed run left half a file
  under a finished one's name.
- **Save progress points.** A part ends after ten minutes with what it has, and goes on from there. Without them a
  killed run had stored gigabytes that the next one could not use. The unfinished try and the last finished backup are
  both compared with.
- **Hold SQLite databases that are in use** with an open read transaction while the file and its `-wal` are read. Only
  those with a `-shm` beside them: opening one that nobody uses would create files.
- **Do not use Windows' background mode.** It limits a process to 32 MB of memory. `quiet.rs` lowers the CPU and disk
  priority instead, uses a quarter of the processors, and pauses longer than it works while the computer is busy. Not the lowest CPU
  priority: beside a build that kept all processors busy, that one got 9 seconds of computing time in 19 minutes.
- **A restore reads packs in 1 MB blocks** and keeps the 256 used last; one thread reads a block, the others wait
  (`store.rs`). Whole packs, the oldest dropped first, meant 276 GB read from a 5 GB backup and 2.8 GB of memory.
- **Clearing old backups never resizes packs** (`no_resize`). 10,000 tiny files fill a pack at about 8 MB. Such packs
  count as too small, so each night up to a tenth of the backup was written anew with its files mixed.
- **Do not pipe `pg_basebackup` on Windows.** It writes its output as text and damages it.

- **One process writes** to a backup folder (`orgtree.lock`); reading needs no lock, so the list opens during a
  backup. Without it, opening the list deleted what the running backup had half written.
- **Two installations may share a folder.** Each one's backups carry its `series` (`ot.kv`), and an installation deletes
  its own only, also when the disk is full.
- **A folder that cannot be locked is never cleaned** (some network folders). Another Orgtree may be saving something
  there that needs the pieces. The result says so (`nothing_deleted`).
- **The recovery key is in answers and requests of `/api/desktop/backups`**, so those bodies are never logged
  (`quiet_body`). `#[nolog]` alone keeps it out of the function's own line only.
- **`pg/swap.json` names a folder inside `pg/`, never a full path**, and neither it nor a waiting database is saved. A
  full path in a restored copy would have moved the original's waiting database.

## The database

`pg_backup_start`, read the files, `pg_backup_stop`, then the log files in between and the `backup_label`: two parts,
`database` and `database-log`, both needed. A temporary replication slot keeps the log until it is saved; it goes with
the connection, so a failed run leaves nothing behind. The engine's and the hosted hub's databases are in one cluster
and come back at the same moment. Folders are saved after the database, so a file the database names is in the backup
unless it was deleted in between.

A restored cluster is an old data folder like any other: a newer engine migrates it at its first start.

## What makes a backup

Each part is a snapshot labelled with the part's name and tagged with the run. One more snapshot, labelled
`orgtree-backup`, holds the summary (parts, organizations, problems) in its description. Only that one makes the run a
backup, and it is written last. Files that could not be read are named in the summary, and so is an SQLite database that
could not be held still; one unreadable file of the PostgreSQL database ends the run.

Before it is written:

1. Everything written since the last time is read back, also by runs that were killed (`orgtree-unproven.txt` in the
   folder). A bad new piece is taken away, so that the next run saves those files again.
2. The structure and a thirtieth of all pieces are checked. A damaged one is noted in `orgtree-damaged.txt`.
3. Once a month, and after a failed test until one passes, the saved database is started in a folder of a random name
   inside the backup folder.

While a noted piece is damaged, no new backup is made in that folder and nothing in it is deleted: the user is told to
choose a new folder. A run that a check by hand found bad is marked in `ot.kv` and counts for nothing when old ones are
chosen.

A backup made by hand without an organization that the nightly one has is `partial`. It stands in for no day's backup,
and the nightly one is still due.

The last two complete backups of an installation always stay; partial and bad ones do not count for that. When the next
one will not fit, what unfinished runs had saved goes, and then the run fails and says how much is missing. The room for
a test start of the database counts when one is due.

Left out: what Orgtree makes again (`NOT_SAVED`), `node_modules`, `__pycache__` and folders marked with a
`CACHEDIR.TAG`. A folder that is only called `target` may be someone's work and stays in. `install.json` is left out so
that a restored installation gets an id of its own.

The temp folders are left out too ([temp folders](temp-folders.md)): by their place, read from the disk for each organization.

Leaving out an organization leaves out its folders and its agents' CLI conversations. The database is one piece, so its
chats, tickets and settings are always in.

## The copy before an update

A version with new migrations stops the cluster once at its first start, copies it to `pg/before-update/` and starts it
again. The last two copies are kept. Without room for it the update goes on, and the reason is kept in `ot.kv`
(`before_update_copy_failed`). A window says so once, with the missing space and a button to the Backups tab
(`copyfailurenotice.tsx`); opening the tab or dismissing it marks it `seen`. `copy_before_update: false` under `backups` in the app settings turns it off.

The copy reports how far it is every two seconds, and its step has an hour between two reports in the desktop
(`COPY_PHASE`) and the boot host (`long_step`). With the ordinary limit, a slow disk ended every start.

Until the migrations have succeeded (`finished` in `copy.json`), a copy whose database has got further since stays the
only one: another one made at the next try would hold half of the update. If the newest migration is still the same, the
failed update changed nothing, and the older version may have worked on the database since. The copy is then made anew,
and the old one goes once the new one is there.

Versions up to 4.20.0 did not write down which one they are, so `LAST_WITH` names the last version for each of their
newest migrations.

Going back has two steps, because the older version knows nothing of restores. The user reads what the first one
answers, also that the mail hub will stay off, before saying yes to the second:

1. `prepare_to_go_back` starts the copy where it lies, beside the engine if one runs. It stops every organization there
   and has the hub's numbers moved ahead (`orgtree-mailhub restored <id>`, which never upgrades the database). That
   works from Orgtree 4.20.0 (Mail hub 2.14.0) on. For an older version, or when it fails, the hub's database is closed
   to connections. The older hub then does not start, and the next version that knows this opens it again
   (`mailhub::ensure_database`).
2. `go_back` renames the copy into place once the engine has ended. The desktop runs it (`backup go-back --ready`,
   `main/go-back.ts`) after the quit that the user confirmed it with, and says so when it fails. A quit that is declined
   forgets it: a mark in the engine would have taken the user back at some later quit.

## Without the desktop

`backup/cli.rs`: `orgtree-engine backup …`. What needs the running engine goes through its HTTP interface with the
operator's token, so it works for the standalone engine; `restore` and `go-back` need no engine and refuse a data folder
that one is using. The recovery key comes from `ORGTREE_BACKUP_KEY` or is typed in, never from the command line.

## Bringing a backup back

An interrupted restore goes on when it is started again with the same backup and folder (`.restoring.json`); an engine
refuses to start in such a folder.

Nothing in use is overwritten. Everything goes into a new folder; the restored cluster is started there, all its tables
(with the ones for long texts) and B-tree indexes are checked (`amcheck`, rolled back), and only then may the data folder be switched, as **Data
location** does it. The database alone goes to `pg/restored-<id>` and takes its place at the next start
(`pg/swap.json`); the one that was in use stays in `pg/replaced` for 30 days, and only the newest one. What a crash left
in `pg/` goes at the next start (`clear_leftovers`). With damaged database files, a restore of everything is refused
too; single files can still be copied out.

The first start on restored data finds `.backup-restored.json`. Before any organization is loaded, each one gets the
**Stop all** latch, its panels and watchdogs stop, and its event log gets `backup_restored`. An organization that was
left out of the backup gets a note in its empty folder.

The hosted hub is started with `HUB_RESTORED=<id>`, new for each restore. It then moves its numbers ahead once.
**Without a hub that knows this, a restore can make apps delete newer messages**; a test holds the pinned hub to it.
[verified: mailhub-opus 2026-12-29, Mail hub `25b332b`]

A backup with a migration or hub schema this version does not know is refused, with the version it needs.

## Tests

- `cargo test -p orgtree-backup`: the real program, no database needed.
- `cluster_tests.rs` (ignored by default): a cluster saved during constant writes, restored and checked. Needs
  `ORGTREE_P03_PG_BIN` and `ORGTREE_BACKUP_HELPER`.
- `node tools/rig/backup-restore.mjs`: the commands on a synthetic data root, with a restore that is killed halfway
  and started again. `ORGTREE_RESTIC` adds restic's own check. [verified: 15 of 15, 2026-12-30]
