---
name: orgtree-tool-read-scratch
description: List or read files inside your own or a descendant's working folder; pictures come back as images, text pages by offset.
---

Up: [orgtree-inspection](../SKILL.md)

# orgtree_read_scratch

Use this to inspect a descendant's breadcrumbs, saved handoff or other scratch artifact without asking it to run. It browses the target's working folder; it does not expose every folder that the target holds as a grant.

## Parameters

| Parameter | Required/default | Meaning |
|---|---|---|
| `node` | Required | Your name, a descendant agent, or a project above/below you in this org; leading `@` accepted. |
| `path` | Omitted or empty | A path inside that working folder; omission lists the root. Use a relative file or subdirectory path. |
| `offset` | Omitted = 0 | Text files only: the character to start at. A clipped page names the next offset. |

Requires effective `tools.orgtree.inspection`. Self is permitted; another agent must be a strict descendant. A project target has a separate reach rule: an agent above or below that project can read its project workspace, including a member reading an ancestor project's folder. This does not expose the superior agent's personal scratch. Full chart visibility and top-level position do not permit reading peers' or superiors' personal folders. Existing non-deleted archived descendants can be read without an archive flag.

The engine resolves the target's stored working-folder location. Existing paths are canonicalized before containment checking, so an existing link leading outside that root is refused. Do not pass an outside absolute path or use traversal to request unrelated files.

## Result and limits

A directory returns sorted names: subdirectories end with `/`, and files show their byte size. It is one directory level, not a recursive listing; there is no cursor or entry-limit argument.

A PNG, JPEG, GIF or WebP file (recognized by its first bytes, not its name) comes back as an image: one line naming the file, its type and byte size, then an MCP image block with the file's exact bytes, which the model sees as a picture. There is no size cap of its own; the harness's own limits on a tool result still apply. On Codex the picture arrives as Codex's own image item.

Any other file is read as text using lossy UTF-8 decoding and returned as plain tool text, 60,000 Unicode scalar characters at a time from `offset`. When more follows, the page ends with `… (file continues at offset N; T characters, B bytes in all)`; call again with `offset` N for the next page. The last page has no suffix, and an offset past the end answers `… (end of file: T characters, B bytes in all)`. The page counts characters, not bytes. It does not convert other binary documents or deliver a download card. To send a report's file on, attach it to mail (see [orgtree-scope-and-permissions](../../team/scope-and-permissions/SKILL.md), Reports' folders).

Common refusals include missing `node`, `no agent named … in this organization`, a non-descendant target, `that path is outside …'s folder`, and `… does not exist in …'s folder`. Read failures can use the missing-file wording; it is not proof that the file never existed. The operation does not create a missing scratch directory.

## Example

```json
{"node":"worker","path":"breadcrumbs.md"}
```

```json
{"node":"worker","path":"out/run.log","offset":60000}
```

To discover files first, call `{"node":"worker"}`. For the saved conversation itself use [read transcript](../tool-read-transcript/SKILL.md).

## See also

- [orgtree-visibility](../visibility/SKILL.md)
- [orgtree-reading-reports](../reading-reports/SKILL.md)
