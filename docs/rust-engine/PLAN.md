# Orgtree 4: the engine rewritten in Rust — plan

This ships as **Orgtree 4** (4.0.0): the rewrite removes notable functionality (§10), so it is a
major version (user 2026-10-06). It upgrades from 3.x data (§8).

**The user's standing decisions are in [`DECISIONS.md`](DECISIONS.md) and override anything here
that disagrees with them.**

Status: **approved by the user 2026-10-06**, with the changes recorded in §10 and §11. Branch
`rust-engine`, cut from `origin/dev` at `4ddbfb1`.

The current Python engine freezes with about a dozen running agents: org-wide locks, long
transactions that do file and provider work while holding them, whole-org reads on hot paths,
polling loops, and a GIL. This plan replaces the whole engine with a new Rust program designed
from the renderer's contract, not from the Python code. The desktop UI keeps its look and
behaviour; the desktop-side change the engine needs is the launcher starting the new executable.
Loading and actions stay HTTP (keep-alive); pushed updates use the existing sockets (decided
2026-10-06, after first trying one socket per window: HTTP keeps big replies from blocking live
updates and needs no renderer rewrite).

Targets: 1,000+ live agents per machine; UI reads p95 < 100 ms; an agent's tool call never waits
on an unrelated agent; no global locks of any kind.

---

## 1. What I will build

One executable, `orgtree-engine.exe`, in a new Cargo workspace at `engine/rs/`:

| Piece | What it does |
|---|---|
| HTTP server (axum/tokio) | The renderer bundle and every `/api/*` route the UI calls (loads and actions, keep-alive connections, ETag/304 where the UI sends `If-None-Match`) |
| Push sockets | The org socket (`/api/orgs/{slug}/ws`: record feed, runtime overlay, live desk frames) and the app socket (`/api/app/ws`: registry, notices, pushed values), exactly as the renderer already uses them; nothing polls |
| Agent runtime | One lightweight task (actor) per agent that is doing something; drives the provider CLI for that agent; owns that agent's live state |
| Provider drivers | Claude Code, Codex, Antigravity, OpenRouter (through the Claude Code or Codex CLI) |
| Agent channels | The agents' `orgtree_*` tools and mid-turn mail travel over each CLI's own stdin/stdout: Claude Code's stream-json control channel (in-process MCP server + hook callbacks), Codex app-server dynamic tools and `turn/steer`. Antigravity uses the engine binary as a tiny stdio MCP bridge over a Windows named pipe. No HTTP, no tokens and no helper processes on the agent path |
| Feeds | Per-org record feed and app feed, pushed to the UI; no UI polling for tree, inbox, events, history, mailbox |
| Storage | One new PostgreSQL database `orgtree_engine` in the existing bundled cluster, new schema `ot` |
| Importer | One-time copy of the existing 3.2 per-org databases into the new schema at first start; the old databases are only read, never changed |
| Supervisor for children | Starts and stops the bundled PostgreSQL and the bundled mail hub (the existing `orgtree-mailhub` product, unchanged, still on port 7370) |

The Python engine stays in the tree untouched, so going back is "run the old build".

## 2. Architecture

### 2.1 Process and threads

- One process. Tokio multi-threaded runtime, one worker thread per core. Blocking work (file
  scans, process spawning, JSONL parsing of old transcripts) runs on the blocking pool, never on a
  worker.
- All provider CLIs, PostgreSQL and the mail hub are children inside one Windows Job object with
  kill-on-close, so the engine dying takes every child with it.
- The engine keeps no Python, no SQLite side stores, and no per-agent helper processes (today
  every agent also runs a Python MCP process and a Python hook script per tool call).
- Transport: HTTP for loads and actions, the org and app sockets for pushed updates; agents reach
  the engine over their CLI's own pipes, never over HTTP.

### 2.2 Concurrency rules (no global locks)

1. **No lock is ever shared across agents or orgs.** State is owned, not shared:
   - each running agent's live state is owned by its actor and changed only by messages on its
     channel; readers see a lock-free snapshot (`ArcSwap`) the actor publishes;
   - each org's feed is owned by one feed task per org (a queue consumer, not a lock);
   - registries (agent → actor handle, token → agent) are lock-free concurrent maps.
2. **Database transactions are short and narrow.** One transaction per action, touching only the
   rows it changes, locked by primary key (`FOR UPDATE` on those rows only). No org-wide lock row,
   no "revision row taken last", no advisory org lock. Tree-shape invariants (no cycles, credit
   balance along a chain) use `SERIALIZABLE` over the involved rows and retry on conflict.
3. **Nothing slow runs inside a transaction.** Provider calls, file IO, process control, JSON
   rendering of large payloads all happen before or after, never during.
4. **Writers never wait for readers or for the UI.** After a commit the writer drops a
   "these keys changed" note on the org feed's channel and returns. The feed task re-reads those
   rows (batched, indexed) and pushes the new bodies to subscribed windows.
5. **Bounded everything.** Every queue has a bound; every list read has a `LIMIT`; history tables
   are reached only by index ranges, so archived agents, closed tickets and read mail cost nothing
   on hot paths.
6. **The concurrent-turn limit** (App settings > Runtime, default 16) is a counting admission
   queue run by one scheduler task (FIFO within an org, round-robin across orgs), not a lock. It
   bounds how many CLIs run model turns at once; it never blocks tool calls, mail or the UI.

### 2.3 A turn, end to end

1. Mail lands for an agent (from the user, another agent, a watchdog, a docket reply): one
   `INSERT` into `ot.mail`, then a message to the recipient's actor (spawned on demand).
2. The idle actor asks the scheduler for a slot (the desk shows "waiting for a free turn" while
   queued).
3. With a slot, it claims its pending mail (`UPDATE … SET state='delivering' … RETURNING`),
   renders it into one prompt, makes sure its CLI process is running, and writes the prompt.
4. The driver turns the CLI's output stream into events: thinking/text deltas go straight to the
   org socket as live frames; complete messages, tool calls and tool results are appended to
   `ot.convo` in small batches; activity/phase changes go to the runtime overlay.
5. Mail that arrives mid-turn is handed over at the next tool boundary: for Claude Code through a
   `PostToolUse` hook callback on the CLI's control channel (no script process, no HTTP); for
   Codex through `turn/steer` on the app-server pipe; for Antigravity at the next turn boundary.
6. At the result the actor marks the claimed mail delivered, records the turn's cost, tokens and
   duration, updates context occupancy, releases the slot and, if more mail is waiting, goes again.
7. After the turn the CLI process stays alive for a keep-alive window (default 10 minutes, at
   most 64 idle processes machine-wide, least recently used closed first) so the next turn starts
   instantly; after that it exits and the next turn resumes the session with `--resume`.

### 2.4 A mutation, end to end

