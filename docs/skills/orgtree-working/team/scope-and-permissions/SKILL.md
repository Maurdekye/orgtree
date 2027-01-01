---
name: orgtree-scope-and-permissions
description: Interpret effective folder, tool and permission grants and request an authorized change when they block the task.
---
Up: [orgtree-team](../SKILL.md)

# Effective capability

Scope combines granted folders, native-tool switches, external MCP servers, Orgtree tool groups, organization visibility and permission mode. The effective value is clamped through the ancestor chain and org ceiling; a broader stored value is not evidence that the worker can use it. Read [state inspection](../../inspection/tool-state-inspect/SKILL.md) for actual effective fields and [visibility](../../inspection/visibility/SKILL.md) for the chart/read boundary.

Folder entries distinguish read-only (`ro`) and writable (`rw`). A parent's read-only folder cannot become a child's writable grant. A scope edit may affect descendants or intermediate managers; the exact additive/removal and propagation rules live in [retool](../tool-retool/SKILL.md). Org/team shared folders have their own position-based grants; see [shared folders](../../workspace/shared-folders/SKILL.md).

## Reports' folders

Since 4.10.3 an agent holds the working folder of every agent below it by position: reports and their reports at every depth, retired ones too while they are still recorded below, never peers or superiors. They join its folder list at launch, read and write when the seat may write its own folder (read-only for a seat without the edit tool or in plan mode), and are never stored or shown in the Folders tab. Codex gets them as further writable roots of its workspace-write sandbox. Claude Code's read-only rules cover its file tools only, as for any read-only grant. The startup instructions state this rule once and never list the folders, and a report's AGENTS.md is not delivered to its superior. A report's skills never become its superior's: reports' folders are not scanned for the superior's skills. One exception follows from that: Claude Code loads `.claude/skills` from every folder it is given, so a Claude Code superior is not given a report's folder that holds `.claude/skills` (the engine logs it; read scratch and attachments still reach it). Every other harness, and every other report folder, keeps full read/write access. A hire, retire or move below an agent changes its folder list, so its warm CLI is replaced at the next turn, with the session resumed.

In a very large team the farthest reports' folders are left out of the native list once their paths pass about 24,000 characters (roughly 600 folders), so that a Claude Code command line stays under Windows' 32,767-character limit. The engine logs how many it left out. Those folders stay reachable through [read scratch](../../inspection/tool-read-scratch/SKILL.md) and mail attachments.

A file in a report's working folder may be attached to mail, to outside `@net:`/`@org:` addresses too, within the usual size limits. A report's granted folders, such as a repository, are not: outside attachments still come only from your own working folder or a report's. Links leading out of a report's folder are refused after the path is resolved.

Native switches are bash (shell), web (web capability), edit (file editing), and subagents (provider-native helpers). MCP grants name external servers; they are separate from the engine's own groups. A disabled capability may remove tool definitions and also refuse an invocation retained from an older turn. A charter mentioning an unavailable tool does not restore it.

| Orgtree group | Gated tools, omitting the orgtree_ prefix |
| --- | --- |
| docket | work; staff also needs team. |
| team | hire, rehire, retire, dissolve, move, reorder, rename, reallocate, switch_model, cheap_compact, compact, retool, swap, self_subjugate, fast_defaults; staff also needs docket. |
| messaging | message, send_notice, inbox, audience, transfers. |
| inspection | chart, state_inspect, usage, list_tiers, list_orgs, read_transcript, read_scratch. |
| watchdogs | watchdog. |
| runtime | Interrupt another agent, halt, unhalt, thaw, continue_on, account_mark; controlling a descendant's DnD with status also needs runtime, as do usage refresh and list_tiers refresh=true. Self status/DnD and ordinary cached tier reads retain their separate availability rules. |
| user | ask, withdraw_ask, present, send_file, request_credits, request_scope. |
| orgmod | apps; org_logo: set/remove this organization's Logo, logged and undoable; hub_invite: invite files for the mail hub on this computer, which also needs the org mailbox; backup: start a backup of this Orgtree or read its state. |

