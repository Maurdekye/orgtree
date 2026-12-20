---
name: orgtree-tool-staff
description: Atomically create or update a docket item and hire or restore the agent that will own it.
---
Up: [orgtree-docket](../SKILL.md)

# orgtree_staff

New-hire placement still requires an explicit `index`, independent of the user's
App settings > Display > New hires go preference. That index already provides
the same Start (`0`), End (live child count) and Centre (`ceil(count/2)`)
positions. Count direct live children including projects. Rehire retains its
separate restoration rules.

Requires **both `docket` and `team`**. It combines seat hire/rehire, item create/update and assignment in one transaction; a refusal leaves no partial seat/item/assignment. The assigned agent owns the item and receives its user replies; assignment mail starts work, so kickoff is optional.

For a live agent use [work assign](../tool-work/SKILL.md). For a new hire merely taking an existing unchanged item, [hire](../../team/tool-hire/SKILL.md) with work_item is sufficient. Staff is useful when both the seat and item need creation/restoration/updates together; it is not the user's Quick staff UI mode selector.

## Docket parameters

| Parameter | Meaning/default |
| --- | --- |
| `action` | create/update; inferred update when slug is supplied, otherwise create. |
| `slug` | Required for update, existing item you have management rights over. |
| `title`, `objective` | Required for create; optional replacements on update. title max 200 characters; objective is the standalone problem-first scope and may not be emptied. |
| `kind` | code/non-code for creation, default code. |
| `status` | Optional backlogged/open/in_progress/blocked/review/deploy_ready. Unlike work update, staff refuses approved/done/dropped here. A missing/backlogged creation status becomes open; staffing an existing backlog opens it. |
| `blocked_reason` | Required if resulting state is blocked, max 2,000 characters. |
| `attention`, `attention_reason`, `attention_amend` | Same manual-attention mechanics as work; reason max 1,500. Omitted preserves existing flag. Amendment needs an existing one. |
| `reopen` | For resuming a closed/archived existing item under ordinary work rules. |
| `done_so_far`, `working_on_next` | Optional here: omit both to preserve stored progress; on a new/empty item the composite supplies a staffed-owner next step. If provided, complete arrays of max 40 entries, max 500 characters each, not both empty. |
| `participants` | Creation collaborators; later membership edits use work participants. |
| `dependencies` | Creation prerequisite item slugs. |
| `parent` | **Parent WORK ITEM**, not the seat's parent. Docket nesting must be readable and acyclic. |

The owner is determined by the new/restored seat, not an owner parameter. The staff schema does not offer reviewer, objective_append, evidence, expected_rev or progress patch fields; use the corresponding [work](../tool-work/SKILL.md) action when those are needed. The internal composite checks the locked item and supplies its own revision for preserved lists; do not add undocumented fields to the exposed call.

## Seat parameters

The tool's schema is a plain object (no top-level conditionals); the card text and the engine's validation follow the selected operation: a new seat needs `name`, `tier`, `grant`, `charter`, `index` and ordinary-hire `add_dirs`, `org_visibility`, `tools` (all five keys: `bash`, `web`, `edit`, `subagents`, `mcp`). A restored seat needs `node` and forbids `index`; its other omitted fields retain saved values. Superior insertion must omit inherited scope fields. Create requires `title` and `objective`; update requires `slug`. An incomplete request reports the missing docket and seat fields together before attempting the composite.