`POST /api/orgs/{slug}/ops {op:"hire",…}` → validate → one short transaction (insert agent row,
update parent's credits, insert event row) → commit → note `{agent:new, agent:parent, org:cost,
org:audit, events}` to the org feed → respond. The feed task re-reads those records and pushes one
`record_changes` frame to every open window of that org within ~20–50 ms.

## 3. Storage

New database `orgtree_engine` in the existing bundled cluster (`<data>\pg\cluster`), schema `ot`.
One database for all orgs (rows carry `org_id`): one connection pool, cross-org operations in one
transaction, no per-org database lifecycle. Migrations are embedded in the binary and applied at
start, one transaction per file. The engine starts PostgreSQL itself with settings sized for this
load (`max_connections` 200, `shared_buffers` 512 MB, `jit` off) and a pool of ~48 connections.

Main tables (all with partial indexes over the active subset only):

| Table | Holds |
|---|---|
| `orgs` | slug, name, uuid, state (active/trashed), org settings (jsonb), org.md text, killswitch |
| `agents` | name, parent, sibling order, title, charter, team charter, tier, model version, provider, account, state (live/archived/deleted), seat, grant, scope (jsonb: dirs, tools, visibility, permission mode, effort), session id / provider thread id, cost, context window, occupancy, last/prev status, frozen record, halt record, pending switch/account, generation, scratch dir |
| `turns` | per-agent turn ledger: start/end, cost, tokens, duration, denials, killed, error, account |
| `convo` | per-agent conversation rows, already in the shape the desk renders; `(agent_id, seq)` index; a per-agent version counter for incremental reads |
| `mail` | every message (agent↔agent, agent↔user, notices, system wakes): sender, recipient, kind, body, attachments, reply-to quote, urgent, state (pending/delivering/delivered/read/retracted), timestamps |
| `asks` | user questions and request batches (question tabs, credit tab, scope tabs), status, answer |
| `work_items` + `work_events` + `work_attachments` | the docket (simplified, see ledger) and its history |
| `documents` | presented documents (markdown/html) |
| `deliveries` | files sent to the user (`orgtree_send_file`) |
| `events` | the org event log (the Record tab and per-agent History) |
| `watchdogs` | watchdog definitions and state |
| `audiences` | audience grants and pending requests |
| `accounts`, `account_marks` | machine-wide provider accounts and their "limited until" marks |
| `app_kv` | app-wide settings (runtime settings, OpenRouter key reference and favorites, defaults) |

## 4. What the UI receives

The renderer already has a push protocol (the "record feed") that it switches to when the engine
says `capabilities.record_changes_v1: true`. The new engine speaks only that protocol for the
tree and the panels it covers, so nothing polls.

- **Org socket** `/api/orgs/{slug}/ws`: `record_changes` frames (agent records and the 12 org
  groups), `record_subscribed` answers for windows a panel opens (one agent's mailbox, one agent's
  history, retired agents under a parent, all retired agents, explicit agents), `agent_runtime`
  overlay frames (busy, responding, phase, activity, waiting-for-slot, process state, tasks…),
  `node_stream` live frames for the desk (thinking/text deltas, durable-row nudges), `node_event`
  pulses (turn done, frozen, renamed, file presented), and `mail` sparks.
- **Rooms (user 2026-10-06).** The org socket works like topic subscriptions: each window joins
  only what it shows. Every agent has a transcript room; live token deltas, thinking clocks and
  durable-row nudges for an agent go only to windows whose open desk joined that agent's room
  (the renderer joins on desk mount, leaves on unmount, and re-sends its room set on reconnect —
  a small renderer change, `streamrooms.ts`, its own commit). Panels that open a mailbox, a
  history or a retired-agent list already join their own sets through the record feed's
  subscriptions. Org-wide frames stay org-wide only where the canvas needs them for every agent:
  record changes, the runtime overlay (busy, phase, activity...), turn pulses and mail sparks. So
  1,000 busy agents cost a window only what it is looking at.
- **Org recovery requests** (HTTP): `/records` (snapshot), `/changes?after=` (catch-up from a ring
  of recent frames, or a fresh snapshot), `/records/selection` (name → id resolution, search over
  retired agents).
- **App socket** `/api/app/ws` + `GET /api/app/records`: org registry and summaries, desktop
  notices (questions, urgent mail, ticket attention), and pushed values (`providers`, `accounts`,
  `openrouter`, usage peeks, `prefer_reserve_default`).
- **Desk**: `GET …/nodes/{id}/chat?last=&before=&after=` reads `convo` by index (incremental with
  `after`), plus pending mail and the live tail the actor holds.
- **Docket, gallery, audiences, org.md, settings, providers, accounts, usage**: ordinary HTTP
  routes with ETags where the UI sends `If-None-Match`.
- Electron's main process keeps its HTTP calls (`/api/desktop/*`: identity, liveness, status for
  the tray, shutdown, maintenance) and its own app-feed socket, unchanged.
- The newer "selected tree" and "docket foreground" routes answer `409 {kind:"compatibility"}`,
  which the renderer already treats as "use the full read"; in record mode it never needs them.

Each org feed keeps its records in memory (built from the database at start, kept current by the
re-read-on-change rule above). That makes snapshots and catch-ups memory reads, and costs roughly
2–4 KB per live agent.

## 5. Providers

| Provider | How it runs | Tools | Mid-turn mail | Interrupt |
|---|---|---|---|---|
| Claude Code | `claude -p --input-format stream-json --output-format stream-json --include-partial-messages`, one long-lived process per active agent, `--resume <session>` across restarts | in-process MCP server on the CLI's control channel (`mcp_message`) | `PostToolUse` hook callback on the control channel returns waiting mail as additional context | control-channel `interrupt`, then kill if it does not settle |
| Codex | `codex app-server` (JSON-RPC over stdio), `CODEX_HOME` per account | dynamic tools (`item/tool/call`) | `turn/steer` | `turn/interrupt` |
| Antigravity | `agy -p --input-format stream-json --output-format stream-json`, `--conversation <id>` to resume | stdio MCP bridge (`orgtree-engine.exe mcp-bridge`) over a named pipe | next turn boundary | kill |
| OpenRouter | the Claude Code CLI (or Codex, per the existing harness setting) pointed at OpenRouter's API with the stored key | as the harness | as the harness | as the harness |
| Muse Code | `muse serve --contributor-mode off` (MSP v1, JSON-RPC over stdio), one host per agent, `session/resume` across restarts; a profile's own `config`/`data` roots per account | session MCP server (`config.mcpServers.orgtree`, the engine's `mcp-bridge`) | `turn/steer` on the exact running turn | `turn/interrupt` |

**Cache forecasting (kept, decided 2026-10-06).** The engine predicts, per agent, whether the
next turn will hit the provider's prompt cache, and publishes it as the agent's `cache_forecast`
runtime value (the card/desk badge, its expiry countdown and the send warnings render it as today):

- Every turn's prompt prefix is fingerprinted component by component: system prompt (identity,
  charter, team charter, org.md), tool list, model, effort, permission mode, folders, account. The
  fingerprint of what the last turn actually sent is kept beside the one the next turn would send;
  a difference is `prefix_changed`, naming the changed components (never their values).
- The cache receipt comes from the provider's own usage report: Claude's cache read/write token
  counts and their 5-minute or 1-hour TTL give `expires_at`; Codex's cached-token counts with a
  fixed 30-minute estimate; providers that publish no cache data show the grey "this lane publishes
  no cache data".
- Verdicts: no completed turn → nothing shown; prefix changed → red with the changed parts; no
  cache read/write in the last turn → red; entry past its TTL → red; otherwise green with the
  countdown. Mid-turn only "the prefix changed since this turn was sent" is shown (the steer-window
  warning). A timer per agent flips green to red at expiry without waiting for anything else.
- Recomputed only when something it depends on changes (turn end, scope/charter/model/effort/
  account/org.md edits), so it costs nothing while agents are idle.
- The prefix is kept stable on purpose so caches actually hit: the system prompt holds only
  slow-changing content (who the agent is, its charter, org.md, tool guidance); fast-changing org
  state (team status, mail) goes into the turn's message instead. A change to a prefix input while
  a CLI is parked closes that CLI at its next turn (the desk's "relaunch needed" mark shows why).
- Automatic cheap compaction before a turn that is known cold is kept, driven by the same
  forecast and compaction threshold. New organizations default On at 25%; explicit app,
  template and org choices retain precedence, and migration 0045 preserves existing orgs'
  effective policy ([signed decision, user 2026-10-20 12:24Z](DECISIONS.md)). This supersedes
  the earlier Off-by-default rule.

Usage limits: a turn that ends on a provider usage limit freezes the agent until the stated reset
(plus a 60 s grace), marks the account limited until then, and — with the org's auto-resume on —
continues it automatically with a short "continue" prompt. Turn time limits (total ceiling and
silence limit from App settings) are enforced by the actor.

## 6. Agent tools

Served over each CLI's own pipe (§5). Same names agents already know, fewer of them, one
consistent argument style:

`orgtree_message` (absorbs `orgtree_send_notice` via `notice: true`; keeps the old name as an
alias), `orgtree_inbox`, `orgtree_ask`, `orgtree_withdraw_ask`, `orgtree_status`, `orgtree_present`,
`orgtree_send_file`, `orgtree_work`, `orgtree_hire`, `orgtree_rehire`, `orgtree_retire`,
`orgtree_dissolve`, `orgtree_retool`, `orgtree_switch_model`, `orgtree_move`, `orgtree_rename`,
`orgtree_interrupt`, `orgtree_halt`, `orgtree_unhalt`, `orgtree_reallocate`,
`orgtree_cheap_compact`, `orgtree_request_credits`, `orgtree_request_scope`, `orgtree_audience`,
`orgtree_watchdog`, `orgtree_chart`, `orgtree_list_tiers`, `orgtree_list_orgs`,
`orgtree_read_transcript`, `orgtree_read_scratch`, `orgtree_staff`, `orgtree_swap`,
`orgtree_self_subjugate`, `orgtree_thaw`, `orgtree_continue_on`, `orgtree_account_mark`,
`orgtree_state_inspect`.

Removed tools are listed in the ledger (§10, P). The managed agent instructions (the system prompt
every agent gets) are rewritten to match: shorter, and stable across turns so provider prompt
caching keeps working.

## 7. Startup, shutdown, desktop integration

- Same launch protocol the desktop already speaks: environment (`ORGTREE_DATA`,
  `ORGTREE_V2_TOKEN`, `ORGTREE_V2_UI_DIR`, `ORGTREE_V2_PARENT_PID`), stdout `startup-progress`
  lines, the `ready` line, the `refused` line when another engine owns the data folder, the data-root
  lock file, `engine-port.json` (same preferred port, so the window's saved layout survives), and
  `/api/desktop/identity|alive|status|shutdown|notifications|hub|maintenance/*`.
- Desktop changes: `apps/desktop/main/engine.ts` starts `resources/engine/orgtree-engine.exe`
  when it exists (or `ORGTREE_ENGINE_BIN` in development), otherwise the Python engine as today;
  packaging adds the binary to `resources/engine`. The renderer's data layer is unchanged.
- **Background engine (boot task), part of the MVP.** `orgtree-engine.exe host` is a small
  supervisor mode of the same binary, run by the existing "Orgtree Background Engine" scheduled
  task (S4U, least privilege, at boot) in place of `service_host.py`. It starts the engine as the
  normal user (or with its own rights when "Run Orgtree as administrator" is on in HKLM), waits for
  the `ready` line, writes `engine-attach.json` with the same owner-restricted ACL the desktop's
  trust check requires, probes liveness with the same rules the desktop uses (every 30 s; hung after
  300 s of silence and 3 failed probes; at most 3 restarts an hour, logged to
  `diagnostics\engine-liveness.jsonl`), restarts a hung or crashed engine, and removes the
  descriptor on stop. The desktop attaches as it does today. The installer's task registration
  (`tools/boot-engine-task.ps1`) points the task's action at the new binary.
- Start order: lock data root → start PostgreSQL (create the cluster on a fresh data folder) →
  migrate `orgtree_engine` → first-start import → start the mail hub → load org feeds → resume
  agents that were mid-turn → `ready`. Expected: well under 5 s on the current data.
- Shutdown: stop admitting turns, interrupt running turns (they resume on next start), close CLIs,
  stop the mail hub, stop PostgreSQL cleanly.

## 8. Importing your existing data

On first start (and only if `orgtree_engine` has not been imported yet) the engine reads the 3.2
per-org databases (`orgtree_app` registry + `orgtree_org_<n>`) **read-only** and copies:
orgs and their settings, agents (live and retired, with charters, scope, tiers, accounts, credits,
session ids, cost, status), open and recent mail, open questions and requests, the docket (items,
history, attachments), documents, watchdogs, audiences, the last 5,000 events per org, and the
account registry. Nothing in the old databases or the old files is modified or deleted.

Conversation history: the desk of an imported Claude agent shows its recent history read once from
the Claude CLI's own session transcript (`~/.claude*/projects/…/<session>.jsonl`), lazily the first
time its desk opens. Codex and Antigravity agents start with an empty desk history (their sessions
still resume, so the agents themselves remember).

## 9. How you will test it

1. I build `orgtree-engine.exe` and give you a one-line dev launch (`ORGTREE_ENGINE_BIN=… npm start`)
   against a **copy** of your data folder that I prepare (PostgreSQL cluster, scratch folders,
   profiles), so the installed app and live data stay untouched.
2. When you are satisfied, a packaged build swaps the engine; rollback is reinstalling the current
   build (the old databases were never modified).

## 10. User-facing differences — complete ledger

Data location (USER 2026-11-14, 4.6.0): App settings > Runtime > Data location moves this computer's data root (`%APPDATA%\Orgtree v2\data` by default) to another local folder or drive, persisted in `<userData>/data-location.json` (`ORGTREE_V2_DATA` still overrides; standalone keeps `ORGTREE_DATA`). Empty picked folders are used directly; non-empty folders use `<picked>\Orgtree data` with an owner-only NTFS DACL and ancestor trust verification. Moving stops the engine cleanly, copies and verifies every file behind an offline progress window with rollback on Cancel or startup failure, relocates internal scratch/profile/attachment paths idempotently on first boot (`.data-location-moved.json`), and keeps the old folder unless the unticked move checkbox is ticked or **Delete previous folder (<size>)** is clicked. See [decision 104](DECISIONS.md) and the [desktop runtime guide](../skills/orgtree-app/app-settings/app-runtime-desktop/SKILL.md#data-location).

Other programs (USER 2026-12-24 m492d68e6aef6): App settings > Other programs lets a program on the same computer, such as Claude Code, act as the user over MCP at `http://127.0.0.1:7432/orgtree/mcp`: off by default, loopback only, one key shown once. The engine-wide user MCP endpoint, on a standalone engine too, now has the organization tools with `org`. No engine offers its agents a server that leads to its own user endpoint. See [local MCP](local-mcp.md).

