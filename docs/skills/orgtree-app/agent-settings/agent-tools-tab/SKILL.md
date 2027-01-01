---
name: orgtree-agent-tools-tab
description: Explain native tools, Orgtree tool groups and MCP server grants for an agent.
---

Up: [orgtree-agent-settings](../SKILL.md)

# Tools tab

These are per-agent scope settings: `node:tools`, `node:tools.orgtree` and `node:tools.mcp`. The tab has Native tools, Orgtree tools and MCP servers, in that order. Agents explain or suggest grants; they do not change settings themselves.

The field starts from the agent's configured tools. Missing bash/web/edit/subagents switches normalize on; missing `orgtree_disabled` normalizes off, missing Orgtree groups normalize on, and a missing MCP list normalizes to empty. Those normalization defaults are bounded by the superior's effective scope; they do not authorize an unavailable capability. Tool changes wait for Save; see [orgtree-agent-config](../agent-config/SKILL.md) for process and cache effects.

## Native tools

| Toggle | Key | Purpose |
|---|---|---|
| Run commands | `tools.bash` | Terminal commands and programs. |
| Browse the web | `tools.web` | Native web search and opening web pages. |
| Edit files | `tools.edit` | Create/change files, including notebooks, within granted folders. |
| Use helper agents | `tools.subagents` | Temporary helper agents within the native harness. |
| Disabled by Orgtree | `tools.orgtree_disabled` | Explicit opt-in to the replacement tools listed below; off by default. |

