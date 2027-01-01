# Managing agents

[Documentation](../README.md#documentation) · [Previous: Workspace](workspace.md) · [Next: Messages and work](messages-and-work.md)

Start with an agent that can do the task. Add a coordinator and specialists when several pieces can proceed independently or one agent needs help organizing them. A larger tree brings more capacity, but also more communication and supervision.

## Read reporting and placement

An agent's **superior** is the nearest agent above it, skipping projects. Its **reports** or **subordinates** are the agents that report directly to it through any intervening projects. With no agent above it, an agent is top-level and reports to you, even when physically inside a project.

**Descendants** are all agents/projects below a node at every depth. A **subtree** includes that node too. **Parent/child** and **sibling/peer** describe immediate physical placement: peers share an actual parent. Two agents can share a superior across different projects without being peers. This distinction matters for contact permissions and bulk actions.

## Choose a role and hire

In **App settings > Display > Desk**, **New hires go** chooses **End**,
**Start** or **Centre** (default when unset) for new agents and projects across
your organizations. An explicitly saved choice is kept.
Centre goes just after the middle of the existing live direct reports: with
three, A B **[new]** C; with four, A B **[new]** C D. Projects count as reports;
retired nodes and grandchildren do not. This applies to ordinary tokens/menus,
the compact hire sheet, Quick chat and immediate Staff. Existing nodes,
side/above tokens, moves and template order retain their placement. Circular
view uses the same sibling position within the team's arc.

Hiring above an existing agent puts the new manager in that agent's sibling
position and moves the agent's whole subtree below it. Neighbouring siblings
stay in order, including when ordinary Centre hiring placed the target in the
middle of the row. This also preserves the order of imported siblings that
share the same saved position.

Next to it, **Open desk after manual hire** is On by default. Turn it Off to
keep your current view when a canvas hire or Quick chat finishes. The agent
is still created, Quick chat still sends its task, and a successful draft
closes. Side and above hires follow the same choice. You can open the new
agent yourself whenever you want. Creating projects, the compact hire sheet
and immediate Staff keep their existing behavior without an automatic jump.

Hover the intended superior's card and choose a hire token. The dashed draft lets you set a name, model, grant, charter and permissions before **Hire**. Project drafts also retain each gear-menu change immediately; only **Create** creates the project. Agents can include a model-version pin, desktop-session preference, direct-report mail policy and cold-turn compaction override in the original hire request. Restoring a seat keeps these saved preferences. When only an unconfigured metered API key can run the chosen model (the organization's default account cannot, and no signed-in subscription can), no account is picked: the draft card says **choose account** and the hire waits until you pick one. A metered key configured as the organization's default is used as usual, and an OpenRouter model is placed on one of its keys. A hire given a folder its superior does not hold grants that folder up the superior chain rather than being refused. Charter presets include **Implementer** and **Integrator**: an implementer can hand finished work to an integrator pool that rebases, builds and tests it (see the dev-team workflow in the glossary, `orgtree-workflows`). A charter describes the standing role; a message gives the immediate task. Each change in the draft's permission gear is saved to the draft immediately while the menu stays open. Closing it keeps those choices; only **Hire** creates the agent. Live-agent settings still require **Save** for changes that can retool or restart an agent.

The draft gear has **General**, **Model**, **Scope** and **Tools** tabs like an existing agent. Set team instructions and peer mail, version and effort, speed when supported, account/fallback, fresh-conversation policy, credits, file access, desktop session, folders and tools before hiring. Closing or switching tabs keeps each edit. Editing instructions in the gear turns selected presets into editable text. Superior drafts inherit their target's folders, tools, visibility and file access. Usage, Activity, History, current session, queued model switches, scratch actions and lifecycle controls appear only after hire.

Agent and project draft settings omit the bottom Close button. Dismiss them
through the **X** in the top-right header, Escape or clicking outside; your staged
edits remain. The project draft settings fit their content and scroll when the
window is too short to show it all.

For a research task, a useful charter might ask for sourced findings and explicit uncertainty. For a developer, name the repository, scope of changes and expected verification. Avoid copying the same long policy into every charter: put a team-wide rule in team instructions and an organization-wide rule in org instructions.