Project watchdogs (USER 2026-11-03 mce2b36a98c88, 4.5.5+): a watchdog owned by a project (`orgtree_watchdog create project=P`) fires the project's event to every armed `project_listener`; any agent above or below the project manages it; `project_listener` gains an optional `pattern`; the Listeners tab lists the dogs as Event sources. See [project watchdogs](project-watchdogs.md). Delivery forms (USER 2026-11-04 m3349f8c87236, mb29a9befb448): `project_delivery` event | broadcast | queue (queue always queues).

Custom project themes and icons (USER 2026-10-28 m1c0bc6c121e9, 4.5.5): in a
project's settings the user picks an icon from the app's built-in set through
a searchable picker and a theme colour from presets or a custom field. The
icon replaces the folder mark on the mini and norm nodes, the desk head and
title bar, and beside @project links (markdown DOM chips included), drawn in
that colour; the colour also colours the project node as an agent node wears
its accent (busy/asking keep their state colours), and unset keeps the folder
in the default colour. The user may upload an icon (PNG/JPEG/WebP/SVG up to
2 MB, stored as a 256 PNG, SVG rasterised by the desktop) shown untinted
wherever a built-in icon shows (USER 2026-11-03 mc4fd305e1c09). User-only this round: the `set_theme` op serves the settings
panel, the settings read returns `theme_color`/`theme_icon`, and no agent
tool sets them. See [project nodes](PROJECT-NODES.md).

