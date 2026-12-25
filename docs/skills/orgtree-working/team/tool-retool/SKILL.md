---
name: orgtree-tool-retool
description: Change a descendant's supplied scope or instruction fields while handling additive folders and inherited restrictions.
---
Up: [orgtree-team](../SKILL.md)

# orgtree_retool

Requires `team`. Use for an authorized descendant's configuration; only supplied fields change. The exception on yourself permits exactly `node` plus `team_charter`: your superior controls your own charter and scope. A top-level agent cannot self-grant other capabilities either; for a change of its own account, effort or model that the user allows, see [change your own settings](../change-your-own-settings/SKILL.md).

The target is an agent, not a project container. Configure a project's Summary,
peer-mail, queue, slots and listeners with `orgtree_project`; projects have no
model, account, launch or agent scope to retool. Project placement still affects
which real agent supervises a member and which project charters it receives.

## Parameters

| Parameter | Effect |
| --- | --- |
| `node` | Required target name. |
| `charter` | Replace the descendant's role instructions with a nonblank string; omitted/blank retains them. |
| `team_charter` | Replace nonblank standing instructions for the target and its team. This is the only self-editable field. |
| `add_dirs` | Add `{path,mode}` folders or change the mode of a named held folder; other folders remain. `mode`: `ro`/`rw`, omitted normalizes to `rw`. `[]` adds nothing, not remove everything. |
| `remove_dirs` | Explicit list of held folder paths to remove. Use strings as offered by the schema. Unknown paths or a path also in add_dirs are refused. |
| `tools` | Merge supplied `bash`, `web`, `edit`, `subagents`, `mcp`, and `orgtree` group switches. Omitted keys stay; mcp is the supplied list, not a separate add/remove operation. |
| `org_visibility` | `self`, `team`, `subtree`, `full`; must fit your effective scope. |
| `permission_mode` | `default`, `acceptEdits`, `bypassPermissions`; must fit your effective mode. |
| `effort` | A level the current tier/model/login supports (`none`, `minimal`, `low`, `medium`, `high`, `xhigh`, `max`, `persistent` are the shared vocabulary; `orgtree_list_tiers` gives each tier's and version's own levels); `""` removes the override to inherit. `persistent` (from 4.11.1) is Astra 6.3's up-to-24-hour, no-silence-limit mode for long, uninterrupted deep work—weigh that long-turn cost and pass it only where the model lists it. Unsupported levels are refused. After an engine upgrade, a fresh CLI picks up updated tool enums (on a resumed Claude Code session, re-fetch deferred `orgtree_retool` via `ToolSearch` rather than relying on an earlier turn's schema). |
| `model_version` | `"latest"` (follow the tier's newest version) or an offered version key of the seat's tier to pin. It goes through the [switch](../tool-switch-model/SKILL.md) path: applied at the turn boundary, queued behind a running turn; the same setting changes nothing. When `effort` is omitted and the target version does not offer the seat's stored explicit effort, Orgtree clamps and stores the closest supported level and returns `effort_adjusted: { "from", "to" }` (passing an unsupported `effort` explicitly is still refused). |
| `account` | Exact compatible org-allowed account id or `primary` for the provider's own login; omission keeps binding. Busy account changes queue for a turn boundary. On a usage-limit frozen live descendant, switching `account` runs `continue_on` semantics (same eligibility gates, freeze release, held-work wake, and new cache namespace when the lane changes; ineligible targets refuse with `continue_on`'s reason). |
| `account_fallback` | Set opt-in/out for fallback within the same provider. |
| `clear_account_fallback` | True removes the override and uses org default; takes precedence over account_fallback. |
| `harness` | OpenRouter and language model server seats only. `claude-code`, `codex-cli` or `opencode` gives the target that harness of its own; `"follow"` returns it to its key's or server's harness. The harness must be installed, and on a server one the server can carry; other tiers and other harnesses are refused with the reason. Nothing moves now: the agent crosses at its next turn boundary on a fresh session that starts with a summary, never mid-turn, and a harness-only call restarts nobody beneath it. The result's `harness` names its own harness (`pin`, null when following) and the one before (`was`). The user sets the same thing in the agent's Model tab. |

