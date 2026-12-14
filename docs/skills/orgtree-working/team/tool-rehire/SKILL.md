---
name: orgtree-tool-rehire
description: Restore an archived descendant with retained context and optional placement, scope and task overrides.
---
Up: [orgtree-team](../SKILL.md)

# orgtree_rehire

Requires `team`. Use to restore useful expertise; to inspect its knowledge without running it, read the archived agent's [transcript](../../inspection/tool-read-transcript/SKILL.md). For a new role without useful retained context use [hire](../tool-hire/SKILL.md).

## Parameters

`node` is required: the archived descendant's current name. Omitted overrides retain stored values; you must still have authority over that identity. A live authorized target returns a no-op warning and cost 0.

| Optional parameter | Effect |
| --- | --- |
| `grant` | Nonnegative integer; default stored grant. Seat plus grant must fit the new parent; cascade obeys the actor's allocation boundary. |
| `target` | New parent within your team. Default old parent if live, otherwise nearest live ancestor. A destination must be live and outside the restored subtree. |
| `hire_type` | `subordinate` default; `superior` restores above a live authorized target and inherits its effective capability scope. Rehire has no new-hire self-parent top-level exception. |
| `name` | Optional new unique valid name, same name rules as hire; references to `node` use the old name. |
| `charter`, `team_charter` | Replace supplied nonblank role/team instructions; omitted/blank strings leave stored text. |
| `add_dirs` | **Whole replacement folder list**, not additive; `[]` removes the list. Each `{path,mode}` uses `ro`/`rw` (default `rw`). Omit to keep folders. |
| `tools` | Supplied keys merge into stored tools: `bash`, `web`, `edit`, `subagents`, `mcp`, and Orgtree group booleans. Omitted keys remain, subject to effective scope. |
| `org_visibility` | Supplied `self`, `team`, `subtree`, `full`; ordinary rehire validates grants against your capability. |
| `permission_mode` | Supplied `default`, `acceptEdits`, `bypassPermissions`; bounded by inherited capability. |
| `effort` | A level this tier/harness/login offers (`persistent` is Astra 6.3's 24-hour, no-silence-limit mode for long, uninterrupted deep work—weigh its long-turn cost and use it only where the model lists it; `orgtree_list_tiers` gives each tier's `efforts` and per-version `version_efforts`); `""` clears the override to inherit. When omitted and the restored tier, `model_version`, or account does not offer the seat's stored explicit effort, Orgtree clamps and stores the closest supported level, returns `effort_adjusted: { "from", "to" }` with a warning, and notes the adjustment in the restoration notices; inherited effort stays inherited. |
| `account` | Optional provider account id. **Omitted**: retains a valid, compatible stored binding (including a valid saved metered API key or an account currently at its usage limit) and keeps an unbound seat on a valid compatible native login. If a **saved binding** is signed out, inactive/turned off, org-disallowed or no longer offers the model/version, Orgtree falls back to a compatible signed-in native or subscription login (or an eligible OpenRouter key for OpenRouter), preferring room then soonest reset, and returns a substitution warning naming the unavailable saved account and chosen replacement. If an **unbound seat's native login** is signed in and org-allowed but does not offer the model/version, Orgtree falls back to a compatible signed-in subscription with a substitution warning; if the unbound native login is signed out, inactive/turned off or org-disallowed (or the tier is OpenRouter), Orgtree selects a compatible signed-in subscription (or OpenRouter key) without emitting a substitution warning. Omitted rehire never auto-picks a metered non-OpenRouter API key—a compatible metered key alone is insufficient unless it is already the seat's valid saved binding, so omitted rehire refuses when no compatible signed-in subscription/native login (or OpenRouter key) is available and requires naming the key explicitly. **Explicit**: validated strictly as named and never silently substituted (`primary` selects the provider's own login and cancels an older queued account choice; for OpenRouter, `primary` resolves to an eligible key). When the chosen account is at its usage limit, the rehire still proceeds and returns `warnings` and `limit_warning`. It does not itself thaw an independent usage freeze. |
| `account_fallback` | Set the per-agent fallback override. |
| `clear_account_fallback` | True removes the override, using org default; takes precedence over account_fallback. |
| `audiences` | Up to 64 string targets, granted under ordinary authority in the composite. |
| `work_item` | Assign an existing item; staffing a backlog opens it. |
| `kickoff`, `kickoff_kind` | First task text and `message` default or `question`; `request` is retired and refused (legacy `decision`/`status` kinds normalize to `message`). |

Superior rehire must omit `add_dirs`, `tools`, `org_visibility` and `permission_mode`; they come from the target. Its optional `target` names the insertion anchor in this mode. Existing stored effort/account choices remain subject to admission checks.

There is **no `index` parameter**: passing index is refused. Ordinary restoration appends to its destination's live sibling order; superior restoration uses the anchor's old position. Use [reorder](../tool-reorder/SKILL.md) after restoration if needed. The standalone rehire schema does not expose a new `tier` or `harness` field; use the offered tools rather than undocumented operation arguments.

## Lifecycle and refusals

Projects can also be restored. `target` chooses a live destination, and
`hire_type: "superior"` inserts the project above the live target at that
target's old position. Authority and cycle checks apply to either kind.
Without explicit placement, a project retains its original live parent;
if that parent is retired, choose a live destination explicitly. The user
may restore at the root; an agent cannot create a root peer.
Project identity and saved policy remain, its seat costs zero, and its
retired members stay retired. Model, account, grant and agent scope fields
are refused on projects. A live project with placement/name overrides is
refused with directions to use move/reorder/rename; a plain live restore
remains a no-op.

Rehire makes the selected identity live, clears its halt and reserves its current seat/grant. It resumes watchdogs paused by archival and requests a runtime wake; pending mail, assignment or kickoff supplies the work. It does not resurrect the entire former subtree. A recoverable conversation is retained; an unrecoverable session starts fresh with a handoff and saved history. Do not promise a provider cache hit or miss from restoration alone.

Invalid authority, destination inside the archived subtree, insufficient credits, unknown/incompatible account, unavailable provider/tier and scope above the caller are refused. A top-level caller may restore descendants under its team, not create a top-level peer with `target: "user"`. Superior restoration above a top-level target remains user-only.

```json
{"node":"draft-checker","kickoff":"Resume the existing docket item after reading its latest scope."}
```

This assumes draft-checker is an archived descendant with an admissible stored configuration. Inspect the returned node, warnings and cascade, including resumed-watchdog or fresh-session warnings. The hire/assignment/audience/kickoff composite rolls back on a late refusal.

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

## Native replacement-tool opt-in

`tools.orgtree_disabled` is an optional boolean: fresh ordinary hire omission is false; rehire/retool omission keeps the saved value. It restores only the harness-specific Orgtree replacement tools. The caller must already hold it to grant it; parent scope still clamps it. Explicit grants never change org defaults or future hires. Superior insertion inherits its target's scope and still omits scope fields. See orgtree-app > agent-settings > agent-tools-tab for the exact per-harness list and native-question routing. This optional field does not add a sixth mandatory key to the existing five-key hire contract.

`model_version` may be `"latest"` or an offered version key of the tier the seat comes back on; omitted, the seat keeps its saved setting (latest stays latest, a pin stays), and a rehire onto another tier starts on its latest. New-hire-only `session`, `peer_mail` and `auto_cheap_compact` overrides are refused on restoration; omitted values retain the seat’s saved preferences.