The provider-grouped tokens reflect current availability. On an ordinary enabled token, its tooltip shows the seat cost as `(-N)` (or `(free)` for a zero-cost seat). When every signed-in account for a model is at its usage limit, its token stays enabled with a limit warning instead of disabling; on both disabled tokens (missing sign-in, entitlement, disabled provider or capacity restriction) and limit-warned tokens, the seat cost sits beside the model name in plain credit words (`(free)`, `(1 credit)`, `(N credits)`) before the reason or warning rather than trailing as `(-N)`. The engine validates again when Hire is submitted. If it refuses, the draft remains available to correct.

**Quick chat** is the short form: select a model, effort and superior, attach material if needed, and send one message to hire a new agent with that task. It has no separate charter field. Use the existing desk to continue an existing task. A later attachment failure can occur after the hire, so inspect the new card before retrying.

## Understand seats and credits

Credits reserve concurrent staffing capacity. They are separate from provider tokens, subscriptions and money.

| Term | Meaning |
| --- | --- |
| Seat | Capacity reserved for the agent's model tier. |
| Grant | Capacity assigned to that agent for its own team. |
| Free | The part of its grant not already committed to live reports and their teams. |

A live agent can hold capacity while idle, halted or waiting for a provider reset. Retiring finished expertise returns capacity; merely stopping its turn does not. Reuse an existing agent when its context fits the work, and rehire archived expertise rather than creating a duplicate solely to recover an old conversation.

The **Credit grant** bar in Scope saves when its gesture commits, independently of the form's Save. Escape cancels an unfinished gesture. The minimum protects capacity already held by reports. The visible scale can grow during dragging; it is not permission to exceed the engine's live limit. Arrow keys adjust it, with Home/End selecting the available bounds.

After a successful grant change, the next edit uses that accepted value while the tree refresh is pending: 5 to 10 followed by 12 adds five credits and then two. A refused change keeps the previous grant. Draft settings stage the absolute grant until Hire.

Projects cost no seat and hold no independent grant. The credit display passes through nested projects to the agents below them. [Settings and usage](settings-and-usage.md) explains the app's credit-bubbling preferences for your own staffing changes.

## Give the agent the right access

Open **Agent settings > Scope**. Choose the folders and tool capabilities needed for the task, then review any warning about expanding access above the agent.

### Folders and permission mode

Add a typed path with **add**, or use the folder picker. New entries start writable; switch to **RO** before Save when read-only access is intended. Removing an entry revokes access; it does not delete the files. The edited desktop list replaces that agent's configured folder list, so inspect the whole list before saving.

In the desktop app for an organization on this computer, browsing opens the operating system's native folder dialog (which can also create a new folder and starts at the typed path when it already exists). For a remote organization or in a browser without the desktop bridge, Orgtree opens its in-app chooser so you browse the **engine computer** instead: enter a folder and choose **select this folder** (existing directories only; after a failed navigation, verify the displayed path before selecting the previous folder still shown). In both cases, choosing a folder only stages the entry in the form, and **Save** applies the grant.

An agent also holds the working folder of every agent below it without a grant, read and write when its own settings let it write (read-only otherwise): it can open its reports' files with its own tools, see their pictures with `orgtree_read_scratch` and attach their files to mail, including to you. These folders are not listed in the Folders tab and need no Save. Two exceptions: a Claude Code agent is not given a report's folder that holds `.claude/skills`, so that the report's skills don't become its own, and in a team of several hundred agents the farthest folders can be left out; `orgtree_read_scratch` and mail attachments still reach both.

Folder and tool grants are bounded by the organization and the agent's superiors. The human settings form can expand intermediate grants to carry a new grant down the tree, and previews that expansion only for the fields you have edited: the full warning shows on the Scope and Tools tabs, and a one-line note above Save shows on the other tabs while a raise is pending. A folder an ancestor already covers through a parent folder raises nobody. Restricting a parent restricts descendants' effective access even if a wider configured value is retained below it.

| File and command access | Intended use |
| --- | --- |
| Read only | Investigation without changes. |
| Ask before changes | Approval before changes under the harness's policy. |
| Allow normal changes | Ordinary editing within the granted scope. |
| Unrestricted access | Removes approval prompts where supported. Choose deliberately. |

The harness and Windows session determine actual sandbox and approval enforcement. A writable folder alone does not enable a disabled edit tool, and a permission label does not establish identical protection across every harness. Compare routes in [Providers, models and tools](providers-and-tools.md).