`orgtree_project` is available with **either team or watchdogs**. With watchdogs on and team off, it exposes your own `release_slot`, full `slots` coordination status (other holders' lease IDs hidden), `fire_event`, `listeners`, and `dead_letters`, `retry_dead_letter`, `drop_dead_letter`. Project reach, lease ownership and action-specific checks still apply. Configuration, force release, removing another agent from the line and the other project administration actions require team. With both groups off, the project tool is absent and calls are refused. See [orgtree-tool-project](../tool-project/SKILL.md) for the exact fields. Missing switches still default on; inherited denials still apply.

Status, next-turn inspection, session inspection/selection, self-interrupt and emptying your own temp folder (`orgtree_storage`) remain available without a tool-group grant. Its sizes need inspection, and emptying the temp folders of agents below you needs team. Interrupting another agent still needs runtime authority. Missing group switches default on; explicit ancestor denials remain effective. The scope API rejects unknown group names and non-boolean values.

Permission modes form the engine hierarchy plan < default < acceptEdits < bypassPermissions, bounded by ancestors. The staffing tool schema offers the latter three. Headless agents cannot answer an interactive plan/approval workflow merely because a guide names it. Each harness maps these modes differently; see `orgtree-harness-claude-code` (orgtree-app › providers), `orgtree-harness-codex` (orgtree-app › providers), `orgtree-harness-muse` (orgtree-app › providers), `orgtree-harness-opencode` (orgtree-app › providers) and `orgtree-harness-antigravity` (orgtree-app › providers).

On the Claude/Codex lanes whose startup instructions describe the sensitive-path gate, writable grants alone do not clear protected components such as .git, .claude, .cargo and .vscode. A required approval can fail headlessly at a non-bypass mode. Use normal git operations for git's own internals, not manual lock-file manipulation or path respelling. This is not a universal claim about every harness's protected-path system; read the active lane's instructions.

The user can grant an agent a folder, tool, tool group or MCP server its superiors lack; the superiors get it too (tools since 4.15.0). An agent can grant only what it holds.

For a genuinely needed missing capability, use [request scope](../../user/tool-request-scope/SKILL.md) when that tool is available. Without its user group, ask your superior to grant the scope; do not work around the restriction. User settings are explained in `orgtree-agent-visibility-access` (orgtree-app › agent-settings), `orgtree-agent-folders-tab` (orgtree-app › agent-settings) and `orgtree-agent-tools-tab` (orgtree-app › agent-settings).

## See also

- [orgtree-tool-request-scope](../../user/tool-request-scope/SKILL.md)
- [orgtree-tool-retool](../tool-retool/SKILL.md)
- [orgtree-visibility](../../inspection/visibility/SKILL.md)

## Restoring replacement tools

The optional `tools.orgtree_disabled` boolean is a fifth native-tool switch. Unlike bash/web/edit/subagents it defaults false, including absent/legacy fields and fresh ordinary hires. It is AND-clamped through agent ancestors; transparent projects pass it through and the org ceiling permits an explicit grant. Retool/rehire omission preserves the stored value. Grants never enable it in org defaults or future hires. Superior insertion inherits scope as before.

It restores Claude's native question/plan/scheduling replacement tools and Codex/Muse native questions, only when offered by that harness. It does not override another tool switch or an audience. Native questions route to the same destination as orgtree_ask; a superior-routed request returns without native approval and the answer comes by mail. The agent Tools glossary page lists every covered tool and the unaffected Muse/OpenCode policies.

## Org-modifying tools (4.5.0)

The orgmod group covers Apps, Logo, mail hub invites and backup. Its inherited denial removes all four tools. The old logo key is accepted as a fallback when orgmod is absent; explicit orgmod takes precedence. Apps cannot choose another org or execution identity, and declaring an HTML capability is not a grant.