These control tools built into the harness, such as Claude Code or Codex. Helper agents are distinct from persistent Orgtree hires. A switch for something the superior lacks shows off, and the hint says so; the user can still turn it on (see [Tools the superior lacks](#tools-the-superior-lacks)). A checkmark is not a promise the chosen harness implements every possible tool; enforcement and availability depend on that harness. Folder grants and file/command permission mode also apply.

## Orgtree tools

| Group label | `tools.orgtree` key | Purpose |
|---|---|---|
| Docket work | `docket` | Read/update work items. |
| Team management | `team` | Staffing, structure, credits, models and agent configuration. |
| Messaging | `messaging` | Mail, inboxes, audiences and attachment transfers. |
| Organization reading | `inspection` | Chart, state, transcript, scratch, working-folder sizes (`orgtree_storage`), tier/org lists and saved usage reads. |
| Watchdogs | `watchdogs` | Persistent watchers. Command watchers also need Run commands. |
| Runtime and accounts | `runtime` | Interrupt/halt/resume, continuation and account marks. |
| User questions and delivery | `user` | Questions, documents, files and requests for scope/credits. |
| Org-modifying tools | `orgmod` | Manage Apps, saved panels and their state; set/remove the org Logo with logging and user undo history; create invite files for the mail hub on this computer (only agents that hold the org mailbox); start a backup of this Orgtree or read its state (`orgtree_backup`). |

Disabled groups remove their tool definitions and corresponding engine-owned instructions. Status reporting and emptying the agent's own `temp` folder (`orgtree_storage`) remain available even with every group off (folder sizes need Organization reading, and emptying agents below or shared folders needs Team management). Staffing a work item needs both Docket work and Team management. A fresh usage refresh additionally needs Runtime and accounts; the saved read belongs to Organization reading. These are capability gates alongside the tools' normal target/audience/ownership checks, not permission to contact the user or modify any agent.

`orgtree_project` is available with **either team or watchdogs**. With watchdogs
On and team Off, its reduced card includes own `release_slot`, `slots`,
`dead_letters`, `retry_dead_letter`, `drop_dead_letter`, `fire_event` and
`listeners`. Slot status shows all holders and the whole line/history, but
other agents' lease IDs are hidden; `held` counts all holds and `own_only` is
false. Reach and lease/job authority still apply. Other project actions and
force release require team. With both groups Off, the project tool is absent
and calls are refused. Missing switches default On; inherited denials apply.
Verified at `2ec8c0e`: `tools/defs.rs`, `tools/treetools.rs::own_slot_status`,
`domain/tool_groups.rs`.

A group the superior has denied shows off; the user can still turn it on, which gives it to the superiors too. Missing group flags preserve on for compatibility; unknown group names or nonboolean values are refused by the engine. See `orgtree-scope-and-permissions` (orgtree-working › team) for effective ceilings and `orgtree-tool-request-scope` (orgtree-working › user) for asking for missing capability.

Org-modifying tools is **on by default**, including existing agents. A missing
orgmod key preserves an explicit legacy logo denial; an explicit orgmod value
takes precedence. The Tools tab retains Save for these changes. Organization Logo It inherits
the same ceiling as other groups. Enabled agents at any depth need neither a user nor
an org-mailbox audience to change their own org's Logo. Details and file/crop limits:
`orgtree-tool-org-logo` (orgtree-working › team).

## Tools the superior lacks

When the user turns on a tool, an Orgtree tool group or an MCP server that the agent's superior lacks, every superior
that lacks it gets it too, up to the top; projects in between are skipped (4.15.0, USER 2026-12-22). The same goes for
**Disabled by Orgtree**, and for a draft hire's Tools tab. Before Save or Hire, the line below the tab names the agents
that are raised, as it does for folders; hover it for what each one gains. Only what the user turned on is passed up: a
tool that is stored on the agent but has no effect, because a superior lacks it, stays that way when something else is
saved. Turning a tool off on a superior still takes it away from everyone below. The organization's hire defaults don't
change. Agents have no such right: they grant only what they hold themselves.

## MCP servers

The list shows registered external servers, with imported harness sources and transport where known. No servers produces **No MCP servers registered**. A checked row means the server is selected and the agent can use it. A server the superior doesn't hold (by name or by the `*` wildcard) shows off and says so; the user can still turn it on, which gives it to the superiors too.

`tools.mcp` is a list of names. A stored `*` means every registered server, including future ones. This tab renders individual toggles rather than an all-servers switch. Turning one off while `*` is held replaces the wildcard with all currently listed names except that server; future servers will then require a new grant. Turning one on in an explicit list adds its name.

**Refresh** rediscovers installed harness configurations and updates the list/source details. While it runs the button is disabled; failure says **Could not refresh MCP servers**. Refresh alone leaves running agents on their existing servers. Saving a server selection reconfigures the agent; it does not install or authenticate a server. Discovery/import details belong to the provider and shared-configuration pages.

Suggest a tool grant for an actual missing capability needed by the task, and whether an agent or the user grants it: an agent can't grant what it doesn't hold, the user can. Suggest Refresh when a newly configured server is absent from the list; a discovered name does not establish a working authenticated connection.

## See also

- `orgtree-scope-and-permissions` (orgtree-working › team).
- `orgtree-tool-request-scope` (orgtree-working › user).
- [orgtree-agent-visibility-access](../agent-visibility-access/SKILL.md).
- [orgtree-agent-folders-tab](../agent-folders-tab/SKILL.md).

## Disabled by Orgtree

The one **Disabled by Orgtree** switch appears after Use helper agents. Its key is `tools.orgtree_disabled`. It defaults **off**, including saved scopes without the field and every fresh ordinary hire. An explicit true restores only the following replacement tools when the native harness offers them. The desk shows the current harness's coverage; changing the switch waits for Save and the next launch boundary.

| Harness | Restored | Not affected |
| --- | --- | --- |
| Claude Code | AskUserQuestion, EnterPlanMode, ExitPlanMode, CronCreate, CronDelete, CronList, ScheduleWakeup, Monitor, RemoteTrigger | Other tool/folder scope; SendMessage and helper/teams tools still follow subagents. |
| Codex | Native request_user_input / requestUserInput requests | Native CLI/mode availability and shell, editing, web and helper scope. |
| Muse | Native user-input questions | Reminder observers, proactive workflows and contributor mode remain off. |
| Antigravity | Nothing: no universal replacement-tool restriction currently applies. | Existing scope hooks. |
| OpenCode/ACP | Nothing. | Build/plan agents, unknown-tool refusals and Code Mode security policy. |

This is an AND-clamped per-agent grant: an agent cannot pass it above its own effective rights, and it has no effect while a superior lacks it. The user can turn it on anyway, for the superiors too. Projects are transparent. It never turns on org defaults or future hires. Retool/rehire omission preserves the stored value; an ordinary hire must explicitly opt in. Superior insertion retains its existing inherited-scope contract.

Native questions and Claude plan approval use the same audience destination as orgtree_ask. A user-audience holder or top-level agent gets a private question card; otherwise the superior receives ordinary question mail and the native call returns without approval, explaining that the answer comes by mail. Direct cards expire after five minutes and allow Decline/Cancel. They grant no extra scope or persistent approval. An Orgtree plan-only permission scope still cannot exit plan mode; its superior must change that scope first. See orgtree-app > desk > ask-cards.

Agent parity: orgtree_hire, orgtree_retool, orgtree_rehire and orgtree_staff all accept the optional tools.orgtree_disabled boolean within their ordinary scope/management authority.