For **Muse with normal write access in Windows Session 0**, Orgtree disables Muse's OS sandbox. Native shell/file operations can exceed granted folders without an approval callback. A normal-write Muse CLI hosted in the signed-in session keeps the sandbox; read-only and Unrestricted have separate policies. Check actual CLI placement and the [Muse permission reference](skills/orgtree-app/harnesses/harness-muse/SKILL.md#tools-permissions-and-sandbox) when folder confinement matters.

### Visibility and tools

**Visible agents** chooses Only this agent, Its team, Its team and all reports, or Everyone. Visibility controls what can be read. It does not grant management authority or permission to message everybody.

**Tools** separates:

- Native tools: commands, web browsing, file editing and temporary harness helper agents.
- Orgtree groups: docket, team management, messaging, organization reading (including folder sizes), watchdogs, runtime/accounts, user delivery/questions and org-modifying tools (apps and saved panels, the organization logo, mail hub invites and starting or checking backups; on by default, including for existing agents, and an old explicit logo denial still applies).
- Registered MCP servers, selected individually within the superior's grant.

Temporary helper agents are different from persistent Orgtree hires. A discovered MCP server still needs installation/authentication and an explicit grant; refreshing its list alone does not reconnect every running agent. See [Providers and tools](providers-and-tools.md).

### Opt into native replacement tools

**Native tools > Disabled by Orgtree** is an opt-in to tools Orgtree normally replaces with its own coordination. It defaults **off** for ordinary new hires and is absent from org hire defaults. Turning it on waits for Save and the next launch boundary, within ancestor permission ceilings; granting it to a manager does not turn it on for future hires.

The hint describes the chosen harness's coverage. Claude can restore native questions, plan-mode and scheduling/monitor tools. Codex and Muse can restore supported native user-input questions. Antigravity and OpenCode currently restore nothing through this switch; their existing scope/security policies remain. Muse reminder observers, proactive workflows and contributor mode remain off. Other folder/tool grants still apply.

Native questions follow the ordinary question destination: direct user access produces a private card; otherwise the superior receives question mail and the native call returns without approval. A Claude plan must receive explicit approval, and an Orgtree Read only/plan scope still needs a superior's scope change before it can leave that mode. The opt-in adds neither an audience nor persistent approval. See [question cards](messages-and-work.md#answer-questions-and-permission-requests).

## Edit instructions and save carefully

The **General** tab (called Charter before 4.5.11) has personal **Instructions** and **Team instructions**. Team instructions reach the agent itself and agents below it. The separate **Subordinates may message each other** switch controls direct sibling mail under that parent and is on by default. It does not inherit down the tree; [Collaboration](collaborating.md) explains audiences and project peer mail.

The **General** tab opens with the agent's **Name** and **Agent actions**; a project's Name and **Project actions** open its **General** tab (called Project before 4.5.11) the same way. Switching settings tabs preserves local edits. **Save** applies the buffered configuration; **Cancel** discards remaining draft edits. Rename, grant-slider gestures, agent actions and queue-cancellation controls have their own submission paths and are not undone by Cancel.

Scope/instruction changes can replace an idle process; a running turn normally finishes before reconfiguration. Startup text and capability changes can affect cached input reuse. A full settings Save is broader than an effort-only or speed-only desk action. If a multi-step save fails, check the current values before repeating it: an earlier step may have succeeded. One press of **Save** applies the change and closes the dialog; while it runs the button reads **Saving...** and ignores a second press. A text-only change (charter, instructions) no longer restarts a Claude agent's CLI: the changed text reaches it as one extra block on its next turn, so the prompt cache is kept; changes to tools, folders, model or account still restart it. When a save restarts an idle Claude agent, the new session starts in the background and mail arriving meanwhile starts its turn without waiting. The settings notice in the transcript or inbox names what changed on one line (folders, tools, effort, account, harness and so on), with longer changes folded beneath it and instruction changes shown as a diff; a save that changed nothing writes no notice.

**Rename** is its own action: the button is always shown and stays disabled until the name is changed (the same holds for projects and saved panels). Use a unique short name made from letters, digits, hyphens, underscores or periods. The runtime's stored scratch path remains authoritative; do not assume renaming moved its folder on disk. Open the scratch folder through the menu.

