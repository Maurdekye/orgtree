---
name: orgtree-tool-context-inspect
description: Read an agent's starting context segment by segment, with who supplies each piece.
---

Up: [orgtree-inspection](../SKILL.md)

# orgtree_context_inspect

Shows what an agent starts with: its system prompt, its tool descriptions, the standing instructions it inherits from every node above it, and its first-turn envelope. Each piece is a segment that names who supplies it and where it comes from. Use it to diagnose prompt problems: a stale rule, a duplicated instruction, a truncated notes file, a charter that never arrived. To find out why the next turn will start cold, use `orgtree_next_turn`. To read what the agent did, use `orgtree_read_transcript`.

## Parameters

| Parameter | Default | Meaning |
|---|---|---|
| `node` | yourself | The agent to inspect: yourself or an agent below you. |
| `view` | `now` | `now`: the context as the agent's next launch would start. `last_sent`: what its running session holds, compared with now. |
| `part` | all | Only `system_prompt`, `tools` or `envelope`. |
| `segment` | — | One segment id from the index (`sp.3`, `tool.12`, `env.1`): returns that segment's text. |
| `chunk` | `0` | With `segment`: a zero-based chunk of 16000 characters, for long segments. |
| `text` | `false` | Put each listed segment's text in the index page. The limit is then at most 20. |
| `limit` | `200` | Index page size, 1 to 500. |
| `cursor` | — | `next_cursor` from the previous page. |

Requires effective `tools.orgtree.inspection` permission.

## Read access

You can inspect yourself and any agent below you, the same rule as `orgtree_read_transcript`. A project has no starting context and is refused. So is an archived agent, which has no next launch to inspect: read its transcript instead. Reading never starts a turn, claims mail, applies a pending change or writes a record.

## What a segment says

Start with the index (no `segment`): one row per segment, in the order the model meets them, without the text.

- `group`: who supplies the text. `harness` is the CLI's own: its system prompt, its tool descriptions, the AGENTS.md/CLAUDE.md/GEMINI.md files it reads itself, its memory (MEMORY.md), its environment block, the skills and MCP servers it discovers, and hook output. `orgtree` is text Orgtree writes: the system rules, the Orgtree tool cards, the app-wide instructions, the turn envelope, the skills listing, scope facts and the wrappers of mirrored notes. `org` is the organization's own: charters, team and standing charters (one per ancestor, nearest last, as the prompt has them), org.md and the AGENTS.md/CLAUDE.md of your scratch, granted folders, team and project workspaces above you and the shared org folder.
- `kind`: the subcategory, e.g. `system prompt (rules)`, `instructions (own charter)`, `AGENTS.md (team scratch above)`.
- `origin`: the exact source: a rule key (`rules.docket`), a node (`charter of <name>`, `standing charter from your superior <name>`), a tool name or a file path.
- `delivered_by`: `orgtree` when Orgtree puts it in the prompt, `harness` when the CLI does.
- `chars`, `approx_tokens` (characters/4, not a provider count), `digest`.
- `truncated` and `source_chars`: the file or text was cut to fit, and how long it really is.
- `visible`: `false` when the text is not exactly what the model is shown. The harness's own system prompt and tool descriptions are not visible to Orgtree at launch; `note` says what is missing. The skills listing shows the names Orgtree supplies; the harness words the listing itself.

The page also gives `exact` (true when the system prompt segments join to the exact prompt the next launch would append), `totals` by part and group, and `duplicates`: lines of 48 characters or more that appear in segments of different origins, ignoring case and spacing.

## view=last_sent

Orgtree stores no copy of the prompt text, only digests. `last_sent` compares now with what the session was started with:

- `changed_parts`: launch parts whose digest changed (`system_prompt`, `tools`, `model`, `folders`, `startup`, ...).
- `files`: each instruction file as `unchanged`, `changed`, `added`, `removed` or `unknown`.
- `sections`: each refreshable prompt section (rules, charter, team charters, app-wide, org.md, standing notes) as `same`, `changed` or `unknown`.
- On Claude Code seats, the session file keeps the whole system prompt the session started with (`prompt_snapshot`), the harness's own blocks included, and the envelopes it was sent. The segments are then those blocks, as the session holds them, plus the last user message that opens with an ORG STATE block. Nothing Orgtree keeps proves it sent that message, so it is `unattributed` with status `unverified`; a block quoted inside other text is never taken. Orgtree's block is found by its content, never by its place: it is the block equal to the prompt the next launch would append (`same`), or the one matching the launch record of what Orgtree sent (`changed`). The other blocks are then the harness's, measured from the snapshot. If no block matches, every block is `unattributed`. `claude_session` says whether the file was found and read in full; at most 64 MiB is read, and a record cut at that limit is not used.

## Example

```json
{"node": "builder-opus"}
```

Then read one segment's text:

```json
{"node": "builder-opus", "segment": "sp.14"}
```

## See also

- [orgtree-tool-state-inspect](../tool-state-inspect/SKILL.md)
- [orgtree-tool-read-transcript](../tool-read-transcript/SKILL.md)
- [orgtree-visibility](../visibility/SKILL.md)