Orgtree group keys are `docket`, `team`, `messaging`, `inspection`, `watchdogs`, `runtime`, `user` and `logo`; omitted keys remain, an ancestor denial is inherited, and unknown/non-boolean keys are refused. `orgtree_status` remains available. A granted tool switch does not override your assignment or authorize an unrelated action.

## Folder changes and propagation

Retool adds folders; [hire](../tool-hire/SKILL.md) starts a whole list and [rehire](../tool-rehire/SKILL.md) replaces a supplied list. Removing a folder or making it read-only stores the corresponding restrictions on descendants, preventing a later move from reviving a revoked grant. Folder comparisons normalize separators/dot segments and case on Windows.

You cannot grant above your own effective capability. An allowed deep grant can raise the affected folder/tool/visibility/permission axes of intermediate managers below you, retaining unrelated grants. Inspect `cascaded`, `raised`, `clamped`, `folders` and warnings; the call can affect more than its named target. These are scope effects, not credit allocation.

Effective permission and visibility remain bounded by the ancestor chain. A folder grant does not clear the harness's protected-path gate. Do not use retool to change a tier; use [switch model](../tool-switch-model/SKILL.md).

## Application and examples

An effort-only call does not restart the whole subtree: the runtime reports effort delivery to the target (a Claude CLI, running or idle, accepts the change in place and is not restarted; other harnesses use the next turn). In-flight calls can retain old effort. Muse effort is checked on the login the next turn will use, including an account queued earlier or supplied now. Other scope/instruction changes reconfigure affected launches; no mid-turn prefix rewrite is promised.

```json
{"node":"draft-checker","tools":{"web":false}}
```

For your own standing team rule, using your actual current name:

```json
{"node":"team-lead","team_charter":"Read the full assigned docket scope and record source evidence before reporting completion."}
```

The first example requires a descendant; the second requires the caller to be team-lead or an authorized superior. Refusals include "on yourself only team_charter can change", unknown folder removals, add/remove collisions, unknown visibility/mode, unsupported effort, invalid account and a grant exceeding the caller. Re-read after an unknown timeout outcome before retrying.

## See also

- [orgtree-hiring](../hiring/SKILL.md)
- [orgtree-delegating](../delegating/SKILL.md)
- [orgtree-team-shape](../team-shape/SKILL.md)
- [orgtree-credits](../credits/SKILL.md)
- [orgtree-charters](../charters/SKILL.md)
- [orgtree-scope-and-permissions](../scope-and-permissions/SKILL.md)

## Fast mode

`fast_mode` is an optional boolean for the seat being hired, restored or retooled.
An explicit `true` needs the exact model's advertised speed support; unsupported
models and non-booleans are refused. Explicit `false` overrides a hiring default.
New hires (including staff's hire form and Quick chat) use the org's per-tier
`default_fast_mode` when omitted, OFF by default. Rehire and retool retain the
seat's saved speed when omitted. This is node-local, never inherited from a parent.
A speed-only retool applies next turn in the same conversation without restarting
the CLI or changing model/account/session. A running turn keeps its speed.
`orgtree_state_inspect` shows the saved boolean under `scope.fast_mode`.

Read defaults with [orgtree_fast_defaults](../tool-fast-defaults/SKILL.md).
Only top-level agents whose superior is the user can write org defaults; other
managers pass explicit `fast_mode` on individual scoped hires/retools.

For a saved change that applies next turn, use `orgtree_interrupt` with
`queued:true,restart:true` on yourself or a runtime-authorized running descendant agent.
It waits for a completion boundary; asynchronous harnesses may cut the next
step off early. See the orgtree-tool-interrupt page for boundary and refusal rules.

## Native replacement-tool opt-in

`tools.orgtree_disabled` is an optional boolean: fresh ordinary hire omission is false; rehire/retool omission keeps the saved value. It restores only the harness-specific Orgtree replacement tools. The caller must already hold it to grant it; parent scope still clamps it. Explicit grants never change org defaults or future hires. Superior insertion inherits its target's scope and still omits scope fields. See orgtree-app > agent-settings > agent-tools-tab for the exact per-harness list and native-question routing. This optional field does not add a sixth mandatory key to the existing five-key hire contract.