At the bottom of **General**, the **Storage** group shows how much room this agent's working folder takes—and, when it has reports or a shared team folder, the total with everyone below—along with how much of it is temporary, with **Measure again**, **Empty temp folder** and **Empty all temp folders**. Emptying acts immediately (independent of **Save**), shows how much it frees and asks first, warning if another agent shares the folder or if affected agents are currently working. See [Temp folders](settings-and-usage.md#temp-folders).

## Change model, effort or account

Click the desk's model mark for the model picker, or use **Settings > Model** for model, version, effort and account together. Choosing a model from the desk picker uses its latest version and an eligible account: the native login when usable, otherwise the compatible managed account named by the picker. Choose a specific account or version in settings when needed. Two agents on the same model can differ because of past upgrades: a seat keeps the credit price it was hired at until it is rehired or moved to another model (Terra seats hired before 4.4.6 keep 2 credits, Fable seats hired before 4.5.13 keep 10, Astra seats hired before 4.6.2 keep 10), and since 4.6.3 an agent is either on **latest** or pinned to a version. Agents that were pinned automatically (hired on 4.5.10 to 4.6.2 without choosing a version) became **latest** then, while versions you chose stay pinned. If your account or Codex CLI (older than 0.159.0) cannot run GPT-6.1 Terra, pin the agent to Terra 5.6 under **Settings > Model > Model version**.

Busy model/account changes queue for the turn boundary. The next-turn badges show the request, not a change already applied to the current call. To cancel a queued model or account change, explicitly choose the currently serving value again. An untouched Save preserves the queue.

Cross-provider switches start a fresh session with a handoff summary. Scratch files, mail and saved history remain with the agent, but they are not a promise of identical conversation context or a cache hit. Switching a model-server route between different harnesses also needs a fresh session. A more expensive seat must fit the available credit allocation.

**Harness**, for OpenRouter and language model server agents, chooses the CLI that runs the agent: **Follow key** or **Follow server** uses its key's or server's harness and follows its later changes, or pick an installed harness of its own. The change applies at its next turn, on a fresh session that starts with a summary; a running turn is never cut off. If the same save moves the agent to another provider or server, choose its harness after that change is saved. The hire dialog's Model tab has the same row for a new agent, and an agent's superior can change it with `orgtree_retool` (an agent cannot change its own).

**Thinking effort** chooses among the model's offered levels. Inheritance uses the organization's effective level; unsupported saved levels are mapped to a supported launch level. Higher effort can affect time and usage. A supported Claude agent receives an effort change at once, whether it is working or idle, and keeps its CLI and session: changing only the effort never restarts a Claude CLI (one that has exited or does not answer is replaced, and its next turn starts at the new level). Other harnesses apply it from the next turn. A sent control request does not prove the provider applied it. A full settings Save that changes more than effort can still replace the process.

Hovering over the effort bar previews a level's label without changing the
setting. A click or drag commits on release, when the preview clears and the
label returns to the chosen or inherited level.

Managers can check an agent's effort too: the agents' inspection tool shows the effort each agent's turns use and whether it was set on the agent, comes from the organization's default or the built-in default, or isn't supported by the model, and their organization chart shows it next to the tier.

**Fast mode** is separate from effort. Where supported, the lightning button saves a next-turn speed preference immediately. It can use more provider allowance. The serving fast badge and a queued next-turn fast badge describe different times. Unsupported routes hide or refuse the option. Hire defaults affect new hires and Quick chat, not existing agents or rehires.

**Account** chooses an allowed login. An unavailable saved login is shown rather than silently replaced. On a usage-limit frozen live agent, picking an eligible account and saving acts like **Continue on**: it checks the destination under continuation gates, releases the freeze, resumes held work (replaying any held request), and starts a new prompt-cache namespace when the account lane changes; an ineligible destination refuses with the continuation reason rather than a frozen-seat denial. Non-frozen seats and authentication/balance freezes keep their ordinary account-change behavior. The **Switch accounts when limited** override can follow the org default, enable fallback or disable it. Fallback is off by default and has provider-specific eligibility and billing rules; read [Providers and tools](providers-and-tools.md) before enabling it.

## Hold mail for focused work

The desk header's **DND** hover tooltip briefly explains that it holds non-urgent mail while urgent mail still arrives, and how to turn the hold on or off.

