---
name: orgtree-tool-storage
description: "Sizes of working folders with and without temp folders, and emptying your own temp folder or those below you."
---
Up: [orgtree-inspection](../SKILL.md)

# orgtree_storage

Shows how much room the working folders take, and empties temp folders. You get names and sizes, never what is in a file. What belongs in a temp folder is on [orgtree-scratch-folder](../../workspace/scratch-folder/SKILL.md).

| Parameter | Meaning |
|---|---|
| `action` | Required. `sizes` or `empty_temp`. |
| `scope` | `self`, `below` (everyone below you), `team` (you and everyone below), `node`, or `org`. Without it: `node` when `node` is given, otherwise `team` for `sizes` and `self` for `empty_temp`. |
| `node` | An agent or project; everyone below it is included. |
| `include_working` | `empty_temp` only: also agents that are working at the moment. |
| `include_shared` | `empty_temp` only: also the shared folders of the teams and projects in the scope. |

## `sizes`

Needs the inspection tools. The answer has a total and lists, each largest first: `agents`, `retired_agents`, `shared_folders`, and for the whole org `deleted_agents` (folders that nobody owns any more). Every line has the size without the temp folder, the size of the temp folder, both together, the number of files, and how many seconds ago it was measured. The 50 largest of a list are named; `others` adds up the rest.

- **Large folders take time.** They are measured in the background. A call waits up to 20 seconds; `still_measuring` says how many folders are missing or still have an older number. Call again a minute later instead of measuring yourself.
- A number is used for ten minutes and then measured again. The last ones are kept over a restart.
- You see what your org visibility shows you, and always everyone below you. `partial_view` says when `org` is not everything.
- Links are not followed. A folder that two agents share counts once (`counted_once`).

## `empty_temp`

Deletes what is in the `temp` folders; the folders stay. Your own needs no permission; those of agents below you—and `include_shared: true` or naming a `node`—need the team tools. You can't empty anyone else's, nor the org-wide one: only the user does that, in the settings.

- **It can't be undone.** Before you empty someone else's, remember that a build cache may take long to make again.
- Agents that are working at the moment are left out and named in `left_out_working_now`. Include them only when you know that nothing of theirs uses the files.
- A folder that an agent outside your choice uses too (after a rename, two agents can share one) is left out and named in `left_out_used_by_others`.
- An agent whose temp folder you emptied gets a passive notice with your name, the time and how much was freed.
- Files that a program holds open stay; the answer says so. Try again when the program has ended.
- `freed` can say "at least" when there was too much to count in time.

Example: `orgtree_storage action=sizes scope=org`, then `orgtree_storage action=empty_temp scope=below`.

## See also

- [orgtree-scratch-folder](../../workspace/scratch-folder/SKILL.md)
- [orgtree-visibility](../visibility/SKILL.md)
