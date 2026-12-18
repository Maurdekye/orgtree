# AGENTS.md — working on Orgtree

Named app events use a durable armed-listener snapshot and private delivery
outbox, never the coalescing metadata bus or project ancestry. Source mutations
lock owner scope before app rows; nested fire actions run after all app gates
and DB connections are released. See [Apps](docs/rust-engine/custom-apps.md).
[verified: `domain/apps/events.rs`; 2026-10-26]

App creation for the user: (1) app_create declaring events, (2) panel_open to
create its closed panel, (3) arm an app_listener on that exact panel/event,
(4) mention the panel to the user with its returned @panel:<org>/<slug> ref
so they can explicitly visit it. Never listen on all panels for this workflow.
See [app-creation instructions](docs/skills/orgtree-working/team/tool-apps/SKILL.md#creating-an-app-for-the-user).
[decided: user 2026-10-27]

Presentations and apps stay separate (user 2026-10-26): presentations are one-way, apps two-way and reach agents only through declared events; mail.send is removed. Apps are custom UIs for the user, not persistent program environments (user 2026-10-27). Full text: [apps vs presentations](docs/rust-engine/custom-apps.md#presentations-and-apps-stay-separate-moved-from-agentsmd).
[decided: user 2026-10-26, 2026-10-27; verified: `canvas/{docs,gallery}.tsx`, `canvas/apps/ui.tsx`, `domain/apps/{wire,policy,bridge}.rs`]

Read this file before working in this repository. It is the startup guide, not a landing log. Detailed rules, source references and the complete earlier notes live in the [topic index](docs/agents/README.md).

Installer shutdown fixtures need a trusted synthetic data parent, even when a
runner redirects `LOCALAPPDATA`; never relax product attach ACL checks. See
[native test homes](docs/agents/development-and-verification.md#portable-root-test-output).
[verified: `tests/installer-elevation.test.mjs`; 2026-10-26]

The attach trust rule has three copies (`policy.ts`, `tools/installer-upgrade.ps1`, the engine's
`credential_broker.rs`): change all three; `tests/descriptor-trust-drive-root.test.mjs` holds the first two to one table. Any drive letter's root is judged without DELETE. See
[startup and release](docs/agents/startup-and-release.md). [decided: user 2026-11-14]

Remote access (4.6.0): a member is trusted like an SSH sign-in under the owner's account; the member route
table is workspace scoping, not a security wall. Never describe it as isolation. The door listens where the
owner chooses (Tailscale, private network, 127.0.0.1). See [remote-access-security](docs/rust-engine/remote-access-security.md).
[decided: user 2026-11-14]

Hovering or focusing a mini node, agent or project, always shows its name on the
floating plate above every card, also while desks are open (pinned or popped out;
replaces 0a47651). Never hide or cover it. See [identity hover](docs/rust-engine/agent-identity-tooltip.md).
[decided: user 2026-10-26 "Never hide on hover"; 2026-10-27 names above nodes; verified: `canvas/farzoomname.tsx`; 2026-10-27]

Apps derive org-internal capability/file defaults from origin policy; user Deny
wins and survives agent code replacement. Agents create only closed panels and
never show windows. See [custom apps](docs/rust-engine/custom-apps.md).
[decided: user2026-10-26; verified: `domain/apps/{policy,storage,file_scopes}.rs`]

App/panel mention context menus share Apps-list settings and confirmed deletion.
An app's New panel creates a fresh closed/off panel through panel_open closed:true,
the same insertion path agents use, without showing or running it. See
[app mentions](docs/rust-engine/custom-apps.md#mentions-2026-10-27).
[decided: user 2026-10-27; verified: `canvas/apps/links.ts`, `domain/apps/storage.rs`]

The Apps list shows apps newest first and panels in creation order; never reorder by running/shown/hidden state; Renderer CSS must use theme variables `styles.css` defines (an undefined `var()` silently drops its declaration). Full layout rules: [Apps list order](docs/rust-engine/custom-apps.md#apps-list-order-and-layout-moved-from-agentsmd).
[decided: user 2026-10-26, 2026-10-27 m4dcfc15be8e3, mcc0591ec051b]

Custom app actions use parent-only, code/panel-bound sessions and native owning-document
permission prompts; sandbox HTML never receives a credential or permission method.
App definitions retain portable named event declarations; declarations grant no
execution or subscription. See [custom apps](docs/rust-engine/custom-apps.md).
[verified: `domain/apps/{wire,storage,templates}.rs`; 2026-10-26]

App file/portability IO enters a private scope on each blocking worker,
including nested path helpers; ordinary verbose diagnostics stay enabled.
App content a recipient actor reads back from the DB (docket assignment notice,
named event delivery or older mail) logs by mail ID in every line; ordinary mail
logs as before. See [custom apps](docs/rust-engine/custom-apps.md).
[verified: `trace::private_app_blocking`, `trace::private_app_content`, `domain/apps/{file_access,file_scopes}.rs`, `tools/apps.rs`, `runtime/actor.rs::mail_of`; 2026-10-26]
App files use native read grants, opaque per-panel references and bounded reads.
Folder/computer scopes and separate write grants retain paths in native code;
outside-org file changes need one-shot native confirmation; org changes do not. Agent writes also require
live writable folder/edit scope.
Only the exact media GET route substitutes an asset ticket of the running panel
for desktop authentication; no general engine credential enters HTML. Hide and
session renewal keep links; revocation cancels active bodies. Agents require both app grants and their current folders.
See the file-access section in [custom apps](docs/rust-engine/custom-apps.md).
[decided: user 2026-10-26; verified: `domain/apps/file_access.rs`, `http/app_files.rs`, `canvas/apps/files.ts`]
Apps New counts are org-persisted catalog metadata; only visible menu entries
are acknowledged, with orgtree_apps mark_seen parity.
App panels default to centered modals; the pin pins one to the window like a
pinned desk, in the org pin layer (canvas pins were retired 2026-10-26; migration
0069 floats old ones). Native Apps chrome uses the shared modal/settings kit.
The app row opens its most recently used panel or creates one, + always creates,
and new panels are named Panel N. App-row gears open app-wide settings
(description above General/Permissions tabs); saved-panel and open-header gears
open settings for that exact panel (Agent settings Name row, then
General/State/Connections/Fire event/History tabs, no section headers),
including closed panels without running HTML. See [custom apps](docs/rust-engine/custom-apps.md)
for placement, permission and tool parity.
[decided: user 2026-10-26; verified: `domain/apps/{storage,labels}.rs`, `canvas/apps/{store.ts,dialog,events,settings,ui}.tsx`]
History rows are only event.fired and panel.started/stopped; event/orgtree.emit
write kind message rows apart (host relays them to orgtree.on); 256 per kind.
An app's own fire emits custom_apps_history, not custom_apps_changed: that
refresh re-posts state.changed, so an app firing on it would loop.
[decided: user 2026-10-26/27; verified: `domain/apps/{storage,bridge}.rs`]
A visible app panel is always running; a hidden one need not be stopped (DB
CHECK, migration 0067). Hide keeps the runtime; Power off and Stop all bump
run_generation, which fences bridge sessions and desktop leases. Hidden running
panels stay mounted and parked inside the viewport, never display:none or
offscreen, because Chromium throttles such frames. See
[custom apps](docs/rust-engine/custom-apps.md#background-panels-2026-10-26).
[decided: user 2026-10-26; verified: `domain/apps/{runtime,storage,bridge}.rs`, `canvas/apps/ui.tsx`]
App events carry privacy across subscriber/overflow handoffs; authorized delivery
keeps content while watchdog diagnostic output/history omit it.
Hide refuses prompts but keeps the running session; power off and replacement
discard prompts and authority, while grant edits use a separate revision from code. Portable version1 app bundles never carry grants/IDs/links or
machine placement; imports get fresh closed panels and implicit local org authority.
Bundle bounds, export files and import pinning are in [custom apps](docs/rust-engine/custom-apps.md#whole-app-portability-backend).
Templates carry only inert app definitions/initial data; restore creates no panels
or grants. Panel links and their app.event signals were removed (user
2026-10-26); agents follow panels only through app_listener subscriptions.
[verified: `canvas/apps/actions.ts`, `canvas/apps/{host,permissions}.tsx`, `domain/apps/{bridge,files,storage,wire}.rs`; 2026-10-26]

Mail list previews cap tags at four, with active filter matches first and a
hover-only (+n) count; detail and picker tags remain uncapped. See
[mail tags](docs/rust-engine/mail-tags.md). [decided: user 2026-10-25, 2026-10-27; verified: `canvas/mail.tsx`]

Text-edit and spelling menus use Chromium's context flags and the originating
webContents/session, including popouts. See [text menus](docs/agents/desktop-and-renderer.md#text-editing-and-spelling-menus-2026-10-24-445).
[verified: `main/editmenu.ts`, `canvas/contextmenu.tsx`; 2026-10-24]

Only undelivered mail collapses under one queue separator, including system
cards; current-turn input and the live reply stay visible. Actor activity guards
current-turn membership. See [pending mail](docs/rust-engine/pending-mail-collapse.md).
[decided: user 2026-10-24 21:36Z; verified: `canvas/{desk,transcriptflow}.tsx`]
Spelling probes complete a typed word boundary before asserting native markers;
see [the capture control](docs/agents/development-and-verification.md#renderer-capture-and-rig-traps).

Muse thought durations use matching native reasoning item start/completion
boundaries, never a whole-turn duration or an item update as a start. Missing
starts stay unknown. See [Muse thought timing](docs/rust-engine/muse-thinking-time.md).
[decided: user 2026-10-24; verified: `runtime/muse_thinking.rs`, `runtime/actor.rs`]
OpenCode ACP `agent_thought_chunk` deltas buffer in `Turn.acp_thought` + `Turn.thinking` with live `thinking_start`/`thinking` SSE before committing one `thought` part (`thinking_clear: true`, `#[nolog]`) on the next transition. See [OpenCode ACP](docs/rust-engine/opencode-acp.md). [decided: user 2026-10-29; verified: `runtime/actor.rs`]

Menus on transparent boundaries measure the pressed text element for position,
retaining their original identity anchor. See [viewport anchoring](docs/agents/desktop-and-renderer.md#selection-menu-viewport-anchor-2026-10-24-445).
[verified: `canvas/contextmenu.tsx`; 2026-10-24]

Standalone user MCP cards describe the user handler's supported fields, with pre-dispatch refusal of unsupported options; do not clone agent mail/interrupt capabilities into them. See [the user-endpoint contract](docs/rust-engine/STANDALONE-ENGINE.md#user-tool-card-boundary-2026-10-23). [decided: user 2026-10-23; verified: `tools/usermcp.rs`]

Ticket/presentation menu actions capture their owning composer before metadata reads; Quick chat owns only its canvas content. See [composer ownership](docs/agents/docket-and-presentations.md#object-actions-belong-to-a-composer-2026-10-22). [verified: `canvas/composerobjects.tsx`; 2026-10-22]

Template watchdog import stages paused without smoke or immediate effects, then arms eligible portable dogs after all rows exist. Never export runtime memo or credential references, including nested fire-action credentials; explicit audiences restore through grant_tx. See [template links](docs/rust-engine/template-links.md). [verified: `domain/template_links.rs`, `runtime/watchdogs.rs`, 2026-10-22]

Template node creation records one net inherited-audience delta around all canonical node steps, before the unchanged explicit-grant restore phase. Keep notices in the transaction and publish Effects only after commit. See [template portability](docs/rust-engine/template-portability.md). [verified: `domain/templates.rs::create_nodes`, `http/orgops.rs::create`;2026-10-23]

Agent-to-agent audiences: any live agent ancestor of both endpoints may grant, deny or revoke (`audiences::common_ancestor`, agents only; projects keep the manager rule); there is no granted-by column and grants survive moves. [decided: user 2026-11-03 m6b316c65b4ab; verified: `domain/audiences.rs`, 2026-11-03]

Recursive project fires must construct nested futures with `util::boxed(|| ...)`: `Box::pin(f())` still grows debug poll frames at every level, even with the depth-four cutoff. See [fire-action stack verification](docs/rust-engine/tool-cards.md#fire-actions). [verified: `domain/listeners.rs`, 2026-10-22]

Rig-proof synchronization rules (AGY auth counts, undo snapshots, seed waits, quota freezes, cold-reset, session-boundary removal, new-hire layout, org-account picker, provider chips, focused-retire, startup switch): see [proof synchronization notes](docs/rust-engine/test-rig.md#proof-synchronization-notes-moved-from-agentsmd). Read them before editing those proofs.

## Setting text case

Every setting name, description/help text, settings section header and settings-screen button label uses sentence case: capitalize the first word and retain proper nouns, product names, acronyms and literal identifiers (Orgtree, Claude Code, Codex, Hubchat, MCP, org.md). Apply this to new and changed settings and keep quoted glossary/user-documentation labels aligned. [decided: user 2026-10-24, settings capitalization]

## Read this first

[Python removal scope](docs/python-removal.md).

Windows installer task suspension is transactional across Prepare/copy/Register;
keep the protected snapshot and failure/exit hooks, defer starts until commit,
capture a fresh baseline before each new suspension, and distinguish disabled
tasks from triggers off. Silent post-Prepare exits restore explicitly before
Quit; GUI-end callbacks alone do not run on that path. Startup failures have visible
Retry/Quit without bypassing Session 0. See [update recovery](docs/rust-engine/run-on-boot.md#failed-updates-and-startup-recovery-445).
[verified: `tools/boot-engine-task.ps1`, `build/installer.nsh`, `main/{runonstartup,sessionlaunch,index}.ts`; 2026-10-26]

Providers Refresh and post-login verification share serialized ordinary discovery; the default Codex row reuses the native sign-in flow. Tool refresh requires inspection + runtime. See [provider refresh](docs/agents/providers-and-accounts.md#explicit-provider-refresh-and-default-codex-sign-in-2026-10-23). [verified: `providers/status_refresh.rs`, `canvas/accountsregistry.tsx`;2026-10-23]

1. **Work on the assigned line and scope.** Current development is the Rust engine in `engine/rs/` on local `rust-engine`; the assignment/team notes name the current release line and exact base. The 3.x Python rewrite is stopped; its procedures are historical. Read [PLAN §10](docs/rust-engine/PLAN.md#10-user-facing-differences--complete-ledger), [DECISIONS](docs/rust-engine/DECISIONS.md) and [HANDOFF](docs/rust-engine/HANDOFF.md). Preserve 3.x product behavior unless a signed decision changes it. Current user rulings and the assignment take precedence over old notes. [decided: user 2026-10-06, DECISIONS 1–2, 45]
2. **Keep source, live data and ownership separate.** Use your own worktree and branch from the exact base assigned by the integrator. Never edit another author's checkout or use a bare shared `git stash`. Never link or copy source or `node_modules` between worktrees. Commit your work before probing a base or mutating it for a control. Rebase/cherry-pick with `git -c rerere.enabled=false`; inspect resolutions and Unicode before staging. Follow current team instructions for source/output locations. [Worktree guide](docs/skills/orgtree-working/workspace/worktrees-and-git/SKILL.md); [machine traps](docs/skills/orgtree-working/workspace/machine-traps/SKILL.md). [decided: user 2026-10-05; team charter]
3. **Do not touch live Orgtree data.** Work only on authorized source and your own scratch. Do not build an installer, install, restart, publish, release, tag or push without explicit assignment. Integration and releases belong to the coordinator or its named owner. Never use a bare SAFE_START engine as a substitute for an isolated test rig: it can still read real sign-ins and run provider probes. [Rig guide](docs/rust-engine/test-rig.md). [decided: user/team charter; verified: apps/desktop/main/policy.ts]
4. **Prepare before heavy work.** Heavy build/check/test/renderer/capture/packaging phases require the current machine-wide build permit, memory floor, process containment and assigned output scope. Read the current project Summary/team instructions and [build guide](docs/skills/orgtree-working/workspace/builds-under-the-lock/SKILL.md); do not revive the retired file lock or Python/P03 recipes. Release the permit immediately after the phase, before reports or unrelated work. Do not end a turn with your children still running. [decided: user/team charter]
5. **Use the current verification phase.** Run the author's focused checks appropriate to the change; use a meaningful failing control where it fits. Independent review, full combined rounds and publishing checks follow the current user/coordinator phase, not an old blanket rule. Do not run the full baseline or broad suites without assignment. A skipped, empty, timed-out or crashed test is not a pass. Keep raw status/signal/error and measured limits; check that the intended source actually ran. [Verification notes](docs/agents/development-and-verification.md). [decided: user 2026-10-16, phase-specific verification; team charter]
6. **Respect decisions and boundaries.** Search current source comments and the relevant topic before changing behavior. Keep one owner per piece; respect stopped work, waivers and review caps. A folder/tool grant is not authority for unrelated work or deletion. After a timed-out write, read state before retrying. Report exact committed/tested/integrated/built states separately. [decided: user/team charter]

For operating-policy ownership and stale inherited-checkout guidance, use the [current rule-home map](docs/agents/development-and-verification.md#current-operating-rule-homes). Keep mutable local limits and the current phase in their designated shared/team/project home. [decided: user 2026-10-22, operating-rule reconciliation]

Before launching any test/rig/capture/fixture window, follow [session and clipboard isolation](docs/agents/development-and-verification.md#test-window-session-and-clipboard-isolation-2026-10-24): Session 0 or a never-switched private desktop, never the user's signed-in desktop or real clipboard. [decided: coordinator 2026-10-24]

Before renderer or desktop-main tests, visual captures or rig proofs, read the [test and capture traps](docs/agents/development-and-verification.md#renderer-capture-and-rig-traps): reduce DOM assertions to scalars, run main's own closures rather than one handler's text, wait for paint, and verify the PNG and the engine log being measured. [decided: coordinator 2026-10-21, standing-note relocation; main closures verified 2026-10-22: `tests/run-as-administrator.test.mjs`]

Run renderer tests only through `apps/desktop/renderer/tests/run.mjs` (it takes `--test-name-pattern`) and root tests through `npm test` / `node tests/run.mjs [files]`. Bare `node --test`, or bare `timeout`, has no Job, heap cap or timeout: one red DOM assertion grew such a run to 41 GB. See [memory guards](docs/agents/development-and-verification.md#renderer-test-memory-guards-2026-10-26). [decided: coordinator 2026-10-26; verified: `tests/run.mjs`, renderer `tests/{run,testguard}.mjs`]

Rig live-root guards retain import-time `APPDATA`/home/data-override paths after fixture environment replacement; fixture/keeper allowlists carry validated `RIG_PROTECTED_ROOTS` across fresh imports without narrowing the captured set. Set original overrides before importing the rig. See [rig isolation](docs/rust-engine/test-rig.md). [verified: `tools/rig/{lib,broker-synthetic}.mjs`, `tools/rig/tests/live-roots.test.mjs`; 2026-10-22]

Seed-completion waits account for the helper grace before CLI execution; retain
placement settings and bounded failure. See [rig seed timing](docs/rust-engine/test-rig.md#what-keeps-it-safe).
[verified: `tools/rig/proofs/account-windows.mjs`; 2026-10-25]

## Engine and desktop invariants

- Chat audio is click-to-load; video opens on render, paused; maximize needs
  the `fullscreen` grant in `main/windows.ts`. Capped at256MiB, streamed only
  after file authorization, ranges bounded to the opened size. Keep image
  behavior, Download, staging/Files rows; release playback offscreen/hidden/
  unmount/source changes; native controls own their keys. See
  [media cards](docs/rust-engine/chat-media-cards.md).
  [decided: user2026-10-25,10-30; verified: `canvas/media.tsx`, `http/media_file.rs`]

- Native proof admission accepts the owner's C build home/run scope and retained
  D rigs, preserving canonical/reparse and disposable metadata/DB checks. See
  [native fixture inputs](docs/agents/development-and-verification.md#renderer-capture-and-rig-traps).
  [verified: `domain/native_fixture.rs`; 2026-10-25]

- Every file the engine compile reads outside its crates (an `include_str!` path
  or a `build.rs` input such as `docs/releases.json`) is copied by
  `standalone/Dockerfile` and has its own exception in its allowlist;
  `tests/standalone-docker-context.test.mjs` checks both. See
  [Changelog build inputs](docs/rust-engine/STANDALONE-ENGINE.md#changelog-build-inputs-2026-10-25-445).
  [verified: `standalone/Dockerfile`, `orgtree-engine/build.rs`; 2026-10-25]

- Every Orgtree release ships the official standalone (headless) engine, from the
  release's own commit: `orgtree-engine-standalone-<v>-linux-x86_64.tar.gz`, the
  image built from that binary (`-docker-amd64.tar.gz`) and `build-info-standalone.json`
  in the same GitHub release and its SHA256SUMS.txt, and that image on GHCR
  (`ghcr.io/maurdekye/orgtree-engine:<v>`, `latest` for stable only) once published.
  `release.yml`'s `stage` refuses a release without them; `release-standalone.yml`
  adds them to an existing release (4.5.11). Do not drop or rename them in a release. See
  [Standalone engine](docs/ci-release.md#standalone-engine).
  [decided: user 2026-11-10 m7018c8145a9d, m5b62ba4911bb; verified: `.github/workflows/build-standalone.yml`]
- 2026-11-11: Every release also ships the standalone **agents image**
  (`standalone/agents/Dockerfile` on the release's plain image, `build-standalone-agents.yml`):
  `orgtree-engine-standalone-<v>-agents-docker-amd64.tar.gz` and
  `build-info-standalone-agents.json` on the release, `<v>-agents` (+ `latest-agents`
  for stable only) on GHCR when published. Claude Code and Codex are pinned per release
  with auto-update off. Claude Code's licence reserves all rights, so the published image
  never contains its package: the first start installs the lockfile-pinned version onto
  the data volume (`CLAUDE_CODE_INSTALL=first-start`); changing that needs a signed user
  decision. `release-standalone.yml -f part=agents` adds it to a release that has the
  plain image. [decided: user 2026-11-11 ma411eb20ab4d; terms:
  code.claude.com/docs/en/legal-and-compliance; verified: `.github/workflows/build-standalone-agents.yml`]

- Live credit edits subtract the control's accepted grant, not stale tree state;
  draft commits remain absolute. See [draft edits](docs/agents/desktop-and-renderer.md#draft-permission-edits-2026-10-24).
  [verified: `canvas/creditgrant.tsx`; 2026-10-25]

- Unset **New hires go** defaults to Centre; preserve valid saved End/Start/Centre
  choices. See [hire position](docs/agents/desktop-and-renderer.md#new-hire-position-2026-10-23).
  Null before/after anchors are omitted for agent/project creation; explicit
  indices, real anchors and superior placement retain precedence. See
  [creation ordering](docs/rust-engine/agent-ordering.md).
  [decided: user 2026-10-24; verified: `hireposition.ts`, `domain/ops/ordering.rs`; 2026-10-25]

- Limit fallback considers native Claude/Codex sign-ins even without registry
  rows, after registered subscriptions and before paid keys. Preserve native
  eligibility and fresh room checks; never retry the same physical login.
  See [native fallback](docs/agents/providers-and-accounts.md#native-limit-fallback-2026-10-24).
  [verified: `runtime/freeze.rs`, `freeze/continuation.rs`; 2026-10-24]
- Codex 429 rate limits retry in minutes ([doc](docs/rust-engine/rate-limit-retry.md)).
- A bypassPermissions Codex seat with write access gets approvalPolicy `never`, so MCP permission requests, computer use included, are auto-accepted ([doc](docs/rust-engine/codex-elicitation.md)). [decided: user 2026-10-29 m0677fedef18b]

- Files readers merge accepted org-record commits as well as legacy live bumps;
  runtime-only publications keep their cursor. Keep record-without-bump controls
  for mounted readers. See [Files](docs/rust-engine/agent-files.md).
  [verified: `canvas/files.tsx`, `tests/files.test.tsx`; 2026-10-24]

- Credential brokers retain ordered20/25/30second lookup/pipe/request bounds and kill/reap timed-out lookup children; local gh help/version skips auth. Keep fixed codes, native fallback and decision94 caching unchanged. See [bridge deadlines](docs/rust-engine/credential-bridge.md#bounded-lookup-deadlines-2026-10-24). [verified: `credential_{bridge,broker,deadlines}.rs`, `main/credential-bridge.ts`;2026-10-24]

- New-hire preferences (version/session/peer mail/cold-turn override) are stored atomically before warm/start; version-specific effort/speed checks use the staged pin and selected Muse login. Creation tools expose them; restoration retains saved preferences. See [hire preferences](docs/agents/engine-and-storage.md#hire-preferences-2026-10-24). [verified: `domain/ops.rs`, `providers/fast_mode.rs`; 2026-10-24]
- Organization/default settings auto-save dirty fields serially (text/numbers after 750 ms); org.md alone retains explicit revision-checked Save, never blur/close. Project draft gear stages each change before Create. See [settings auto-save](docs/agents/desktop-and-renderer.md#settings-auto-save-2026-10-24). [decided: user 2026-10-24]
- Draft Charter/Model/Scope/Tools tabs share controls with live settings, including credits; edits persist locally without closing and final Hire alone submits all staged fields. Draft settings omit footer Close buttons and show the shared header X. Keep the publish callback stable across draft updates. See [draft edits](docs/agents/desktop-and-renderer.md#draft-permission-edits-2026-10-24). [verified: `canvas/{modals,cards,newproject}.tsx`, `styles.css`; 2026-10-24]

- One-time agent messages/notices suppress new reply-audience grants without
  revoking existing reach; retain the independent header marker through all mail
  readers. See [one-time mail](docs/agents/mail-and-hub.md#one-time-agent-mail-2026-10-24-445).
  [decided: user/coordinator 2026-10-24; verified: `tools/mailtools.rs`, `domain/mail.rs`]

- Working-only checkups skip docket preparation; reminder routing reads only
  the active work page's named identities and required deployment ancestry.
  Never preload unrelated retired reporting history. See [working checkups](docs/rust-engine/working-checkups.md).
  [verified: `runtime/reminders{,/pages}.rs`; 2026-10-23]

- Claude usage retries honor both the per-key minute floor and provider deadline;
  repeated 429s back off to 2 minutes, with only genuine success resetting them.
  Failed usage refreshes retain the last-good bars and original `observed_at` age
  (`Usage::retain_last_good`, renderer hooks) until the next good read or
  `reauth_required`/`unsupported` (in-memory for Claude/Codex/Antigravity/OpenRouter;
  Muse in `ot.kv`). See [usage throttling](docs/agents/providers-and-accounts.md#claude-usage-throttling-backoff-2026-10-23-445)
  and [retained usage readings](docs/agents/providers-and-accounts.md#retained-usage-readings-2026-10-29).
  [decided: user 2026-10-29, coordinator 2026-10-23; verified: `usage.rs`, `openrouter.rs`, `canvas/accounts.tsx`]

- Fresh Work/Presented openings use attention/unread, scoped last-viewed identity,
  then topmost. Continued readers and explicit links preserve their targets.
  See [opening rules](docs/agents/docket-and-presentations.md#opening-priority-2026-10-23).
  [decided: user 2026-10-23; verified: `canvas/readeropening.ts`, `http/docs.rs`, `domain/docket.rs`]

- Codex sealed reasoning keeps a thought placeholder, not ciphertext; agent
  transcript reads include bounded supplied thinking and sealed markers. Keep
  supplied thinking out of verbose traces, including encoded nested MCP results.
  Keep
  Codex tool chips visible in the ordinary row form. See [thinking history](docs/rust-engine/codex-thinking-history.md).
  [verified: `runtime/codex_thinking.rs`, `tools/orgview.rs`; 2026-10-23]
  New Codex thoughts retain native-pair or observed item-boundary durations;
  missing starts/history stay unknown. [decided: user 2026-10-24; verified: `runtime/codex_thinking/timing.rs`]

- Preserve nonblank streamed text before taking a turn; native-identity receipts
  reconcile late completions in place. Thinking is separate. See [unfinished
  responses](docs/rust-engine/incomplete-responses.md). [verified:
  `runtime/actor.rs`, `runtime/convo.rs`; 2026-10-23]

- DnD targeted status calls change only DnD, require runtime+descendant authority,
  and allow the target to clear any hold itself. Idle targets arm the next turn;
  admission consumes the flag under its agent-row lock after claiming opening mail.
  Clearing triggers native delivery now without a count cap; harness boundaries and
  size budgets remain. See [DnD](docs/skills/orgtree-working/runtime/do-not-disturb/SKILL.md).
  [verified: `domain/dnd.rs`, `tools/mailtools.rs`, `runtime/actor.rs`; 2026-10-22]

- The native window-controls edge fixture bundles the full renderer stylesheet with embedded font assets; preserve its styles and hit-test/mutation assertions. See [native edge probe assets](docs/agents/development-and-verification.md#native-window-controls-edge-probe-assets). [verified: `tools/test-window-controls-edge-native.mjs`; 2026-10-22]
- The seven scratch-note/taskbar/tray/native-tab root tests allocate fresh temporary output leaves without author-specific environment variables. Optional output overrides require the current `ORGTREE_AGENT` scope, canonical containment and no linked ancestors; cleanup rechecks directory identity. See [test output setup](docs/agents/development-and-verification.md#portable-root-test-output). [verified: `tests/helpers/test-output.mjs`; 2026-10-22]

- Desk model eligibility uses the staffing tier's eligible managed accounts as well as its native-login flags. A spent native login cannot hide a tier with another eligible account; the picker prefers native when usable, otherwise submits and discloses an eligible managed ID. Current-model queue cancellation leaves the account alone. [verified: `canvas/deskmodel.tsx`, `desk-model-instant.test.tsx`; 2026-10-22]
- Conditional Gemini tiers (including Neon) retain their last confirmed in-memory catalog
  on inconclusive refresh failures only for the same silently checked principal.
  Metadata changes quarantine cached offers until one bounded identity recheck;
  a different/unknown login clears them. Catalog results carry their own identity;
  successful omission/empty and auth refusals still remove models. A running agy
  writes its old login back over the shared credential (2026-10-27). See
  [conditional Gemini tiers](docs/agents/providers-and-accounts.md#e-f9bfc5ac5f086eb7).
  [verified: `providers/{agy_auth,agy_models,mod}.rs`; 2026-10-22]

- State badges pass card focus/select gestures through. The serving-account badge is a focusable informational span with native title = aria-label; it has no button role or pointer/click handler. Other state markers remain inert, with halt/thaw actions separate on the desk. [decided: user 2026-10-22 09:58Z; verified: `canvas/desk.tsx`, `statebadgefocus.test.tsx`]

- Helper transcript tool inputs use the ordinary credential redactor before
  capture and on retained reads; never publish raw partial JSON. See
  [helper transcripts](docs/rust-engine/helper-transcripts.md).
  [verified: 2026-10-21, `runtime/helper_transcript.rs`, `http/nodes.rs`]

- Transcript mail requires a private successful dispatcher receipt, not a tool
  basename or returned JSON. ID-less MCP completions correlate original own-server
  provenance plus dispatcher arguments/result; display-name unwrapping is not an
  authority check. The canonical read rechecks current project reach and shares
  normal inbox visibility. See [manual mail provenance](docs/rust-engine/manual-mail-provenance.md).
  [verified: `runtime/manual_mail.rs`, `runtime/convo.rs`, `tools/project_inbox.rs`; 2026-10-21]

- Claude completed thinking retains observed monotonic start/stop elapsed seconds
  per native block; the renderer uses row-level legacy timing only for a single
  thought. A transmitted thinking-specific duration takes precedence over
  computed time; never use a whole-turn duration. Missing historical timing stays unknown; never infer it from row
  timestamps. See [Claude thought timing](docs/rust-engine/claude-thinking-time.md).
  [decided: user 2026-10-21 20:48Z; verified: `runtime/claude_thinking.rs`, `actor.rs`, `canvas/desk.tsx`]

- Ready once command/process/usage/slot/fair_queue creation returns its real
  effects and fire actions inline, without a dog row/fire mail/holder wake.
  Slots keep durable leases; inline queue copies are consumed once and ACK
  custody persists without a listener. Pending, silence and event/new-content
  behavior stays unchanged. Usage creation evaluates cached levels once;
  repeating usage dogs first fire now then follow edges, existing dogs do not
  refire on upgrade. [decided: user 2026-10-21 18:05:58Z, 18:13:24Z;
  verified: `runtime/watchdogs/{immediate,usage,usage_eval}.rs`, `domain/{slots,projects}.rs`]

- Card fit measures the resting layout, excluding transient full-name overlays;
  hovering/unhovering a long agent or project name cannot change its face scale.
  Real content changes still refit. The retired chip is last in both header rows.
  [decided: user 2026-10-21 17:35Z–17:37Z; verified: `canvas/{cardface,cardname,cards,projectcard}.tsx`]

- Project identity hover is the name alone when no coloured header fact chips
  render, even on named links and mini cards. Header and hover share
  `canvas/projectheaderfacts.ts`; projects with chips retain the name-class rule.
  Their facts are the exact chip texts in slot/listener/queue order, joined by
  ` · `; multiple listener chips join by `; ` within that category.
  [decided: user 2026-10-21 15:56:49Z, 15:59:29Z and 16:00:17Z;
  verified: `canvas/OrgCanvas.tsx`, `canvas/projectcard.tsx`]

- Windows startup tasks remain enabled for explicit demand launches. “Run on boot” off disables **every boot/logon trigger** on the owned boot engine and credential helper tasks; it never starts any of them. Installer stop temporarily disables tasks and restores prior states if draining fails. Keep the protected `RunOnStartup` preference and one UAC prompt per change. [decided: user 2026-10-10, coordinator 2026-10-21; verified: `tools/boot-engine-task.ps1`, `apps/desktop/main/runonstartup.ts`]

- **The engine always runs in Session 0 (decision 94)**: restarts, updates and crash recovery start it through the S4U boot task, even with Run on boot off; invariants 1-10 are strict. Full entry: [run-on-boot.md](docs/rust-engine/run-on-boot.md#moved-from-agentsmd-2026-11-25).

- CLI reuse, warming and idle rehosting follow turn placement and helper readiness; see [placement and warming](docs/agents/agent-runtime.md#cli-placement-and-warming-2026-10-22).

- **A turn is mid-turn from admission** (`start_turn` claims mail and sets `inflight_at`; published `starting` is "▶ mid-turn"); judge a dead turn from `inflight_at` only with `busy`/`starting`. Full entry: [agent-runtime.md](docs/agents/agent-runtime.md#moved-from-agentsmd-2026-11-25).

- **Retry conflicted writes only through `ops::conflict_retry`** (`conflict_retry_when` for custom conflict tests). Full entry: [engine-and-storage.md](docs/agents/engine-and-storage.md#moved-from-agentsmd-2026-11-25).

- **A Claude Code tool call that seems to hang may never have reached the engine**: check the engine log for `tools.call` first. Full entry: [agent-runtime.md](docs/agents/agent-runtime.md#moved-from-agentsmd-2026-11-25).

- **PostgreSQL never runs as administrator**: start it only via `winproc::spawn_restricted`, never pass the engine's token to `postgres.exe`, create user-process pipes via `winproc::create_user_pipe`. Full entry: [run-on-boot.md](docs/rust-engine/run-on-boot.md#moved-from-agentsmd-2026-11-25).

- **"Elevated" means what Windows and Task Manager say** (`token_rights`); restart notices report the setting and measured rights; tests run un-elevated. Full entry: [run-on-boot.md](docs/rust-engine/run-on-boot.md#moved-from-agentsmd-2026-11-25).

- **The installer's tasks match their operator by SID, never by the COM name**; an elevated script's failure reaches the desktop only through the protected HKLM `LastChangeFailure`, never a user-writable file. Full entry: [run-on-boot.md](docs/rust-engine/run-on-boot.md#moved-from-agentsmd-2026-11-25).

- MQTT/WebSocket watchdog `send` uses the dog's own authorized connection and never queues while disconnected; network `configure` never reconnects or replays hellos. Full entry: [mqtt-watchdogs.md](docs/rust-engine/mqtt-watchdogs.md#moved-from-agentsmd-2026-11-25).

- State belongs to an agent actor or an org feed task; communicate through their channels. No global locks. Keep queues bounded and reads paged/indexed; work must not grow with inactive history. Transactions are short, lock only needed rows and contain no provider calls, file I/O or process control. Read the [engine/storage notes](docs/agents/engine-and-storage.md) and the current source contract before changing a writer or feed. [decided: user, PLAN §2.2]
- Apply `#[logged]` to engine free functions and inherent `impl` blocks, not individual associated functions inside an annotated impl. Use `#[nolog]` for secrets and justified hot helpers. Never serialize secrets or print them through `Debug`; masking field names is not a safety net. Preserve typed refusals and existing authorization checks. [decided: user, DECISIONS 5, 34–36; verified: engine/rs/orgtree-logged/src/lib.rs, engine/rs/orgtree-engine/src/trace.rs]
- Verbose logs may contain sensitive data (app content, private paths, transcripts): that is intended for debugging, not a defect; secrets stay `#[nolog]`. Normal (non-verbose) logs should not carry it. [decided: user 2026-10-28 m7ad336de1604 "fine to leave sensitive info in verbose logs, important for debugging"; [engine notes](docs/agents/engine-and-storage.md)]
- Keep startup identity about the agent itself. Reports, peers, credits, open questions, mail and other live state arrive in the turn envelope. Do not let unrelated tree changes rewrite another agent's cached prefix. Generated instructions must not name tools whose groups are disabled; charters and supplied notes stay verbatim. Provider/account/model/session or prefix changes can alter cache continuity; never promise a cache hit. [Instructions and skills](docs/agents/instructions-and-skills.md). [verified: runtime/identity.rs, domain/tool_groups.rs]
- Desktop loads/actions use HTTP and pushed org/app sockets; agent tools use their harness transport. Keep renderer payloads, scope and lifecycle behavior compatible unless the user signed a change. Reuse shared desk, link, menu, window and state helpers rather than forking controls. Maintain bounded history reads and the owning-window behavior of pins, popouts, focus and geometry. Read the relevant [desktop notes](docs/agents/desktop-and-renderer.md) and [provider notes](docs/agents/providers-and-accounts.md) before editing those paths. [decided: user, DECISIONS 13–14; verified: renderer contract]
- **UX symmetry is the design goal.** Aim for maximal, crystal-like symmetry: shared throughlines, elements, patterns, icons, links, panels, presentation. Reuse the existing pieces, not a variant; reviewers flag UI that breaks it. A user ruling overrides symmetry, but report every conflict with one to the coordinator so the user decides; never pick a side. Every age reads `fmtAge` with `ageTitle` on hover; `ago()` is gone. See [UX symmetry](docs/agents/desktop-and-renderer.md#ux-symmetry-2026-10-29). [decided: user 2026-10-29 12:50Z mb6da9f3ee862, 13:25Z m72500eeca0c0, 19:07Z m1baa42b32cb6]
- **One link, one behaviour.** Every link to the same kind of thing (agent, project, docket item, file, watchdog, document, mail, org, account, ...) uses ONE shared context-menu builder and ONE shared tooltip source on every surface (full text and the name-visible tooltip rule: [tool-writing-and-link-menus](docs/rust-engine/tool-writing-and-link-menus.md#one-link-one-behaviour-full-ruling)). Never hand-build a menu or tooltip for a link; a surface that cannot offer an item says why in source. [decided: user 2026-10-21 06:45Z-06:49:18Z]
- **The live engine feed** keeps I1 parity with `events::authorize`, I2 never exceeds the owner's dog, I3 rising `seq`, I4 127.0.0.1 only; ticket links share `Status · slug` hover text. Full entry: [live-feed.md](docs/rust-engine/live-feed.md#moved-from-agentsmd-2026-11-25).
- **A forward is a copy the engine builds** (`domain/forward.rs`): the window names mail and questions of the user's own mailbox by identity; the body is the agent's text (frame, every forwarded line quoted with `> `, then the note), `extra.forward` the same for the desktop, files copied to the destination's uploads with `forward: <index>`. No agent tool forwards. A hub forward's `meta.forward` is the sender's claim; its author is a salted hash, named only from the address book. [forwarding](docs/agents/mail-and-hub.md#forwarding-a-message-to-another-chat-2026-11-29-480) [decided: user 2026-11-29]
- An org mailbox row's `delivered_to` records who got its copies, written at delivery, never recomputed [decided: user 2026-10-29]; it stays inside the org: no hub payload, receipt, ack or reply quote carries it [decided: user 2026-10-30]. [doc](docs/agents/mail-and-hub.md)
- An org is busy on its hubs while no org-mailbox holder can run (`orginbox::busy`), DND while its org-mailbox mode is dnd; a person's hour is the hub's. One `--busy`/`--dnd` token each; offline > DND > busy. [busy presence](docs/agents/mail-and-hub.md#busy-presence-2026-10-31) [decided: user 2026-10-30 23:03Z-10-31 09:03Z]
- Follow the [Windows machine-traps page](docs/skills/orgtree-working/workspace/machine-traps/SKILL.md) before shell/file edits: preserve UTF-8/CRLF, write escape-heavy scripts as files, do not treat JSON quoting as shell escaping, and verify resolved paths/activity before authorized cleanup. [decided: user/coordinator 2026-10-16]
- Project-owned watchdogs (`owner_kind='project'`) fire its event, never mail it; filter `a.kind='agent'` on owner joins. [decided: user 2026-11-03; doc](docs/rust-engine/project-watchdogs.md)
- Dog `configure`/create lock the parent row (project/owner) first. [doc](docs/rust-engine/watchdog-on-behalf.md)
- Delegated watchdogs (2026-11-04, `owner=`): both setter and owner hold the hands; project-kind dogs may target a project reached by tree or an effective audience, the owner's or (delegated) the setter's, checked once at create and kept in `memo.reach_grant`, usable only through that dog's own claims (`projects::dog_reaches`); fire_actions run as the owner limited to the setter's authority per call at fire time. [decided: user 2026-11-04; doc](docs/rust-engine/watchdog-on-behalf.md)
- Project dogs have three forms (2026-11-04: `memo.project_delivery`, event by default, broadcast to direct agent members, queue as project jobs); only event goes through listeners and `project_fires`. [decided: user 2026-11-04]
- Only `domain/orginbox_jobs.rs` writes `mail.extra.org_inbox`/`outside_job`; a worker's outside reply right comes from its job. [decided: user 2026-11-03; doc](docs/agents/mail-and-hub.md)
- Job route: a job's holder may reply to its sender (user too) and back (`orginbox_jobs::job_route`, rechecked at send). Relay: `fair_queue` requeues P's jobs in Q (`projects/relay.rs`; claim `by_project`; chain<=8). Take back: tool `take_back` = desk op `mail_take_back`. [decided: user mff00b3454f55, m8bb8c9368e2d, m2bc14aa1e045]
- Hub threads (4.9.0): `hub_threads::route_in` routes a thread that has a binder or weak links BEFORE `threaded`/`route_tx` (no holder copy, no failover); only `domain/hub_thread_ops.rs` writes a link; the hub is told a thread's name and nothing else (binder, weak links, `via_thread_weak`, `delivered_to` never ride the wire); a thread and its name grant reach only, never authority. In code it is a `hub_thread`: "thread" in `orginbox_jobs` is reply ownership. [decided: user 2026-12-03 m3bdf028e3871, DECISIONS 110; doc](docs/rust-engine/hub-threads.md)
- Hub feeds (4.14.0, 2026-12-17): feed rights ARE outside-mail rights (`hub_feeds::right_on`, from `orginbox`'s helpers; a post row needs the holder's right, and an agent that loses it is unsubscribed "right lost" at the next check, K37; the org's gates end nothing). Every agent number comes from the org's post store, its coverage and that agent's own marks (`hub_feed_marks`), never the hub account's; the org holds ONE hub subscription (limit 0) per feed while any agent is subscribed. No agent identity or wake choice leaves the org; the writer of each org post lives only in `hub_feed_sent`. Intake writes the store, the outbox and the delivery cursor in one transaction; a known item that can't be parsed is reported and kept out of coverage, never dropped. A post whose answer was lost is sent again under its first hub key (K43). In code it is a `hub_feed`: `feed` and `live_feed` are the pushed record. [decided: user, feeds-design rev 14; verified: `domain/hub_feeds.rs`, `domain/hub_feed_intake.rs`, `net/feeds.rs`] The desktop's eight feed routes (`http/hub_feeds.rs`) are classified like every org mailbox route: denied to viewers in `http/viewer.rs` and in the members' `ORG` in `remote_access/member.rs`; a new feed route must join both. [decided: coordinator 2026-12-18; verified: `http/viewer.rs`, `remote_access/member.rs`] A key added to the poll's ask body (`net.rs` poller, `ask`) must reach the stream's poll frame too: `net/stream.rs` `trip` copies every key of `ask` into the frame's body, and `stream_tests::e6_poll_frame_forwards_feeds_when_present_and_omits_when_absent` holds it (the frame once left `feeds` out, so over the stream a subscribed org never heard a post). [verified: `net/stream.rs`, the real-hub test; 2026-12-18]
- Hub feed pictures (4.14.0, 2026-12-18): a kept feed's row is owed its picture when the head just heard has a `picture_at` and the row keeps no `picture_meta`. A delivered picture change whose revision differs from the kept one, or carries none, clears the kept one in the page's transaction; the kept revision (the org's own set coming back) changes nothing. `hub_feeds::picture_owed` fetches an owed picture through `picture()` (verified, kept, pushed) and never fails its caller: a failure is logged and the row stays owed. It runs wherever the engine has just heard a kept feed's head (`hub_feed_intake::refresh`, `hub_feeds::open`, `hub_feeds::view`); a new place that keeps a head must call it. Nothing else starts it; no migration, the desktop unchanged. [decided: lead 2026-12-18 m3053fa255bb7; verified: `domain/hub_feed_intake.rs`, `domain/hub_feeds.rs`]
- Feed subscriptions that end (4.14.0, 2026-12-18, K54: without a subscription to a feed nothing in it alerts, notifies or wakes, also after an unsubscribe): every ending (`hub_feeds::unsubscribe`, `end_subs` for a lost right or a gone node) deletes in its own transaction what waits through `hub_feed_digests::forget` (the agent's waiting digest of the feed, `ot.mail` kind `feed` pending, and its pending delivery rows; every agent's of the feed when the org leaves with its last agent, a weak link's reply copy included), and runs `forget` once more after commit (`sweep`, through `hub_feeds::after_ending`). A digest that reached a turn and a taken row stay; the posts stay unread. Nothing rechecks a written digest at delivery, so a new way to end a subscription must call `forget` in its transaction and `after_ending` after it. **Lock order for feeds, everywhere: the org row, then subscription rows (only an ending takes those, by ascending id), then delivery rows by ascending id, then digests (`ot.mail`) by ascending id.** `forget` takes the rows of ALL its targets in one statement before any mail; never swap the two (the row delete waits for a digest pass that took the rows, and the mail delete's new snapshot then sees its digest). The digest pass locks all of its agent's pending rows first, reads the right once, digests only what `take_feed` returned, and never ends a subscription itself: the pass and the intake end a lost right's subscriptions after their commit (`hub_feeds::standing_ending`). The intake deletes a page's withdrawn posts' rows together before touching any digest. Retire, dissolve and delete call `hub_feeds::nodes_gone` beside the threads' call (every feed of the gone nodes; effects field `feeds`); `repair_gone` runs once per org at engine start for installs that ran 4.14.0-alpha.1/alpha.2. An org subscription `on` with no live agent subscription (two last subscribers ending at once each see the other live) leaves under its row lock at the start of every drain of the feed and in the start-up repair (`hub_feed_intake::leave_if_unheld`). Two instants stay open by decision (lead m56fe91f19cc8): a row the drain inserts after an ending's delete, digested by a pass that read the subscription before the ending committed, and delivered before the second sweep; and a wake a pass sent just before an ending deleted its digest. [decided: user 2026-12-18 mcc1b3a0fd06b, lead m7e7b96524446, m04e854a00402, m56fe91f19cc8, me31306fc9d89; verified: `domain/hub_feeds.rs`, `domain/hub_feed_digests.rs`, `domain/hub_feed_intake.rs`, `domain/ops.rs`]
- Hub feeds for agents (4.14.0, 2026-12-17): an agent's right is checked BEFORE any feed is looked up, on every `orgtree_feed` action, a feed post through `orgtree_message` and a feed reaction: without one it gets the same refusal whatever it names and no hub is asked (K41); `unsubscribe` needs no right and looks only among its own subscriptions. Posts reach an agent only as digests (`domain/hub_feed_digests.rs`): one waiting digest per agent and feed, extended while it waits and only ever raised from quiet to waking; one that reached a turn is never changed; a withdrawn post leaves only the waiting ones (K42). The writer holds the rows, taking nothing, under Org Do not disturb, a closed mailbox and the kill switch (K44); the switch's release writes them without waking anyone or telling `feed.post.waiting`. The writer opens no second transaction (its closing cursor comes from its own, or it can wait on locks it holds). A tool post leaves the hub key to the engine (K43). [decided: user, feeds-design rev 14 and the lead's K entries; verified: `tools/feed.rs`, `domain/hub_feed_digests.rs`, `domain/hub_feed_events.rs`]
- Feed subscription flags (4.14.0, 2026-12-18, K55/K57, design rev 17; migration 0108): each agent subscription stores `wake`, `wake_on_reference` (default on) and `references_only` (default the org's value when it subscribes); the org's value is `ot.hub_feeds.org_references_only`, set by the user only (`set_org_references_only`; an agent asking for all under it is stored off and clamped, never refused). A post references the org when it names `@net:<the org's address>` outside code (K57's token rule, `hub_feed_intake::reference`; shared cases in `testdata/feed-reference-fixture.json`, which the hub uses too) or replies to a post the org sent whose writer is not a weak link; the org's own post never does. `apply` writes each post row with `ref_mention`/`ref_reply_to`; it wakes when not the org's own and (`wake` or (`wake_on_reference` and a reference)); under an effective `references_only` (own or org) a post that is no reference is written `held` (wake false) and comes with the next row that is not held. Held rows are never due (`pending_*`, index `hub_feed_deliveries_due`); the pass locks only the due rows (`lock_due`) and works on the set it returns. An agent keeps at most `MAX_POSTS` held rows per stretch (K55 point 13; a stretch ends at each pending row that isn't held, so the rows nearest a reference stay whatever follows it): the page's one id-ordered delete in `drop_waiting` trims them, never a reference's row. Weak-link reply rows are never held. Numbers behind a held digest come from the store and the marks (`unread_behind`), never from rows. [decided: user, K55/K57; verified: `domain/hub_feed_intake.rs`, `domain/hub_feed_intake/reference.rs`, `domain/hub_feeds.rs`]
- Feed store coverage (4.14.0-alpha.3, 2026-12-18; ticket feeds-an-agent-s-unread-count-of-a-subscribed-fe): `ot.hub_feed_coverage` says where the store holds every visible post; every unread number (`pages::unread_total`, `unread_below`, `select`) is exact only inside it. Writers: `pages::fill` (hub reads; the only one that makes a range, and `subscribe` runs it down to the bottom also with `limit: 0`, best-effort), `pages::claim` (the delivery in `apply`) and `hub_feed_intake::uncover` (cuts out what could not be read). The claim only raises the top of an existing range, never makes or lowers one: the range that holds the page's lowest post or ends right under it; else the one that holds the head found before the page, when that head is at least the org subscription's start. Coverage covers only posts stored in the hub's form (a read's or delivery's page): the send never claims, its receipt copy lacks files, `body_bytes` and reactions. The head is NOT the highest stored seq (`send`, `open` and `remember` raise it without a delivery). Sound because the hub numbers and logs a feed's posts strictly in commit order (a send holds the feed's row lock from `seq = head + 1` to commit, hub `hub/src/api/feeds/send.rs`; only `send` records a `post` slot, `remove` records it again as `removed`), and a delivery page is a contiguous piece of that log in seq order (`live_page`, `rebuild_page` in `hub/src/api/feeds/delivery.rs`; K5). An unreadable item's known seq raises the head and is cut out after the claim; a page with a seq-less one claims nothing and `uncover` drops every range. Unknown, never wrong, until the next read: a feed no read has covered up to its head (every alpha.2 subscription at the upgrade), the post right above the covered top withdrawn before its page while something else raised the head, after an unreadable item, after a new `scope_gen` (Refresh). Every writer (`fill`, `apply`) reads and writes the coverage under the feed row's lock, taken before any post row; `covered`, `select` and `unread_total` read it without. [decided: lead/coordinator 2026-12-18; verified: `domain/hub_feeds/pages.rs`, `domain/hub_feed_intake.rs`, `domain/hub_feeds.rs`]

- **"Org inbox" is now "org mailbox"** in visible text and docs; internal ids keep the old name. [decided: user 2026-11-07 mb0175e053ee5; DECISIONS 97]
- **Choosing an agent, a project or a contact from a list uses `PickField`** (`canvas/pickfield.tsx`; what it lists is `canvas/pick.ts`): the @ list's panel and rows, the ten most relevant, typing narrows. No new `<select>` or `datalist` of agents. [decided: user 2026-12-04]
- **Mail hub feeds (4.14.0): the desktop only shows them.** `@feed:<hub>/<slug>` names a hub by an id prefix (K18); every surface drawing a feed chip subscribes to `canvas/feedrefs.ts`; a subscription chip opens the Feeds tab, a mention Hubchat (K32). Full entry: [desktop-and-renderer.md](docs/agents/desktop-and-renderer.md#mail-hub-feeds-on-the-desktop-2026-12-17-4140). [decided: user, feeds design; lead 2026-12-17]
- **Feeds that follow their newest item use ONE module** (`renderer/src/lib/followbottom.ts`, the same bytes as Hubchat's, pinned in `tests/followbottom.test.ts`, including keyboard resize and touch release since 2026-12-13; the live shell and thinking boxes in a desk row are feeds too, `lib/livetail.tsx`): only it writes such a scroller's scrollTop (`useSurfaceFeed`; `feed.open/changed/follow/reveal/step`), no row is dropped above a reader, and a test gives jsdom a browser's scrollTop, the reader's wheel and (for what a reader keeps) the rows' boxes. The desk transcript is one of them since 2026-12-09 (`desk.tsx` `revealTarget`, rows `data-follow-row` in `.msgs-rows`), and `convo.ts` trims a transcript only while every desk on the agent follows (`setFollowing` per viewer). Anything that puts a feed's nodes under another parent (a pop-out, a pin) asks the feed for its place first (`FEED_SAVE`/`FEED_RESTORE`): a browser drops a moved node's scroll position. jsdom shows neither that nor the engine's rounding of the end: a new feed or a new kind of move gets a walk in the mounted proof (`renderer/tests/follow-proof.mjs`, real Chromium with a real wheel and finger, red at `8dd5cc8`). [user 2026-12-08 mf364dac5fa5f] See [feeds](docs/agents/desktop-and-renderer.md#feeds-that-follow-their-newest-item-2026-12-09).
- **Folder pickers use the OS native dialog on local desktop windows**; remote-engine orgs and browser surfaces keep the `/api/fs` picker. Full entry: [desktop-and-renderer.md](docs/agents/desktop-and-renderer.md#moved-from-agentsmd-2026-11-25).
- **Remote window: scratch-folder entries open the Files panel**; its `/scratch-files` routes stay inside the folder and refuse links. A window may meet an older engine: ask the connection's `version` before using a new route; an engine without a UI folder answered an unknown `/api/` path with plain "no UI bundle configured", not "no route", until 4.6.0. See [remote-org](docs/rust-engine/remote-org.md#what-depends-on-the-computer). [decided: user 2026-11-14 mda676963aed1; verified: `http/mod.rs` `ui`]

## Find the detailed rule

Read the topic relevant to your change, then its linked source/contract. The preserved records include superseded states and old evidence limits; their dates, explicit replacements, current source and signed decisions determine applicability. Moving a record does not make it a new ruling.

| Topic | Read before changing |
| --- | --- |
| [Engine and storage](docs/agents/engine-and-storage.md) | Actors, bounded reads, transactions, migrations, logging and data contracts. |
| [Agent runtime](docs/agents/agent-runtime.md) | Turns, context, compaction, warm processes, sessions, interrupts and transcript recovery. |
| [Providers and accounts](docs/agents/providers-and-accounts.md) | Harnesses, model/effort offers, account binding, credentials, usage and inference routes. |
| [Instructions and skills](docs/agents/instructions-and-skills.md) | Identity prefixes, tool cards, notes, globals, shared skills and glossary delivery. |
| [Organization tree and tools](docs/agents/org-tree-and-tools.md) | Scope, authority, topology, credits, hiring, lifecycle and typed tool contracts. |
| [Projects and concurrency](docs/agents/projects-and-concurrency.md) | Project folders, policy, slots, listeners, watchdogs, queues and coordination. |
| [Mail and hub](docs/agents/mail-and-hub.md) | Delivery, mentions, inboxes, outside authority, files, Hubchat and hub transport. |
| [Docket and presentations](docs/agents/docket-and-presentations.md) | Work records, questions, documents, attachments, viewers and attention. |
| [Desktop and renderer](docs/agents/desktop-and-renderer.md) | Canvas, desks, links, menus, windows, geometry, rendering and visual behavior. |
| [Startup and release](docs/agents/startup-and-release.md) | Boot, shutdown, placement, installers, native integration, updates and release evidence. |
| [Development and verification](docs/agents/development-and-verification.md) | Worktrees, build/resource rules, tests, evidence, platform traps and maintenance. |
| [Legacy and superseded records](docs/agents/legacy-and-superseded.md) | 3.x implementation/procedures, stopped work, historical states and earlier guidance. |

The [built-in glossary](docs/skills/orgtree-working/SKILL.md) covers agent tools and working rules; [the app reference](docs/skills/orgtree-app/SKILL.md) covers screens/settings; [workflows](docs/skills/orgtree-workflows/SKILL.md) covers suggested team patterns. Use the current tool schema and read the named page before first acting in its area. Keep screen/settings inventories and `tree.json` current in the same landing. Keep shared findings in the narrowest scratch whose readers need them ([hierarchical shared memory](docs/skills/orgtree-working/workspace/shared-folders/SKILL.md)).

## Keep this file current

- **Put detailed facts in their topic document in the same landing as the change.** Date them in UTC, keep the existing `[decided: …]` / `[verified: …]` attribution and source links, and state what changed or was superseded. New signed Rust decisions go in [DECISIONS](docs/rust-engine/DECISIONS.md). Add a root line only when it is essential before any work starts. Do not prepend per-feature or per-landing logs here. [decided: user 2026-10-20, repository instruction reduction]
- Consolidate repeated current guidance in the relevant topic; keep superseded details in the [history reference](docs/agents/legacy-and-superseded.md). The earlier entries have preservation markers: if moving one, update its destination in [coverage.json](docs/agents/coverage.json); if superseding one, retain its original record in history and write the replacement with its date/source. Do not silently rewrite or remove an attributed record.
- Keep this guide **well below 60,000 bytes**. It is loaded into agent sessions. Topic docs are read on demand. Keep `main` public-safe: no credentials, secrets, email addresses, personal names/paths or live data; use generic examples. Do not add a root `CLAUDE.md`. [decided: user 2026-10-05, 2026-10-20]
- Check docs-only changes with `node docs/agents/check-coverage.mjs --self-test` and `git diff --check`: it proves the original entries and tags stay reachable and checks the root budget and links. Follow its [procedure](docs/agents/README.md#preservation-check) before handing in an exact SHA.

## Older section links

Compatibility links to the original section records:

<a id="orgtree-400-rust-engine-read-this-first"></a>[orgtree-400-rust-engine-read-this-first](docs/agents/development-and-verification.md#e-f76fd81794788f25)<br>
<a id="what-orgtree-is-and-where-it-stands"></a>[what-orgtree-is-and-where-it-stands](docs/agents/legacy-and-superseded.md#e-208587af261f95e0)<br>
<a id="architecture"></a>[architecture](docs/agents/legacy-and-superseded.md#e-a7e56472b11bd3c8)<br>
<a id="processes-and-the-desktopengine-boundary"></a>[processes-and-the-desktopengine-boundary](docs/agents/legacy-and-superseded.md#e-c56984b7084f1ccc)<br>
<a id="storage"></a>[storage](docs/agents/legacy-and-superseded.md#e-569b3623b1f9d2fd)<br>
<a id="turns-jobs-and-the-feed-built-today-vs-320"></a>[turns-jobs-and-the-feed-built-today-vs-320](docs/agents/legacy-and-superseded.md#e-1eb7e758aa691fb2)<br>
<a id="code-map"></a>[code-map](docs/agents/legacy-and-superseded.md#e-99bfbdbace3575da)<br>
<a id="design-rules-and-invariants"></a>[design-rules-and-invariants](docs/agents/legacy-and-superseded.md#e-0507d142fa252ea1)<br>
<a id="data-model-320"></a>[data-model-320](docs/agents/legacy-and-superseded.md#e-76435f20db8b6fff)<br>
<a id="transactions-and-locks"></a>[transactions-and-locks](docs/agents/legacy-and-superseded.md#e-6b8ad861528d902e)<br>
<a id="history-must-cost-nothing"></a>[history-must-cost-nothing](docs/agents/legacy-and-superseded.md#e-15606c8a09b30a5f)<br>
<a id="background-work-the-feed-and-turns"></a>[background-work-the-feed-and-turns](docs/agents/legacy-and-superseded.md#e-060e49d7c8167ba6)<br>
<a id="processes-privileges-and-startup"></a>[processes-privileges-and-startup](docs/agents/legacy-and-superseded.md#e-f238eaa6f9df1847)<br>
<a id="desktop-and-renderer"></a>[desktop-and-renderer](docs/agents/legacy-and-superseded.md#e-efef587deabb5245)<br>
<a id="product-rulings"></a>[product-rulings](docs/agents/legacy-and-superseded.md#e-e10014dd52fcebe9)<br>
<a id="org-agents-and-topology"></a>[org-agents-and-topology](docs/agents/legacy-and-superseded.md#e-3f4a1233215d38db)<br>
<a id="turns-mail-and-notices"></a>[turns-mail-and-notices](docs/agents/legacy-and-superseded.md#e-2e8c3efa8f0b52f7)<br>
<a id="docket-questions-and-attention"></a>[docket-questions-and-attention](docs/agents/legacy-and-superseded.md#e-85049c25eb1366bf)<br>
<a id="providers-accounts-and-usage"></a>[providers-accounts-and-usage](docs/agents/legacy-and-superseded.md#e-9914c59ebc94e1f5)<br>
<a id="desktop-ui"></a>[desktop-ui](docs/agents/legacy-and-superseded.md#e-3898c44fbc17f6fb)<br>
<a id="installer-updates-and-data"></a>[installer-updates-and-data](docs/agents/legacy-and-superseded.md#e-7ccf4b6a79900f27)<br>
<a id="development-workflow"></a>[development-workflow](docs/agents/legacy-and-superseded.md#e-633ee0e230c60afb)<br>
<a id="branches-and-worktrees"></a>[branches-and-worktrees](docs/agents/legacy-and-superseded.md#e-169809c0b4e4aaf5)<br>
<a id="tests"></a>[tests](docs/agents/legacy-and-superseded.md#e-c38f86e06d76d7c3)<br>
<a id="reviews-and-landing"></a>[reviews-and-landing](docs/agents/legacy-and-superseded.md#e-9a8992eb8974885d)<br>
<a id="evidence-and-reporting"></a>[evidence-and-reporting](docs/agents/legacy-and-superseded.md#e-4fdd08ec9b1019e1)<br>
<a id="releases-builds-and-updates"></a>[releases-builds-and-updates](docs/agents/legacy-and-superseded.md#e-09f5223553b01ead)<br>
<a id="machine-traps"></a>[machine-traps](docs/agents/development-and-verification.md#e-802759bf35d36260)<br>
<a id="gotchas-in-orgtrees-own-agent-tools"></a>[gotchas-in-orgtrees-own-agent-tools](docs/agents/legacy-and-superseded.md#e-02a966787cf8cf65)<br>
<a id="removed-and-dead-ideas"></a>[removed-and-dead-ideas](docs/agents/legacy-and-superseded.md#e-962161abcd765385)<br>
<a id="where-the-detail-lives"></a>[where-the-detail-lives](docs/agents/legacy-and-superseded.md#e-8d3b3b0a9bb77e9d)<br>
<a id="mcp-imports-from-installed-harnesses-2026-10-15"></a>[mcp-imports-from-installed-harnesses-2026-10-15](docs/agents/instructions-and-skills.md#e-696c902e76e39caa)<br>
<a id="shared-skills-and-installed-plugin-imports-2026-10-15"></a>[shared-skills-and-installed-plugin-imports-2026-10-15](docs/agents/instructions-and-skills.md#e-87e9373ea83fb86f)

- Organization templates retain nested-v1 files with no node/depth ceiling and a 16 MiB file bound. Raw tree indexing, flat ownership and iterative export/plan avoid recursive Clone/Drop. Save reads all live nodes by keyset paging and keeps project queue/event policy, per-agent speed and explicit OpenRouter pins. See [template-portability.md](docs/rust-engine/template-portability.md). [decided: user 2026-10-22; verified: `domain/template_wire.rs`, `domain/templates.rs`, `http/templates.rs`]

- Reply selections use exact canonical source-part digests and Unicode-scalar ranges; the server derives immutable excerpt/context snapshots and preserves ordinary recipient/attention checks. Never anchor by a quote substring or expose hidden/sealed text. See [selection replies](docs/rust-engine/selection-replies.md). [verified: `engine/rs/orgtree-engine/src/domain/reply_sources.rs`, `apps/desktop/renderer/src/canvas/selectionmap.ts`; 2026-10-23]

- The engine's poller prefers the mail hub stream (`GET /api/stream`) when `/healthz` lists `stream`, else the HTTP long poll; same 401, delivery and ack handling, native `X-Org-Auth` only (never logged: `Carrier::poll` is `#[nolog]`), fallback with a 1/5/15/60 min retry schedule. See [hub stream](docs/rust-engine/hub-stream.md). [decided: user 2026-11-03 experiment pipeline, spec-hub-websocket.md sections 9 and 14; verified: `net/stream.rs`, `net/stream_tests.rs`]