Use **DND** in the desk header to hold non-urgent mail during the current turn. If the agent is idle, it arms **DND next turn**: opening mail starts that turn normally, then the hold applies. The card/desk badge distinguishes armed from active DND. Arming is not yet an urgent-mail bypass target.

Turning DND off clears active or armed state and releases held mail at the harness's next supported delivery boundary, without interrupting/restarting the turn. Large input remains ordered across bounded follow-up deliveries. The target agent can clear its own hold, and authorized agent superiors can control descendants at any depth. A hold set by you is not irrevocable. Active DND also clears when the turn actually ends; it is separate from Halt, freeze and the organization's outside-mailbox mode.

Only urgent mail bypasses an active hold. User and superior ordinary mail wait too. An agent can explicitly read selected held mail itself. See [Messages and work](messages-and-work.md#continue-a-conversation) for the composer urgency control and [Collaboration](collaborating.md#choose-an-outside-mailbox-mode) for organization-wide outside DND.

## Stop, pause or finish work

The desk header's **retire** and **dissolve** hover tooltips explain their scope, released credits and retained history/files. An agent with a live team offers dissolve; a leaf offers retire. A project's dissolve includes the project and every agent under it; restoring the project alone does not rehire all former members. These buttons still open a confirmation.

| Action | Result |
| --- | --- |
| Stop / interrupt | Ends the current turn. Later mail or another wake can run the agent again. Already completed file or external actions remain. |
| Halt | Keeps the agent stopped until Unhalt. Waiting mail stays queued; its seat remains reserved. |
| Retire / dissolve subtree | Archives a seat or team and releases its live capacity. Each retired agent's [temp folder](settings-and-usage.md#temp-folders) is deleted; the rest of its folder and shared folders stay. Review the whole counted subtree before confirming. |
| Rescind | Retires an agent together with its subtree and removes its stake from the superior's grant, rather than returning that headroom. Offered only for an agent that has a superior; for a top-level agent, Retire and Dissolve do the same. |
| Rehire / Restore | Admits archived expertise again with retained context where available, keeping a valid saved login (even at its limit) or falling back to another compatible signed-in subscription/native login (or OpenRouter key) when the saved or native login is unavailable. It is not a guarantee that every former report is restored. |
| Delete permanently | Removes the counted records after destructive confirmation. It cannot be undone and does not promise to erase all session files left on disk. |

When you restore a retired agent in the desktop app (**rehire** / **Restore**), Orgtree sends no explicit account override: it keeps the agent's saved account (including a valid saved metered API key) whenever that login is still signed in/active, allowed by this organization and offers the model/version—even if that account is currently at its usage limit (displaying a limit-warning toast and letting the restored seat try its turn). If a **saved** account has signed out, been switched off, been disallowed for this organization or no longer offers the model/version—or if an unbound seat's signed-in native login does not offer the model/version—Restore automatically places the seat on another compatible signed-in subscription/native login (or OpenRouter key), preferring room then soonest reset, and reports the substitution in a warning toast. If an **unbound** seat's native login is signed out, switched off or org-disallowed, Restore can select a compatible signed-in replacement without showing a substitution toast (a limit-warning toast still appears if the chosen login is at its limit). Omitted Restore never auto-picks a metered non-OpenRouter API key: a compatible metered key alone is not enough when falling back from an unavailable saved or native login, so Restore refuses unless a compatible signed-in subscription/native login (or OpenRouter key, or the seat's own valid saved key binding) is available. Passing an explicit account in an agent rehire call remains strict and is never silently substituted.

Team and root menus offer bulk actions. They show the counted targets and report skipped or failed entries. Existing labels such as **all subordinates** cover descendants at every depth while leaving the selected root live; **subtree** includes that root. A project has no running turn itself: control its agent members, or use the relevant team action. For an emergency, see [Operating and troubleshooting](operating-orgtree.md).

The Chat transcript also records the agent's own state changes as compact lines naming the state that just ended and how long it lasted — `Active for 32s`, `Idle for 19s` — so where its time went, and how long it sat halted, frozen, blocked or idle, reads in place. A state that lasted under a second leaves no line (it is still on the Activity tab). Hover a line for the exact instant the next state began.

Retirement does not complete unfinished docket items. Hand off their owners and next steps first. Archived cards remain visible unless the display option hides them; finding one in the retired list is different from rehiring it.

## Reorganize a team