Batch queue submission (USER 2026-10-28 m2af169f65d89, authorized 2026-11-01
m81708aedacc4): `orgtree_message` queues many jobs on one live project's mail
queue in one call from exactly one source - `jobs` (job-body strings), `rows`
(filled into `body` as a `{key}` template, with `{index}`/`{total}`, `:0W`
zero-padding and brace escapes), or `jobs_file` (a UTF-8 manifest under
attachment folder authority: JSON array, JSONL/NDJSON, CSV with header, or one
job per line; at most 8 MiB). At most 1,000 jobs, each nonblank and at most
256 KiB, at most 8 MiB rendered total; all rendering precedes sending, so a
malformed template or oversize batch refuses whole. Each job is an ordinary
project mail through the single-send path: same per-job reach/audience checks,
round-robin/ACK dispatch and ACKs; `kind`, `notice` and `one_time` keep their
meaning, while attachments, replies, Hubchat options, urgency and tags refuse.
The result reports every row as queued (id), already queued (id) or rejected
(reason); a recipient-level refusal stops the batch, and nothing queued refuses
the call. `batch_key` stamps each job with a derived `client_op` (migration
0081 adds the partial index for the lookup) so a sequential retry after a lost
response reports already-queued jobs instead of resending; concurrent duplicate
calls can still race. On the message card `body` is handler-required rather
than schema-required - a batch source replaces it, ordinary sends without one
still refuse; the notice card and the standalone user MCP are unchanged. See
[the message guide](../skills/orgtree-working/mail/tool-message/SKILL.md#batch-queue-submission).

Agent state history (USER 2026-10-31 m36bf8730cba7, implemented 2026-11-02,
4.5.5): an agent's desk Chat transcript records each change of its effective
state (active / idle / blocked / halted / frozen, the desk badges'
precedence) as one compact system row — "Idle · was active 12m" — with the
new state's start on hover. Blocked is the agent's self-reported status; the
rest are engine-measured. Ordinary conversation rows appended by the actor,
loaded lazily with the rest of the history; no org-wide view. Node settings
also has a paged Activity tab (first named States) (spans newest first, 24 h / 7 d totals; USER
2026-11-03 md2ffcbe7266e). Agents read the same pages with
`orgtree_state_inspect activity=true` (USER 2026-11-05 maac5e83fa61e). See [state history](state-history.md).

Object-mention wrapping (USER2026-10-27): Display > Text > Wrap object mentions
opts into links continuing inline across lines. Default off retains existing
unbroken controls. Existing user `orgtree_settings` runtime scope exposes
`wrap_object_mentions`; changes persist and reach open windows immediately.

Live helper inspector (USER 2026-10-26 m95e7ead06333, 4.5.0): a desk-header
count opens helper details and captured live transcripts. Explicit native
Claude/Codex/Muse lifecycle observations only; other harness transcripts remain
unavailable. List/read tool parity uses optional `orgtree_read_transcript`
fields with unchanged self/downward access. See [support and bounds](helper-transcripts.md#live-helper-inspector-450-2026-10-26).

In-chat media cards (USER2026-10-25,4.5.0): agent-delivered and message-attached
video/audio load only on Play across all transcript placements, with native
controls and existing Download fallback. Preserve image cards/compact staging
and Files. Playback caps at256MiB and streams through existing authorized file
access, with no direct filesystem/remote media widening; offscreen/hidden/source
changes release playback. See [media cards](chat-media-cards.md).

Draft settings (USER2026-10-24): agent/project drafts omit the footer Close
button and show the shared X in the header, retaining Escape and outside-dismiss
paths. Project draft settings
fit content height with viewport-bounded scrolling. Staged edits remain on close.
See [draft edits](../agents/desktop-and-renderer.md#draft-permission-edits-2026-10-24).

Native account fallback (coordinator-approved bug fix, 2026-10-24, 4.4.5):
opted-in limit fallback considers native Claude/Codex sign-ins without requiring
ambient registry rows, after registered subscriptions and before paid keys.
Existing activation, org allowance, sign-in, marks and fresh positive room gates
remain; no switch to the same physical login. See
[native fallback](../agents/providers-and-accounts.md#native-limit-fallback-2026-10-24).

File-read token counts (USER 2026-10-24, 4.4.5): count the returned text slice
instead of a read summary, retaining estimated labels and bounded sampling.
See [transcript tokens](transcript-token-counts.md#file-reads-445-2026-10-24).

Queued mail (USER 2026-10-24, 4.4.5): the arrow/count separator line itself
toggles the group; remove the extra repeated count row while retaining its
collapse defaults and manual choice. The 21:36Z correction makes this ONE group
for undelivered mail, system cards included; current-turn input and the live
reply never collapse. Idle actor state overrides stale current-turn markers.
See [pending mail](pending-mail-collapse.md).

Standalone user MCP administration (USER/coordinator 2026-10-24, 4.4.5):
tree move/reorder/retool/rehire and reallocate; paged pending questions with
ordinary/native answers, credit and batch decisions; organization/default/runtime/
provider settings and engine-wide account administration. Existing user handlers
and validation remain authoritative; secret inputs use private boundaries and
are not echoed. No new UI or generic RPC passthrough; Oct23 mail/interrupt
refusals stay. See [standalone contracts](STANDALONE-ENGINE.md#user-tree-mcp-additions-2026-10-24).

Text context menus (USER 2026-10-24, 4.4.5): default spelling suggestions and
Add to dictionary in editable text, standard edit commands and platform hints;
read-only selections retain Reply to selection with Copy/Select All. Commands
stay in their originating window/session. See [the user guide](../messages-and-work.md#text-editing-menus).

Windows Fit shortcut (USER 2026-10-24, 4.4.5): keep Shift+Alt+Space and suppress
only its native system-menu request in Orgtree windows. Plain Alt+Space stays
native. Command tooltips show same-line parenthesized bindings with Unicode
arrows; agent/project links keep ordinary identity hover without hints (USER
2026-10-24 refinement). Editor ownership and main-canvas scope remain. See
[Windows navigation](../agents/desktop-and-renderer.md#windows-shiftaltspace-and-navigation-tooltip-bindings-2026-10-24).

Standalone client tokens (USER/coordinator 2026-10-24, 4.4.5): named clients
create/list/revoke over HTTP and orgless user MCP. Revocation immediately drops
that client's open HTTP/WS/MCP sockets, including self-revoke without a response
promise and shared sockets used by multiple keys. Bootstrap recovery is retained;
all clients act as the user. See [the standalone contract](STANDALONE-ENGINE.md#named-client-tokens-2026-10-24-445).

No-focused-desk navigation (USER 2026-10-24, 4.4.5): Shift+Alt arrows continue
from the last live agent/project desk in this org when the current origin is
empty and the remembered node is still in the visible layout. Overview/fit
preserves memory; switchboard and Shift+F7 retain their existing behavior.
See the [focus definition](../skills/orgtree-app/app-settings/app-keyboard-shortcuts/SKILL.md#organization-navigation).

One-time agent mail (USER 2026-10-24, 4.4.5): message and notice tools accept
`one_time`, false by default. True omits the automatic deep-descendant reply
audience and marks the delivered header as one-time/do-not-reply. Existing
reach remains. Coordinator default: true refuses user/outside routes, including
bare resolution, per recipient. See [the mail contract](../agents/mail-and-hub.md#one-time-agent-mail-2026-10-24-445).

New-hire position (USER 2026-10-23, 4.4.5): App settings > Display > Desk >
New hires go selects End, Start or Centre (default when unset, USER 2026-10-24;
valid saved choices kept) for ordinary UI agent and
project creation. Centre is ceil(n/2) among live direct children, projects
included. Existing nodes, side/above placement, moves and templates retain
their order. No new tool; hire/staff explicit index is parity. See
[ordering](agent-ordering.md#user-creation-position-2026-10-23-445).

Desk reader tabs (USER 2026-10-23, 4.4.4): empty Docket/Presented tabs hide
outside their active reader; team-only content defaults to Team, including the
project Presented checkbox. Existing docket row membership and recently-done
window stay unchanged. See [availability](../agents/docket-and-presentations.md#desk-reader-availability-2026-10-23).

Presentation depth (USER 2026-10-23, 4.4.4): presenter folder/membership checks,
descendant project folders and human team galleries no longer stop at1,024
levels. Complete traversal retains scope clamps, org boundaries and gallery
paging; cycles refuse authority or terminate without duplicates. See
[ancestor reads](ancestor-chain.md#presentation-delivery-and-gallery-depth-2026-10-23).

Organization navigation (USER 2026-10-23, 4.4.4): Shift+Alt arrows traverse visible
canvas placement, including project stops and wrapping siblings; Space fits the
org, Backspace walks earlier agents, physical S opens the switchboard. Alt+Left/
Right cycles displayed desk tabs with wrapping; question cards keep their own
bindings. Shift+F6/F8 removed; Shift+F7 retained. Editor/widget/IME/overlay/gesture
ownership and Windows interception are documented in the [keyboard glossary](../skills/orgtree-app/app-settings/app-keyboard-shortcuts/SKILL.md).

Project draft settings (USER 2026-10-23, 4.4.4): the draft gear stages project
policy before creation. Create applies it atomically; the agent project-create
tool accepts the same policy in settings. See [project nodes](PROJECT-NODES.md).

Project broadcast (USER2026-10-23,4.4.3): both megaphone and tool pass through
live project children and stop at live agent recipients; reports below those
agents are excluded. Mail admission and delivery metadata remain unchanged.
See [project nodes](PROJECT-NODES.md#placement-and-runtime-capabilities).

Selection replies (USER 2026-10-23, 4.4.4): verified source excerpts in existing
reply snapshots for mail, settled transcript prose/tools/displayed thoughts,
Markdown presentations and docket fields; plain replies, excluding interactive
HTML and threads. Exact agent source reads/send parity share ordinary authority.
See [selection contract](selection-replies.md).

Providers refresh (USER2026-10-23,4.4.2): explicit Refresh bypasses the periodic
snapshot through shared/coalesced ordinary discovery; default Codex login gains
the existing Sign in flow. `orgtree_list_tiers {refresh:true}` mirrors refresh
with inspection+runtime. See [provider refresh](../agents/providers-and-accounts.md#explicit-provider-refresh-and-default-codex-sign-in-2026-10-23).
Agent Files (USER 2026-10-23, scheduled for 4.4.5): each agent desk lists its
retained deliveries in compact rows, newest at the bottom, opening there with
automatic scroll-up paging and stable older-file browsing (USER 2026-10-24).
Deferred orgtree_files retains newest-first scoped inspection parity. See
[agent files](agent-files.md).

Grey preset removal (USER/coordinator2026-10-23,4.4.2): no selectable orgtree
preset; explicit legacy choices migrate silently to Custom #b6bdc8, while the
old unset sentinel keeps provider detection. See [migration](removed-grey-theme.md).

Org Do not disturb (USER/coordinator 2026-10-23,4.4.2): Connections offers Normal,
Do not disturb and Closed off mailbox, with a visible Hubchat warning. DnD holds
all outside senders without agent copies/wakes; extern holders pull org-wide.
Normal resumes unextracted mail once, oldest first. Mode writes stay user-only
through desktop and standalone user MCP. See [contract](org-inbox-dnd.md).

Native replacement tools (user 2026-10-22, target 4.4.2): one per-agent Disabled by Orgtree switch, optional tools.orgtree_disabled, off by default and parent-clamped. Restores Claude question/plan/scheduling replacement tools and Codex/Muse native questions with normal authority routing and bounded private answers. Org defaults, Muse automation/contributor mode and OpenCode identity/security policy stay unchanged. See [native tool contract](../agents/org-tree-and-tools.md#native-replacement-tools-2026-10-22).

Subordinate DnD (user/coordinator 2026-10-22, 4.4.2): status node+dnd controls
descendants with runtime permission; the user gets a desk-header toggle.
Idle targets show DND next turn and admit opening mail normally. The target
can clear any hold itself; clearing triggers native delivery now without a
count cap, preserving size budgets and supported harness boundaries. See
[DnD](../skills/orgtree-working/runtime/do-not-disturb/SKILL.md).

Template portability (USER 2026-10-22,4.4.2): nested-v1 JSON keeps no node/depth limit, only a16MiB file bound. Complete keyset save preserves project queue/event policy, per-agent speed and explicit OpenRouter harness pins; preview pages100nodes and exposes unavailable choices. See [template portability](template-portability.md).

Templates can include watchdog definitions and explicit audiences (USER 2026-10-22, 4.4.2). Both default on; machine-specific dogs are an off-by-default sub-choice and restore paused. Credentials never export. Preview shows counts and user/extern grants by node; removed/outside endpoints warn/drop. Import stages without smoke/immediate effects and arms eligible portable dogs only after all rows exist. See [template links](template-links.md) and [template controls](../skills/orgtree-app/org-settings/org-templates/SKILL.md).

Network watchdog connection mail (user 2026-10-22 13:01Z/13:02:30Z):
connection_messages=notice (default for new/legacy dogs), wake or off, editable
at create/configure and desktop detail without reconnect. Administrative mail
never fires/spends once/runs actions; data delivery unchanged. See
[connection contract](websocket-watchdogs.md#connection-notifications).

Heavy dev shop (user 2026-10-21 18:40–18:45Z, 4.4.0): a large mixed-model
template with medium Liaison/coordinator, coordinator user audience, eleven developers (twelve since
2026-11-13: a Fable developer, user m99b4b994b8f0), Sol rig,
curator and three-slot project. Template project containers remain free and
transparent to model funding. Optional shared/team/personal AGENTS.md copies
are bounded and opt-in on save, seeded without overwrite on new-org creation.
See [templates](../skills/orgtree-app/org-settings/org-templates/SKILL.md).

Charter presets (user 2026-10-21 18:33Z/18:36Z, 4.4.0): Liaison is the sixth
bundled role, for user conversation and decision memory above a large org's
existing coordinator. Execution/staffing remain with the coordinator.
Preset introductions describe selection/capabilities without manual-copy
instructions; whole-file insertion and local override behavior stay intact.
See [charters](../skills/orgtree-working/team/charters/SKILL.md).

Charter presets (user 2026-10-27 17:43Z/17:49Z, 4.5.0): Integrator is the eighth
bundled role, a queue-driven seat that rebases, tests and captures an implementer's
exact commit, never edits product code or tests, bounces failures with exact output
and hands verified commits to the integration owner. Implementer rule 1 keeps
integration with the implementer unless the team runs an integrator pool, which it
then hands integration to through one self-contained job. Registration is one
`BUNDLED` entry. See [charters](../skills/orgtree-working/team/charters/SKILL.md).

Docket/Presentation opening (user 2026-10-23, 4.4.4; replaces 2026-10-21): every org, agent, team and project
docket selects topmost manual attention, then remembered eligible item, then first shown; presentations choose oldest unread/changed before their scoped last view. A
specific ticket/document link supplies the target. Continued readers retain selection; tab return is fresh. This replaces the org-only active-row
default. Explicit selections/clears and later polls do not re-arm opening;
empty lists stay empty. See [docket behavior](../agents/docket-and-presentations.md).

Restart session notices (user 2026-10-20, 4.4.0): startup helper absence is
unknown for up to 60 seconds, ending early on observed hosting. Previously
signed-in agents wait before selecting placement; explicit Session 0 bypasses
the wait. Real later helper loss retains the normal debounce and notices.
See [run on boot](run-on-boot.md).

Context recovery (user/coordinator 2026-10-20, 4.4.0): native Claude/Codex
conversation overflow gets one cheap fresh-session retry with the same request
and single original mail receipts. Restore the 3.x after-turn size threshold
split and add an admission backstop, with diagnostic stand-down reasons and no
duplicate cut. Input-length refusals and language model server recovery retain
their existing policies. See [context recovery](context-full-recovery.md).

OpenCode mid-turn mail (user/coordinator 2026-10-20, 4.4.0): exactly 2.0.28
uses an owned plugin after native tools, with DND/urgent filtering and durable
identity. Unsupported/unavailable hooks keep next-turn delivery. Uncertain
crash admission returns once next turn with an explicit possible-duplicate
warning; no indefinite hold. See [contract and proof](opencode-mail.md).

Node placement (user 2026-10-20 07:20Z/07:23Z): descendant promotion accepts
projects, project restore honours explicit placement, and direct runtime
controls clearly refuse containers. Seat swap remains agent-only. See
[project nodes](PROJECT-NODES.md#placement-and-runtime-capabilities).

Tray list (user 2026-10-19 18:04Z,4.4.0): at most ten org rows visible,
most recently opened first, scrolling for the complete inventory and fresh-open
position at the top. Recency persists independently of startup window membership.
See [tray recency](tray-recency.md).

Inbox read-on-leave (user 2026-10-19 13:20Z,4.4.0): all ways of leaving an
opened mail share the same read rule, including filtering and native close.
The app drains pending read saves before graceful shutdown; it never reads
unopened rows or consumes agent/project delivery queues. See
[read lifecycle](inbox-read-leave.md).

Taskbar notification dot (user 2026-10-19 16:51–16:55Z,4.4.0): the app's existing
attention state adds a persistent taskbar/dock badge for urgent mail, questions,
ticket flags and mentions only. Ordinary unread mail and standalone failures
are excluded; urgent or user-mentioning failure mail counts. The menu follows
the same rule. The badge clears on
resolution and retaining state through focus. No added poll or counter; the
existing per-org pulse remains separate. See [taskbar dot](taskbar-dot.md).

Project agent-tool parity (user/coordinator 2026-10-18): explicit project mail
history folders, queue-stage filters and cursor pages; historical mail body
chunks; revision-bound presentation body continuation; atomic project creation
above a node; broadcast urgency and mail reply IDs. Existing project reach,
insertion authority and per-recipient mail rules still apply. Reading never
claims or acknowledges project mail or consumes the user's document state.

Project terminology (user/coordinator 2026-10-18): the project charter is **Summary**,
with the project desk tab lowercase `summary`; agent desks keep `desk`. The compatible tool/API
setting stays `description`. The project header says `dissolve`, and its `slots`
tab has no held/total count. Summary top and left padding match, without an extra
first-block Markdown margin.

Mail hubs (user 2026-10-19, 4.3.3/4.4.0): bare hosts discover the Hubchat
candidate ports and HTTPS concurrently; explicit destinations remain explicit.
Test saves its selected endpoint for Add. Test and real mail connections try
direct first, then the system/env proxy only on initial connect failure; HTTP
responses and read errors never replay a write. The test remains a read-only
health check.
Hub URLs name the final API endpoint; 3xx responses become explicit HTTP-status
errors without automatic redirects, so a failed redirect cannot replay a write.
New connections receive stable per-hub IDs; older saved keyless connections are
repaired automatically so the registration worker can connect them.

Everything not listed here is meant to behave as it does today. "Inert" means the setting has no
effect; per the user (2026-10-06) such controls are removed from the settings menus rather than
left in place (UI clean-up is allowed outside the canvas). "Refused" means using it shows an error
toast saying this engine does not support it.

### A. Engine, startup, data

| # | Today | After the rewrite |
|---|---|---|
| A1 | Python engine | Rust engine; same windows, same tray, same launch/attach protocol |
| A2 | Optional boot-time background engine (all-users install, scheduled task "Orgtree Background Engine") that the desktop attaches to; "Run Orgtree as administrator" | Kept, same behaviour. The task now runs `orgtree-engine.exe host` instead of the Python service host; the desktop attaches exactly as today |
| A3 | First start of 3.x converts a 2.x SQLite data folder | Not in the first builds (they import from 3.x PostgreSQL data only); a direct 2.x upgrade path is **required before 4.0.0 is published** (user 2026-10-06) |
| A4 | Per-org databases; an org can be "unavailable" with a Retry button | One database; orgs are never "unavailable"; Retry is inert |
| A5 | Trash and purge of orgs | Delete moves an org to trash (soft delete) as today; no purge |
| A6 | Engine diagnostics files (slow-requests, slow-transactions, stall stacks, liveness log) | One `diagnostics\engine.log`; slow operations are logged there |
| A7 | Developer › Engine debug view shows Python engine counters | Shows the new engine's counters (sockets, queues, memory); some old fields absent |
| A8 | Windows load over HTTP and receive pushed updates over the org and app sockets | Unchanged |
| A9 | "Start at login" only adds or removes the window's own sign-in entry; the boot engine task and (4.x) the credential helper task always start, whatever it says | New (user 2026-10-10 17:45Z and 17:46Z, decision 70): renamed "Run on startup", and it governs everything of Orgtree that starts by itself. Off: nothing starts at boot or sign-in (both tasks disabled; on macOS/Linux no login registration) until the user opens Orgtree, which then runs its own engine; a running engine is left running. On an all-users Windows installation changing it asks for Windows permission; declining leaves it as it was. The switch shows the real task state, and an update keeps the choice |
| A10 | The engine only runs under the desktop or the boot host | New (user 2026-10-12, 2026-10-16; 4.4.0): `orgtree-engine standalone` runs it headless, directly or in Docker (`standalone/`), with a mandatory API token and a loopback default bind; the desktop paths are unchanged. Its MCP endpoint (`/api/mcp`, `/api/orgs/{slug}/mcp`) acts as the user (chart, user mail and inbox, docket, hire/retire, interrupt, question answers, org creation); headless provider sign-in is a later phase. See [standalone engine](STANDALONE-ENGINE.md) |

### B. Organizations and canvas

Audience source visibility (user 2026-10-18 16:53Z): the agent's own ORG STATE
lists explicit and project-inherited routes without inspection permission.
Revocation notices distinguish personal grants from remaining inherited access;
passive notices report inherited route starts and ends. Admission rules stay
unchanged. See [project audiences](project-audiences.md).

Project audiences (user 2026-10-18, clarified 14:09–14:12Z): every project-held
audience works as its direct live members' own, with no nested relay or copied rows.
A project target includes its direct agents; reverse access needs a reverse grant.
User project mail/broadcast grants only the project. Direct user contact does not
add a personal grant while effective access exists; manual Acquire still can.
See [project audiences](project-audiences.md).


Fast mode (user 2026-10-17 17:49Z, 4.4.0): supported models have a per-agent
lightning toggle above Send, a Model-tab checkbox and an enabled hover label.
The next turn uses native Codex/Claude speed controls in the same conversation;
unsupported models hide the controls and ignore stored true. See [Fast mode](fast-mode.md).

Peer-mail setting (user 2026-10-17, 4.4.0): each manager/project can turn OFF
**Subordinates may message each other**. Direct children then need directional
audiences and their lateral canvas connectors disappear; hierarchy reach/links
stay. Default ON, node-local and durable. See [peer mail](peer-mail.md).

Windows taskbar addition (user 2026-10-16, 4.4.0): the icon's right-click
jump list has Recent orgs above fixed Home/New org Tasks (user 2026-10-17),
org logo icons and matching HomeOutlined/Add action icons. Org entries use the
existing per-org window route; the native app feed updates names, membership and logo hashes.
See [`taskbar-jumplist.md`](taskbar-jumplist.md).

Uninitialized manual hires let the user change the proposed model by clicking
the draft's model icon (user 2026-10-16 10:54Z). This changes only the local
draft; the final Hire uses the selected tier and existing admission checks.
The picker uses the shared hire-token pyramid (user 2026-10-17 19:29Z).
See [draft model picker](draft-model-picker.md).

Popout Close addition (user 2026-10-13): native modal-window Close dismisses
its surface instead of reopening it in main. Explicit Pop in returns it.
Persistent desk content is retained without native Close activating a missing
main destination. Borrowing, failure recovery and parent lifecycle retain
their established restoration rules. See [`popout-close.md`](popout-close.md).

| # | Today | After the rewrite |
|---|---|---|
| B1 | Lineage stack: knowledge bearers (`agent@3`) as separate archived nodes after cheap compact or a cross-provider switch; "Show lineage"; rehire or consult an old generation | Removed. Cheap compact and cross-provider switches continue on the **same** agent on a fresh session that starts with a handoff note (last status, recent conversation); the whole desk history is saved as a file in the agent's folder (decision 43). No "gen N" button, lineage panel or "Show lineage" |
| B2 | Prompt-cache forecast badge on cards and desk (ready / not ready / unknown, expiry countdown, changed parts, send warnings) | Kept (§5), also on idle agents and across engine restarts (the last receipt and prompt fingerprint are stored). Cache keep-alive pings that kept an idle agent's cache warm are not kept |
| B3 | MCP tool-count badge and "waiting for MCP tools" state | Kept. Orgtree's own tools are always ready (served by the engine); external MCP servers granted to an agent (from your `~/.claude.json` registry) are tracked per process: the engine reads each server's connection state from the CLI (init report and `mcp_status` queries), shows the waiting state while any is still connecting, and, with "wait for MCP tools" on, holds a fresh process's first prompt until they connect or fail (bounded wait) |
| B4 | Warm-process indicators; every live agent keeps a parked CLI from boot | As in 3.x (decision 42): every live agent's CLI starts at engine start and on hire and stays parked between turns; at most 64 idle CLIs (longest idle closed first); warming pauses below 6 GB of free commit memory. Desk start/stop control kept. New (user 2026-10-14, decision 77): a process the cap would close while it runs background work is kept open for that work instead, outside the 64 |
| B5 | Codex "luna" reserve-pool routing (prefer reserve first, reserve card, `gpt-reserve`) | Removed; luna runs on its model directly. The "prefer reserve" switch is not shown (decision 31) |
| B6 | Remote control (hand a session to claude.ai / mobile) | Removed; the control is refused |
| B7 | Org mailbox card and network hub chips on the canvas | Kept (see D2) |
| B8 | "Primed restart" header chip | Removed (never shown) |
| B9 | Fable lock and Fable limit/filter policies | Removed; their settings and the lock are not shown (decision 31) |
| B10 | Hire with automatic credit cascade (cascade hire / cascade allocate settings) | Kept: hire, allocation and model upgrades may raise descendant grants using free credits up to the acting agent, but never its own grant or anything above it (decision 50, user 2026-10-07). User actions retain the top-level grant cap. Off or insufficient actor allocation = atomic refusal. Moves transfer existing credits along both paths below their common ancestor; batches validate the final net allocation before commit. |
| B11 | Account fallback (opt-in per org with per-agent override: a usage-limited agent switches to another signed-in account of the same provider with capacity, and keeps it) | Kept, same rules; "continue on another account" stays as the manual action |
| B12 | Everything else on cards: tiers, credits, occupancy, cost, status, frozen countdown and resume, halt, killswitch, waiting-for-slot banner, watchdog satellites, ask cards, documents, mail sparks, serving account | Kept |
| B13 | Tree actions: hire, insert superior, rehire, retire, rescind, dissolve, delete, move/promote/demote, reorder, rename, switch model, change account, edit scope, reallocate credits, cheap compact, quick staff | Kept. Compact… opens the shared normal/cheap modal; direct Halt/Unhalt have no ellipsis, actual team submenus keep it. Bulk remains explicitly cheap-only. See [compact choice](compact-choice.md) |

### C. Agent desk

Manual mail hardening (2026-10-21): transcript copies require genuine dispatcher
receipts and current project reach/inbox visibility. External MCP tools sharing
a basename cannot import canonical mail. See [manual mail provenance](manual-mail-provenance.md).


Claude timing fix (user 2026-10-21 20:48Z, 4.4.0): keep observed per-block
thinking elapsed seconds through finalization and reload. Historical missing
timing stays unknown. The user's 20:58:40Z ruling gives transmitted thinking
duration precedence over the computed fallback. See [Claude thought timing](claude-thinking-time.md).


Antigravity thinking addition (user 2026-10-17, 4.4.0): after each completed
model step, read that exact session/step's native history thinking read-only and
display it collapsed before the response. No live-thinking claim, backfill,
duplicate rows or thought text in logs. See [AGY thinking](antigravity-thinking.md).
The 2026-10-20 retrieval correction reads committed live-WAL snapshots with zero
lock wait, replacing immutable reads that skipped the CLI's active history.

Transcript addition (user/coordinator 2026-10-17,4.4.0): small-icon tool-output
estimates update live where reported output streams and retain `~`; attributed
provider thinking counts appear on finished thoughts. The single generic BPE
loads lazily and corrects per harness from real receipts. Context occupancy
updates from reported input/context snapshots mid-turn through a coalesced,
agent-only runtime overlay. See [transcript tokens](transcript-token-counts.md).

Model changes from tools (user 2026-10-17 22:59Z/23:01Z) show recorded historical
model cards around the current agent link. A redundant new card disappears
when the agent still uses that model; an unknown old model is never guessed.
See [model tool chips](tool-model-changes.md) for the four layouts.

Helper transcript addition (user 2026-10-16 20:23Z): expanding a helper call
shows live first-level activity. Initial 4.4.0 alpha slice captures new Claude
Agent/Task calls only; nested helper tools retain ordinary details. Other
harnesses, historical recovery and work after the parent's turn are deferred.
See [`helper-transcripts.md`](helper-transcripts.md).

| # | Today | After the rewrite |
|---|---|---|
| C1 | Effort change reaches a running Claude turn mid-flight (the call in flight finishes at the old level, the next model call uses the new one); the change reports `effort_delivery` sent / unchanged / next_turn | Kept, same behaviour: sent as `apply_flag_settings {effortLevel}` on the CLI's control channel; Codex and others apply it from the next turn, as today |
| C2 | Mid-turn mail delivery for Codex and Antigravity (steer pump) | Claude: next tool boundary (as today); Codex: `turn/steer` (as today, without the polling pump); Antigravity: next turn boundary |
| C3 | Delivery evidence levels on steered rows (recorded / accepted / handoff) | One state: delivered |
| C4 | Slash commands: several are answered locally (`/compact`, `/context`, `/cost`, …) | `/compact` kept; other slash commands are sent to the CLI as typed and may do nothing in headless mode |
| C5 | Old conversation history comes from the 14 GB transcript store | Claude agents: recent history read from the CLI's own transcript on first open; Codex/Antigravity agents: history starts at the switch. New turns are complete for everyone |
| C6 | Cost diagnostics (unknown cost fields, OpenRouter "reported model" disclosure, cache-break diagnoser) | Removed; cost and tokens per turn kept |
| C7 | Turn stats, denials list, context occupancy, thinking, tool chips with diffs, images, progress checklist (TodoWrite / Codex plan), subagent counts, pending mail bubbles, attachments, reply quotes, notice toggle, interrupt, halt, compact, cheap compact, file links, upload, history and mailbox tabs | Kept. In 4.4.0, the desk scratch browser is removed in favor of native Open scratch folder actions; agent History is in settings. Successful `orgtree_work` status changes show the captured old → new states inline using docket wording/colours (user 2026-10-14); failures, no-ops and historical missing before-states add none. See `tool-work-status-transitions.md` The desk context wheel shares the normal/cheap choice and reports admission refusal truthfully; see [compact choice](compact-choice.md). |
| C8 | After an engine crash, interrupted turns resume with reconciled tool results | Interrupted turns resume with a "the engine restarted during your turn; continue" message; tool calls that were in flight are not reconciled |
| C9 | Every undelivered desk mail/event card appears at full size | Every nonempty pending group offers local Show/Hide; untouched groups auto-collapse at six rendered rows. Manual choice survives count changes until run/desk/generation teardown (user 2026-10-23, m4f228e48f792; refines 2026-10-11). Current-turn input and later queued mail keep their separate positions around the response; optimistic/failed sends stay visible. No mailbox/Attention or delivery-state changes. See `pending-mail-collapse.md` |

### D. Mail and inbox

| # | Today | After the rewrite |
|---|---|---|
| D1 | System messages arrive as typed cards (docket assigned, review requested, decisions, lifecycle notices) | Kept: the engine emits the same typed event envelopes (`ev`, schema in `renderer/src/generated/events.schema.json`) |
| D2 | Mail between orgs (`@org:`), over the mail hub (`@net:`), the org mailbox panel (read and attachment viewing; human composition moved to Hubchat, user 2026-10-12), extern-mail holders and the multi-holder setting, hub settings and connection status, peer roster, network identity reveal, hub probe | Kept. Local `@org:` mail is a single database transaction; `@net:` mail goes through a native client for the bundled mail hub (same hub protocol as today, so Claude Code sessions and other hosts keep working) |
| D3 | User inbox (pending / read / sent), mark read, clear, urgent tag, retract unsent mail, notices, reply quoting | Kept |
| D3a | Optional custom user-mail tags | New (user 2026-10-17; 4.4.0): up to eight tags, normalized org dictionary and atomic memberships; searchable wrapping tag toggles require all selected tags (AND), match retained mail before cursor windowing and intersect search. Used choices page completely and update on arrivals/deletions;10px nowrap pills use one plus +N in the preview line. User-inbox Mail reply kind label/icon is hidden; quote and other kinds remain. Stable hashed hues with dark/light contrast. No tags over the hub. See [mail tags](mail-tags.md) |
| D4 | An agent can list only its waiting mail (`orgtree_inbox` list/fetch/chunk); nothing recalls what it and one correspondent said, and the cheap-compact notice names no correspondents | New (user 2026-10-09, decision 55): `orgtree_inbox action=conversation peer=…` lists the mail both ways with one agent, the user, `@org:` or `@net:` (20 a page, at most 100, 500-character previews, 16,000 characters a page); `fetch` also returns mail the agent sent; the fresh-session note tells the agent to recall a conversation before replying and names its six most recent correspondents |
| D5 | Outside mail (`@org:`, `@net:`) goes to the org-mailbox holders even when they are halted or frozen: it waits in their queue, nobody else gets it, and an `@org:` sender is told it was delivered. With no live holder, the inbox goes to the first live top-level agent even if it is halted | Changed (user 2026-10-09, decision 59): it goes to the holders who can run; while none can, to the first top-level agent who can run (the audience stays with the holders); with no live holder, the inbox goes to the first top-level agent who can run. When nobody can run it waits with the holders and the user is told |

### E. Questions and requests

| # | Today | After the rewrite |
|---|---|---|
| E1 | Question cards (1–4 tabs, options, multi-select, free text, dismiss), batch cards with credit and scope tabs, credit counter-offers | Kept |
| E2 | Audience requests that climb the chain one refusable hop at a time (forward/deny by intermediate agents) | Simplified: an audience request goes to the agent it names (or the user) for a yes/no; grants and revokes kept |

### F. Docket

| # | Today | After the rewrite |
|---|---|---|
| F1 | Items with slug, title, kind, description, status, blocked/dropped reasons, owner, reviewer, participants, parent/sub-items, dependencies, superseded-by, done-so-far / next lists, attention flag + dismiss, linked questions, attachments, history, reply to ticket, archive rules (dropped at once, done after an hour, attention keeps it active), counts and badge | Kept |
| F2 | Acceptance criteria and check history (W09/W10) | Removed |
| F3 | W08 evidence: receipts with captured git tree state, artifacts with named grants, findings with dispositions | Removed; evidence is simple notes (kind, reference, note) |
| F4 | Review machinery: review seats and seat requests, candidate verdicts, `approve_stage`, review packets, `approved` reachable only through a verdict | Removed: `review` and `approved` are ordinary statuses an owner or reviewer sets |
| F5 | Post-completion addenda, objective notices / scope archive, earlier-holder read rights | Removed |
| F6 | Resource reservations and landing slots (`orgtree_reservation`) | Removed |
| F7 | Quick staff from a ticket (request / under assignee / top level) | Kept |
| F8 | A fresh session (cheap compact, provider or account switch, a session that could not be resumed, a rehire onto a new session) starts with the last status, recent correspondents and a digest, but no list of the agent's docket items (3.x carried up to 8 only in an experimental handoff record, behind a `handoff.flag` file that is off by default) | New (user 2026-10-09, decision 64): the fresh-session note lists the agent's live items (owned and backlogged, open, in progress, blocked, in review, approved or deploy-ready; backlogged ones apart) and the items in review that name it as reviewer, with slug, title, status and first next step, newest updated first, at most 30 plus a count of the rest and the `orgtree_work` call that lists them all. A one-time snapshot: not in the instructions or any fingerprint. Updated 2026-10-16: lead with current scope/blockers/dependencies, recorded worktree evidence and latest superior messages before older history; saved history and digest retain bounded shell inputs (see `recovery-commands.md`) |

### G. Presentations, files, watchdogs

| # | Today | After the rewrite |
|---|---|---|
| G1 | Document gallery, reader (markdown/html), isolated HTML preview, download, dismiss; file delivery cards; images inline | Kept |
| G2 | Watchdogs (file, command, process, stream, activity; event/silence; one-shot; pause/resume/remove) | Kept; "supersede" action removed |
| G2a | Watchdog clocks after restart | Fixed (user 2026-10-17): persist next poll/quiet timestamps; at most one catch-up, then resume original recurrence. Explicit resume resets; a current poll match suppresses overdue silence. See [watchdog recurrence](watchdog-recurrence.md). |
| G3 | Agents are told to deliver with `orgtree_send_file` whatever the user asks them to send and to present "only when they wanted to READ a document in-page", so reports and `.md` files reach the user as download cards | Changed (user 2026-10-09, decision 57): anything the user is meant to read (report, plan, proposal, write-up, summary, any `.md`) is always presented with `orgtree_present`, even when they ask for it to be sent; `orgtree_send_file` is only for files wanted as files (installers, logs, exports, images, archives). Same rule in both tool descriptions; a markdown body over 64 KB is refused with "present a shorter document or split it across several cards" instead of "or send it as a file" |
| G4 | `orgtree_present` takes markdown only as `body`; `path` takes only an `.html`/`.htm` mockup | Added (decision 58): `path` also takes a `.md`/`.markdown` file, read as the markdown body under the same 64 KB limit; nothing else changes |
| G5 | A watchdog's id is `wd` and random hex digits, and the desktop's Monitor event card heads a fire with it | Changed (user 2026-10-09, decision 67): a new dog's id is the slug of its name (or of its kind and target), unique per owner with `-2`, `-3` on a clash, and its name is set to that id, so its mail, monitor event, `list` and chip show it; `owner/id` names another owner's dog; older dogs keep their ids |
| G6 | To open an agent's scratch folder on disk, find its path manually | New (user 2026-10-11; coordinator scope ruling): native desktop agent Open > Open scratch folder opens an existing directory in the OS file manager for live/archived agents. Stored paths remain authoritative after imports/renames; missing folders report an error without creation. Browser/phone has no native action. Details: `scratch-folder.md` |
| G7 | Projects cannot synchronise a group or show how many wait on them | New (user 2026-10-19): `project_listener` dogs receive a project's fired events (sync wake) and `listener_watch` dogs fire at an armed-listener `count` (monitor); `orgtree_project fire_event`/`listeners`; watchdogs may carry `fire_actions` (orgtree_* calls run as the owner at fire time, authority rechecked, results in the fire mail, depth limit 4; not on `fair_queue`). Cyan lines/cards (`x/y` per watch), magenta mail-queue card, desk Listeners tab. See PROJECT-NODES.md § Event listeners. |
| G8 | Watching an MQTT broker needs a command or stream dog around an external client | New (user 2026-10-19 17:40Z, 4.4.0): `kind=mqtt` subscribes to a topic filter on an `mqtt://`/`mqtts://` broker at QoS 0, optionally narrowed by `payload_pattern`, and fires with topic, time and payload text behind an UNTRUSTED label (retained values ignored unless `retained: true`). It needs the owner's web tool. Credentials come per dog, as a file in the owner's folders (re-read on each connect; username/password, client cert/key, custom CA, client_id) or inline (sealed with AES-256-GCM under a DPAPI machine key, never shown in lists, transcripts or logs). Dogs share one connection per broker and credentials, reconnect with backoff, show the connection state, and alert on refusal and outage. Desktop card rows: credentials label, payload filter, connection. See [mqtt watchdogs](mqtt-watchdogs.md). |
| G9 | Waiting on a WebSocket feed needs a stream dog around a CLI client, which reconnects badly and puts tokens on a command line | New (user 2026-10-19 21:00Z/21:01:59Z, design approved by the coordinator 21:14Z, 4.4.0): `kind=websocket` dials a `ws://`/`wss://` URL (secret-named query parameters refused; they go in `credentials.query`), sends optional `hello` messages after every connect and an optional `heartbeat`, offers `protocols`, and fires with the text messages matching an optional regex behind an UNTRUSTED label (binary ones as their size; 1 MiB cap). `orgtree_watchdog action=send` writes one text message (at most 64 KB) on a connected dog's live connection for its owner or a superior holding the web tool. Credentials as for mqtt (file or sealed inline): headers, bearer, Basic, query, secret hellos, CA and client certificate. One connection per dog, mqtt's backoff (Retry-After honoured), pings after 30 s quiet, dead after 75 s, alerts on refusal, outage and recovery. Violet chip outline and ⇄ glyph. See [websocket watchdogs](websocket-watchdogs.md). |

### H. Providers, accounts, usage

| # | Today | After the rewrite |
|---|---|---|
| H1 | Providers page, enable/disable, install/sign-in detection, model tiers and versions, legacy models toggle, conditional Gemini tiers | Kept |
| H2 | Codex CLI version-drift report | Removed |
| H3 | API-key accounts (add with a key, metered spend shown in Usage), per-provider "use API-key accounts as fallback" and "use subscriptions for inference" switches | Kept. The API-key fallback switch stays; the per-provider "use subscriptions" switch became an active checkbox on every account, the native sign-in included (decision 41). Only the legacy `claude setup-token` key rows (`/api/accounts/readout`, no longer reachable from the UI) are not carried over |
| H4 | Account registry (add managed profile, import, remove, sign in, identity check, tint), limit marks list and clear | Kept |
| H5 | Usage window: Claude bars per account, Codex rate limits, Antigravity usage, OpenRouter credits, usage glow | Kept |
| H6 | OpenRouter key, catalog search, favorites as tiers, harness choice | Kept |

| H7 | Every org could use every signed-in account | New (user 2026-10-10, 4.2.0): Org settings › Accounts ticks the accounts an org may use (default sign-ins, registered logins, OpenRouter, language model servers; all ticked by default, a new sign-in starts ticked). The engine enforces it on every account choice (hire, rehire, switch, retool, staff, fallback, continue-on, balancing, the turn gate, the usage board, `orgtree_account_mark`); an agent on an unticked account moves at its next turn or stops saying none is left. Usage and Usage history opened from an org window show its accounts, the rest behind "Show all accounts"; recording is unchanged |
| H8 | Agents receive usage only in their turn envelope | New (user 2026-10-11): `orgtree_usage` reads the saved cache during a turn, with exact account/provider/window filters and bounded account pages. An optional single-account refresh needs inherited runtime permission in addition to inspection, is rate limited, and causes no inference or account switch. Missing/stale/unsupported values stay explicit. Contract: `usage-query-proposal.md`. |
| H9 | No Muse Code | New (user 2026-10-12, 4.2.0): Muse Code is a provider (Wonder, Wonder Full, Spark), offered per the signed-in account's own catalog, contributor mode off on every process, its own effort names, usage (5 h and weekly, Muse's dated observations), freezes, opt-in account fallback among Muse logins, sign-in, the Muse Eggshell theme and Providers/Usage/hire UI. Cost and cache lifetime are unknown (Muse publishes neither). Contract and gaps: `muse-code.md` |

### I. Settings

| # | Today | After the rewrite |
|---|---|---|
| I1 | Org settings: folders, grants, compact threshold, default tools/visibility/account/permission mode/effort, auto-resume | Kept. The compact threshold is handed to the CLI: Claude Code compacts at it (`CLAUDE_AUTOCOMPACT_PCT_OVERRIDE`) and Codex at that share of its context window (`model_auto_compact_token_limit`); a running CLI keeps the value it started with. Antigravity has no such setting |
| I2 | Org settings: auto cheap compact (before a known-cold turn) | Kept: before a turn whose prompt cache is known to be cold (expired, or the prompt prefix changed) and whose context is above the setting's occupancy, the agent continues on a fresh session seeded with a summary of the old one. An unknown forecast never resets. The default occupancy is 25% (user 2026-10-08; 3.x 50%), and an agent's override merges key by key over the org's setting, as in 3.x |
| I2b | Org settings: account fallback default, org-mailbox multi-holder, network hubs and autoconnect | Kept |
| I2c | Org settings: cheap-compact before auto-resume | Inert |
| I2d | Org settings: headless mode (Autonomy) | Restored in 4.11.1 (decision 112): behavioral per-org "no user present" toggle (no API-key requirement), ON by default on standalone engines (both new orgs and existing orgs with no stored value) and OFF on desktop |
| I3 | Runtime: max concurrent turns, turn time limits | Kept |
| I4 | Runtime: "keep agents warm" | "Keep agent processes warm" works as in 3.x (B4, decision 42); off = close each CLI after its turn. Changed (user 2026-10-14, decision 77): with warming off (or switched off), a Claude Code process or Muse host running background work stays open until that work is over and its result has reached the agent, then closes; 3.x kept such a Claude turn open until the CLI exited instead. See `background-work.md` |
| I5 | Runtime: wait for MCP tools | Kept (see B3) |
| I5b | Runtime: git periodic fetch, working checkups, idle docket reminders, blocked docket reminders, include account selection when requesting staffing | Inert |
| I6 | Charters (presets, user folder, external template folders), org.md, hire defaults, app defaults | Kept, with one change (4.5.13, user 2026-11-11): a hire created with a folder its superior does not hold, or holds read-only, is no longer refused (3.x №30); the superior chain is raised to it at creation, as when the folder is granted after the hire. An agent still grants only inside its own folders. Since 4.15.0 (USER 2026-12-22 medf4b2b4b619) the same holds for the tools, tool groups and MCP servers the user turns on in a draft or in an agent's settings (`raise_tools`, `scope::tool_grant`): every superior that lacks one gets it; anything else beyond the superior's own is still clamped at a hire, and nothing merely stored is passed up |
| I7 | Enter sends in message composers | App settings › Display › Typing › Enter key: Send message (default; Shift+Enter for a new line) or Insert new line (Ctrl+Enter sends). Shared across desks, inboxes, docket replies and multiline question answers; single-line inputs unchanged (decision 48) |

### J. Mail hub, notifications, updates

| # | Today | After the rewrite |
|---|---|---|
| J1 | The engine hosts the local mail hub on port 7370; hub hosting settings | Kept (same hub product, started the same way) |
| J2 | Desktop notifications and the Attention view (questions, urgent mail, ticket attention) | Kept |
| J3 | Updater maintenance handshake (install at idle) | Kept |

### P. Agent tools removed

Agent ordering addition (user 2026-10-11): `orgtree_reorder` positions live
strict descendants among current live siblings. New agent hires (`orgtree_hire`
and staff's hire form) require an explicit zero-based `index`; superior insertion
excludes its anchor. Existing non-agent defaults and insertion authority/scope/
credit rules remain. Inspection exposes live indices/counts. Move/Promote/Demote
share canonical dispatch and serializable membership policy (verified 2026-10-12).
See `agent-ordering.md`.

`orgtree_self_restart`, `orgtree_prime_restart`, `orgtree_restart_wake`, `orgtree_self_relaunch`,
`orgtree_prime_relaunch` (agents restarting Orgtree itself) · `orgtree_reservation`,
`orgtree_resource_reservation` · `orgtree_submit_report` (use `orgtree_present`) ·
`orgtree_preview`, `orgtree_capabilities` (user 2026-10-06: not needed).

Kept at the user's decision (2026-10-06): `orgtree_staff`, `orgtree_swap`,
`orgtree_self_subjugate`, `orgtree_thaw`, `orgtree_continue_on`, `orgtree_account_mark`,
`orgtree_state_inspect`, and `orgtree_list_orgs`. `orgtree_send_notice` becomes
`orgtree_message` with `notice: true` (old name kept as an alias).

State inspection additionally exposes the caller's whole subtree at every
visibility, including `self`, and everything its chart shows (user ruling
2026-10-07 08:28Z, DECISIONS 49). This deliberately widens 3.x inspection;
archives remain opt-in and the safe-field projection is unchanged, except that
`scope` also shows each agent's effective folders, path and mode (DECISIONS 69).

`orgtree_retool`'s `add_dirs` adds folders and keeps the agent's others (and its
reports'); naming a folder it holds changes its mode. The new `remove_dirs`
removes folders it holds and refuses one it does not hold. 3.x replaced the
whole list, with a warning in the tool text (user ruling 2026-10-10 11:50Z,
DECISIONS 69). A hire's and a rehire's `add_dirs` still set the whole list. The
retool result lists the folders added, changed and removed, the agents beneath
whose folders a narrowing clamped, and the agents above that a deep grant raised.

New-hire settings parity (USER 2026-10-24): creation stores staged model_version/session/peer_mail/auto_cheap_compact atomically; hire/staff creation tools accept them, restoration keeps saved preferences. Version-specific speed/effort uses the staged pin, and Muse uses its selected login. Superior insertion still inherits only its four permission fields.

Selected settings auto-save (USER 2026-10-24): project draft gear stages each change without Save; Organization settings and both Default org settings placements save dirty fields serially, discrete edits immediately and text/numeric edits after750ms. Org charter alone keeps explicit Save with revision checks, never blur/close publication. Live agent/project, Hosting, LM server, OpenRouter key and org logo submission controls stay explicit.

Draft settings parity (USER 2026-10-24): shared Charter/Model/Scope/Tools controls and credit editor, local immediate retention through close/reopen, complete atomic hire payload; existing-agent-only actions hidden before hire. See docs/agents/desktop-and-renderer.md and draft-hires glossary.

Credential lookup deadlines (coordinator2026-10-24): both signed-in brokers allow20s lookup/25s pipe/30s engine-adapter requests; local gh version/help bypass credentials. Fixed error codes, native fallback, slots/size/auth and decision94 caching stay unchanged. See credential-bridge.md.

## 11. Decisions I need from you

1. **New schema + one-time import** (recommended), rather than running on the 3.2 per-org schema.
   The old schema's design (org lock, revision row, compatibility view) is what we are leaving.
2. **The ledger above** — approved 2026-10-06. Decided along the way: HTTP for loading and
   actions with the existing push sockets (one-socket-per-window was considered and dropped),
   agents over their CLIs' own pipes; kept in the MVP: the boot-time background engine, cache
   forecasting, the MCP waiting state, the org mailbox with `@org:`/`@net:` mail, the hiring credit
   cascade, account fallback, mid-turn effort changes for Claude, typed system-message cards (D1),
   API-key accounts with the fallback and subscription-inference switches (H3), and the agent
   tools listed as kept in §10 P. Everything else as written.
3. **Process keep-alive defaults** (B4): 10 minutes idle, at most 64 idle CLIs. A Claude CLI
   process measured 300 MB working set / 550 MB private on this machine today, so one parked CLI
   per agent at 1,000 agents is not possible here (it would need hundreds of GB).

## 12. Build order (after approval)

1. Workspace, config, logging, data-root lock, PostgreSQL start/stop, migrations, launch protocol,
   desktop routes, static UI → the app opens and lists orgs.
2. Importer → your orgs, agents, docket and mail appear.
3. Record feed + app feed + tree/ops/settings routes → canvas fully live; hire/move/retire work.
4. Agent runtime + Claude driver (control channel: tools, hooks, interrupt) + chat route →
   agents run and talk.
5. Mail, inbox, asks, docket, documents, files, watchdogs, audiences, killswitch/halt/freeze.
6. Codex, Antigravity, OpenRouter drivers; accounts, usage, providers.
7. Mail hub hosting, notifications, maintenance, Electron launcher change, packaging (version
   4.0.0).
8. Background engine: `host` mode (supervisor, attach descriptor, liveness, unelevated start) and
   the boot task registration pointing at the new binary.
9. Before publishing 4.0.0: the direct upgrade from 2.x data (A3).

Each step lands as commits on `rust-engine`; I tell you when a step is usable.

**Keeping the changes separable (user 2026-10-06).** Three kinds of change never share a commit:
1. the engine itself (`engine/rs/**`), on `rust-engine`;
2. the desktop changes the rewrite requires (the launcher picking the binary, packaging, the
   boot-task registration, the renderer joining transcript rooms, and UI changes that follow from
   the featureset differences, such as removing controls for settings that no longer exist), on
   `rust-engine`, in their own commits;
3. purely visual UI work (tidying settings menus and the like; never the canvas), on a separate
   branch `rust-engine-ui` stacked on `rust-engine`, so it can be dropped without touching
   anything else.


Custom apps (USER2026-10-25;4.5.0 overnight implementation): org definitions and independent JSON panels, agent parity and org-modifying tools including Logo. Unruled defaults remain provisional for morning review. See [custom apps](custom-apps.md) for current milestone, bounds and authority limits.