| Parameter | Meaning/default |
| --- | --- |
| `staff_mode` | hire/rehire; node also selects rehire. |
| `node` | Required for rehire, archived descendant. Omitting node selects new hire unless staff_mode explicitly requests rehire, which then requires node. |
| `name` | Required new-hire name, optional rename on rehire; same 1–64 ASCII valid-name/reserved-name rules as hire. |
| `tier` | Required new-hire tier; optional rehire tier override in this composite. Offered model/provider and credit admission still apply. |
| `grant` | Required nonnegative integer for new hire; omitted rehire retains stored grant. |
| `charter` | Required full standing role for new hire; optional nonblank replacement for rehire. |
| `target` | Seat destination in your team; ordinary new-hire parent defaults to yourself, rehire default old live parent/nearest live ancestor. |
| `hire_type` | `subordinate` default or `superior` insertion above target. New self-parent insertion has hire's special fixed-budget rule; rehire does not gain it. |
| `index` | Required zero-based live sibling position for new hire, excluding the anchor on superior insertion; refused on rehire. Ordinary rehire appends. |
| `harness` | OpenRouter or language model server claude-code/codex-cli/opencode choice; new hire can pin an installed harness (on a server, one it can carry). Omitted follows normal seat/key/server rules. Rehire retains its existing route; do not assume this field repins an existing seat (use `orgtree_retool`'s `harness`). |
| `add_dirs` | Required ordinary new-hire whole starting list; supplied rehire list **replaces**, despite the shared hire-oriented schema wording. Entries path and mode ro/rw, omitted mode rw; [] valid. |
| `tools` | Ordinary new hire explicitly states bash/web/edit/subagents and mcp. On rehire supplied keys merge; optional orgtree group booleans restrict own tools. |
| `org_visibility` | Required ordinary new hire: self/team/subtree/full; optional rehire override. Must fit effective rights. |
| `permission_mode` | New hires also accept plan (Read only); default/acceptEdits/bypassPermissions; omitted new hire uses org default, omitted rehire retains stored mode. |
| `effort` | A level offered by the selected model/harness/login; empty inherits. Vocabulary `none`/`minimal`/`low`/`medium`/`high`/`xhigh`/`max`/`persistent` does not guarantee support by every model; `orgtree_list_tiers` gives each tier's `efforts` and `version_efforts`. `persistent` (from 4.11.1) is Astra 6.3's up-to-24-hour, no-silence-limit mode for long, uninterrupted deep work—weigh its long-turn cost and use it only where the model lists it. |
| `account` | Compatible org-allowed account id, or `primary` for the provider's own login. An **explicit** choice is validated strictly as named and never silently substituted. An **omitted** new hire uses a valid compatible org default with room (including a compatible metered non-OpenRouter API key configured as the org default) or best compatible signed-in placement (skipping incompatible/limited defaults when a compatible signed-in subscription or native login can run the model, falling back to a compatible limited org default—including a configured metered default—if none can, and never auto-picking an unconfigured metered non-OpenRouter API key; OpenRouter binds an eligible key). An **omitted** rehire retains a valid compatible saved binding (including a valid saved metered API key or an account at its limit); if a saved binding is signed out, inactive, org-disallowed or no longer offers the model/version—or an unbound seat's signed-in native login does not offer the model/version—it falls back to a compatible signed-in native/subscription login (or OpenRouter key) with a substitution warning, while an unbound seat whose native login is signed out, inactive or org-disallowed selects a compatible replacement without a substitution warning. Omitted rehire never auto-picks a metered non-OpenRouter key (a compatible metered key alone is insufficient unless it is already the seat's valid saved binding) and refuses when no compatible signed-in subscription/native login (or OpenRouter key) is available. |
| `account_fallback`, `clear_account_fallback` | Set per-agent same-provider fallback; true clear removes stored override on rehire and takes precedence. A new self-parent cannot enable fallback the caller lacked. |
| `model_version` | `"latest"`, empty or omitted: the seat follows the tier's newest version, now and after later releases. An offered version key pins it; a pin never changes. Static unoffered keys refuse. Antigravity Claude tiers have no version choice. |
| `session` | New hire only: `signed-in` (default), `session0`, `console`, `remote`, or an ordered list such as `["remote","console"]`; comma-separated kinds also work. Session 0 remains the fallback; this preference does not create a Windows session. |
| `peer_mail` | New hire only: whether this agent's direct reports may message each other without separate audiences; omitted is true. This controls its report boundary, not its own reach to peers. |
| `auto_cheap_compact` | New hire only: `{enabled, occ}` cold-turn compaction override; `occ` is a fraction kept within 0.05–0.95. Omitted/empty object inherits org policy. This does not change ordinary size compaction. |
| `team_charter` | Optional nonblank standing instructions for the staffed seat's whole team. |
| `audiences` | At most 64 string targets, checked/granted before kickoff under ordinary audience authority. |
| `kickoff`, `kickoff_kind` | Optional first task and `message` default/`question` kind; `request` is retired and refused (legacy `decision`/`status` kinds normalize to `message`). Assignment mail already starts the owner. |

The four creation-only preferences above are refused when restoring a seat; restoration retains its saved values.

For superior insertion omit add_dirs/tools/org_visibility/permission_mode: target effective scope is inherited. New self-parent insertion can be top-level; ordinary placement cannot create a peer of the caller and restored superior placement retains its existing restrictions. Parent work item and target agent name are separate identities.

## Example and outcomes

After checking tier/capacity, unique names and an available first-child index:

```json
{"action":"create","title":"Check draft references","objective":"The draft contains unchecked references. Verify them against current source.\n\nRecord source anchors and remaining limits.","kind":"non-code","name":"draft-checker","tier":"sol","grant":0,"charter":"Own the assigned reference-check docket item and record evidence.","index":0,"add_dirs":[],"tools":{"bash":false,"web":false,"edit":false,"subagents":false,"mcp":[]},"org_visibility":"self","permission_mode":"default"}
```

This intentionally relies on assignment mail rather than kickoff. A restored owner can use action update, existing slug and node, with optional changes; the item must be manageable and the restored seat admissible. A named live node is not a shortcut for assignment and may fail when the composite attempts reassignment to its existing owner.

The result gives `node`, canonical bare `item` slug, paste-ready `ref` (`@ticket:<org>/<slug>`), and the nested `hire` result (with `item` and `item_ref`) plus a committed-together message; copy `ref` verbatim when mentioning the ticket. When the admitted seat lands on a signed-in account currently at its usage limit, the composite still commits (refusing for lack of an account only when no compatible subscription/native login—or configured org-default/saved key or OpenRouter key—is available, rather than for a usage limit) and forwards both `warnings` and structured `limit_warning` (account ID, usage window, percentage and `resets_at`, never owner email) alongside the nested `hire` result; the seat tries its first turn and waits per usage-limit rules if the provider refuses. Inspect cascade/scope/limit/fresh-session warnings and participant notice outcomes. Refusals include missing create scope, missing new-hire explicit fields, unsupported status, insufficient credits, missing/restricted item, invalid audience/account/scope or late ownership validation. All of those roll back the composite; if the response is lost, inspect the tree/item before retrying to avoid duplicate work.

## See also

- [orgtree-docket-items](../docket-items/SKILL.md)
- [orgtree-docket-statuses](../docket-statuses/SKILL.md)
- [orgtree-docket-review-and-attention](../docket-review-and-attention/SKILL.md)

## Fast mode

Staff accepts optional boolean `fast_mode` for its hire/rehire. New hires use the
org's per-tier default when omitted (OFF by default); rehires keep saved speed.
Explicit false overrides the default, unsupported true and non-booleans refuse.
The choice is node-local and recorded with the hire/retool history.
See [fast defaults](../../team/tool-fast-defaults/SKILL.md) for reading defaults
and the top-level-only authority to change them.

## Native replacement-tool opt-in

`tools.orgtree_disabled` is an optional boolean: fresh ordinary hire omission is false; rehire/retool omission keeps the saved value. It restores only the harness-specific Orgtree replacement tools. The caller must already hold it to grant it; parent scope still clamps it. Explicit grants never change org defaults or future hires. Superior insertion inherits its target's scope and still omits scope fields. See orgtree-app > agent-settings > agent-tools-tab for the exact per-harness list and native-question routing. This optional field does not add a sixth mandatory key to the existing five-key hire contract.