Drag a card to move it and its subtree, or use the available Team controls for reordering and other structural changes. Moving existing work transfers its capacity; it does not fund a duplicate. A new ancestor chain can change effective scope, inherited instructions and shared folders.

The superior-insertion hire creates a new manager above a target. Its scope is inherited for that insertion; it is not the same as freely configuring an ordinary child hire. Inspect the proposed seat/grant and target before confirming. Projects can group teams without adding a model seat; [Projects and automation](projects-and-watchdogs.md) covers their purpose.

Reporting, effective scope, funding and lifecycle operations follow the complete nested chain. Outer restrictions remain effective in deep layouts. Malformed cycles or inconsistent concurrent state are refused instead of silently applying a partial chain. When two changes to the tree (retires, moves, audience grants, imports, undo) collide, Orgtree retries them by itself up to ten times; one that still collides is refused with "… collided with other changes made at the same moment … nothing changed. Retry it." Nothing of it was applied, so you can simply try again. A retryable contention refusal rolls back that operation; inspect its reason and current state before retrying, rather than assuming a fixed completion time.

## Export, import and duplicate

Right-click an agent, team or project on the canvas for these three. To import at the top level of the organization, right-click the switchboard and choose **Import…**.

- **Export…** saves it as one zip file: only that node, or it and everything under it, with its settings, charters, credits, scratch and team folders (leaving out top-level [temp folders](settings-and-usage.md#temp-folders)), transcript and history, CLI session, documents, docket items and watchdog definitions. Files outside its folders are left out, and nobody is interrupted. When it is finished the Save dialog opens by itself, in Downloads. An export holds at most 256 GiB. To hand a team to another organization on this computer, an agent can export it and mail the file to that organization (`@org:<slug>`): mail between organizations on this computer can carry files up to 256 GiB, and an agent there imports it from the attachment.
- **Import here…** creates what a file holds directly under the node you chose, in this or another organization. The dialog first says in one sentence what will be created and what it costs. A taken name is numbered, as a hire's is. Imported agents arrive idle and run when someone writes to them. Claude Code, Codex and OpenCode agents carry on in their own session; others start fresh with a handoff note. An agent on a model this computer can't staff arrives retired, with its team.
- **Duplicate…** makes a second agent, team or project beside the first, with the same settings, credits, folders (leaving out top-level [temp folders](settings-and-usage.md#temp-folders)), transcript and documents, but not its docket items, cost history or mail. Its watchdogs start paused. An agent with nobody under it is copied at once, without a dialog.

When an export finds passwords, keys, tokens or credential files, it stops, says what it found and where, and asks whether to keep them or export again without them; **App settings > Runtime > Export and import > Strip secrets from exports** always takes them out instead. A team keeps its saved grants; when fewer credits can be drawn than it costs, spare credits are taken away as **Shrink grants that do not fit** says, and the dialog tells you how many. With cost bubbling on, your imports are not limited. **Undo** takes an import or duplicate back in one step. Agents can export, import and duplicate themselves and the nodes below them with their own tools, always within their credits.

## Context, history and fresh starts

Use **Compact** when the current harness supports native compaction. **Cheap compact** continues in a fresh session using a handoff rather than paying for a separate model summarization call. It can lose detail and does not guarantee lower total future cost. Busy agents and unsupported or unmeasured cases can be skipped; the dialog explains why.

**Start fresh when needed** can follow the organization policy or use an agent override. It uses measured context and cache forecasts; turning it on is not an immediate reset. Turning it off does not disable every size-based split or overflow-recovery path. Native compaction and fresh-session recovery are different mechanisms. When Claude Code compacts on its own during a turn and reports the new size, Orgtree records that size as measured (a later call in the same turn replaces it), so a long-idle agent is started fresh only if it is still large; if Claude Code reports no size, the old figure stays an estimate and no fresh start follows from it. [Operating and troubleshooting](operating-orgtree.md) covers recovery when a conversation is too large.

The agent **Usage** tab (also available on projects as a sum of current descendant agents) tracks tokens, cost, turn time and estimated account share over time; see [per-agent and project usage](settings-and-usage.md#per-agent-and-project-usage). The agent **History** tab shows retained events, not a duplicate full transcript. **Chat** is the conversation. Open the scratch/team folder for notes and saved handoffs; the desk has no Files tab. Retained text, a resumable provider session and reusable provider cache are three separate things.
