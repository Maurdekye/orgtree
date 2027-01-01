# Temp folders and storage sizes

| Part | Code |
|---|---|
| The rule, making, deleting | `temp_folders.rs` |
| Measuring, and the numbers kept for ten minutes | `storage.rs` |
| `orgtree_storage` for agents | `tools/storage.rs`, rights in `domain/tool_groups.rs` `allows_call` |
| The Storage block in org, agent and project settings | `http/storage.rs`, `canvas/storageblock.tsx` |
| The data move | `apps/desktop/main/datalocation.ts` `isTempFolderPath` |
| What agents are told | `runtime/identity.rs` `TEMP_FOLDERS` |

## What is one

`temp` directly in `scratch/<org>/<folder>` or `scratch/<org>/_teams/<id>`, whoever made it and when (USER 2026-12-31
14:48:46Z mde0aee2a55dc). On Windows in any spelling of upper and lower case, because it is one folder there. A file of
that name is not one. Nothing is stored about it. The desktop has the same rule in TypeScript, because the engine does
not run while the data moves.

It is made with the shared `AGENTS.md`, when an agent is hired, and at each load of a live agent's launch settings.

## Deleting

1. Every folder from the data folder down to `temp` must be a plain folder. If one is a link, nothing is touched.
2. `temp` is renamed into `<data>/temp-trash/<random>`. That takes a moment for any size.
3. A background task deletes that folder. `remove_dir_all` removes links and does not follow them. Nobody deletes the
   folder of another call; what a crash left goes at the engine's start, and after an hour in between.

Windows refuses to rename a folder with a file open below it. Then the folders below are tried one by one, and only what
is really held stays. A folder on another disk than the data uses `.orgtree-temp-trash` beside itself.

**Retiring** writes `temp_folder_due:<agent>` to `ot.kv` in the retirement's own transaction. `sweep` works through these
rows after the retirement, a minute later if something was held open, at the engine's start and every hour. So a crash
forgets nothing, and agents retired before this version keep theirs. The agent's row is locked while its folder is moved:
a rehire waits, and then the row is dropped without deleting. A folder that a live agent uses as well (the name of a
renamed or deleted agent can be taken again) is left alone.

Shared folders are never deleted by a retirement (USER 14:41:45Z m19da2725db91 "Only when I empty them"). A deleted
organization takes all of its own with it (USER 14:45:54Z m62bba289446a), after its folders are in `deleted/`.

A renamed agent keeps its folder, and its earlier name can be taken again, so two agents can share one. An agent's tool
leaves out a folder that somebody outside the chosen part uses. In the settings, the question names that agent. When the
user empties folders, only agents that work at that moment and lost files from their own folder get a notice.

## Who leaves them out

Backups (names read from the disk for each organization, plus `temp-trash`), the sizes shown for a backup, exports and
duplicates and their estimate, the data move, and the cleanup of unfinished uploads at the start. Templates carry only
`AGENTS.md` files.

## Measuring

One walk at a time in the whole engine. Every folder has its own number, and sums are added up from them, so a change in
one does not cause all of them to be measured again. A number older than ten minutes is measured again when somebody
asks; until then the old one is shown with its time. The numbers are written to `<data>/storage-sizes.json`, so they are
there at once after a restart (USER 2026-12-31 m4b450d54e89f). Emptying sets the temp part of the folders it emptied to
zero at once. The tool waits up to 20 seconds. The settings ask for new numbers once when they
open and then only look every two seconds: folders that take longer than ten minutes would otherwise be measured without
end. A number's time is the end of its walk.

The whole organization includes the folders of deleted agents and projects, which stay on the disk.
