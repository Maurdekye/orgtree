# Operating and troubleshooting

[Documentation](../README.md#documentation) · [Previous: Projects, queues and automation](projects-and-watchdogs.md) · [Supplement: Development](development.md)

Start with the visible state and its error, then choose the matching recovery action. A renderer window, background engine, harness process and remote provider are different components. Restarting the whole application is not the first remedy for every waiting agent.

## Find out what is running

Check **App settings > About** for desktop version and engine identity. The engine row can include its commit and start time. Unknown information stays unknown; a version being present does not prove a particular task succeeded. The footer and tray expose connection/startup errors.

| Symptom | First checks |
| --- | --- |
| No hire choices | Installed harness, sign-in, provider/account Active, org allowlist, model entitlement and credits. See [Providers](providers-and-tools.md). |
| Waiting for a turn slot | App-wide concurrency, current running turns and any model-server limit. Waiting is not a provider freeze. |
| Halted or organization stopped | The individual Halt and organization STOP ALL latch are independent. Clear the intended hold explicitly. |
| Frozen | Read its actual usage, authentication, balance, connection or account-exclusion cause. |
| Tool or folder refused | Effective scope and harness permissions; changing model alone adds no access. |
| Project job never handled | Mail-queue listener state and delivery mode. Event listeners do not receive mailbox jobs. |
| Outside mail pending | Connections, Normal/DND/Closed inbox mode, route/holder availability and attachment custody. Org DND also holds your own Hubchat mail. |
| Turn could not start | The agent and its superior get one "the turn could not start" notice per run of failures; its mail waits and nothing retries by itself. Check the harness install and sign-in, then wake it deliberately (write to it, answer its question or thaw it). If it fails again after that wake, you get a new notice. |
| Antigravity turn silent on a tool call | On Antigravity, a file or Orgtree tool call that never returns is stopped after 5 minutes; the agent gets one automatic retry per turn and the notice names the stuck tool. Commands the agent runs keep their own time limit. |
| Codex agent rate-limited | When OpenAI answers 429 while the account's usage is not used up, the agent waits (the provider's suggested wait, otherwise up to 5 minutes) and retries up to 5 times; its status says when. Only a real usage limit freezes it until the window resets. |
| Large conversation | Measured context, native/cheap compaction and any recorded overflow error. |

Inspect current files/records before repeating a mutation after a timeout or lost response. It may have applied even though the acknowledgment did not arrive.

## GitHub CLI from a Session 0 agent

Orgtree asks its signed-in desktop or helper for credentials when an isolated agent runs a GitHub CLI network command. The lookup is bounded at 20 seconds, with 25 seconds for the pipe and 30 seconds for the full request. A `gh-timeout` means that lookup did not finish; it does not establish that you are logged out. GitHub CLI then tries its native sign-in. `gh --version` and help run locally without asking for credentials. Explicit token settings keep precedence, and this adds no credential caching. Include the elapsed time and fixed error code when reporting a problem; never send a token or secret-bearing output.

## Automatic checkups and reminders

Automatic checkups and docket reminders scan agents and unfinished work in
bounded pages, continuing through large organizations over later sweep ticks.
Working-only checkups skip docket preparation; unrelated retired agents do not
delay them. Docket reminder routing reads only the identities and ancestry
needed by the current active work page.
A page does not cap the agents or tickets that can receive reminders. A docket
reminder still displays at most 20 tickets and the omitted count. The optional
all-blocked reminder checks the entire unfinished, unarchived, non-backlogged
work set; a later unblocked ticket (a deploy-ready one included) prevents that fallback. These reminders are
eligibility-based nudges, rather than exact wall-clock alarms.

## Stop work at the intended scope

**Stop** interrupts a turn. **Halt** keeps an agent stopped until Unhalt. Neither reverses external effects, and neither retires the seat. For an emergency organization-wide stop, open the guard and press **STOP ALL**, or use Shift+F10. F10 only opens the guard; it does not halt or release an already halted org.

STOP ALL sets an organization admission latch, requests interruption of busy turns and pauses armed watchdogs. **HALTED — RELEASE** clears that org latch. It does not clear individual agent halts, resume paused watchdogs or give everyone a new task. Inspect those separately before resuming the intended work.

If an interrupt was queued at a tool/completion boundary, acceptance is not proof the turn already stopped. Boundaries differ by harness, and some asynchronous notifications can cut off the beginning of the next step. Check the settled state. A halt or restart can also stop background work tied to that process.

Unfinished reply text received before a turn stops remains visible in Chat and
saved history as an **incomplete response**. Interrupted or killed turns also
show **interrupted**. The text stays separate from thinking. Where supported, a
later completion matching the saved message identity and text prefix replaces
the partial response and removes the marker; without that matching completion,
the marker remains. This does not recover text the harness never emitted or
confirm whether an interrupted tool finished its external action.

## Updates and background operation

If Orgtree itself cannot start (the desktop, not just the background engine), it writes one `startup-failed` line with the message to `diagnostics/desktop-engine-exits.jsonl` in the data folder, then shows the error. The tray icon's tooltip reads "Orgtree could not start - right-click for the error", and the first row of its menu, "Orgtree could not start: show the error", shows the message again, so a failed start that happened behind other windows or in Session 0 is not silent.

If the engine fails to start right after an update that copied the database beforehand, the startup error dialog also offers **Go back to Orgtree \<version\>…** beside **OK**. Choosing it prepares the pre-update copy without touching the live database yet, explains the effect (including if the built-in mail hub will stay off in a version older than 4.20.0), and after you confirm **Go back and quit**, puts the earlier database back (keeping the newer one set aside for 30 days; only the newest replaced database is kept), opens that version's release page so you can reinstall it before opening Orgtree again, and quits. If going back fails, Orgtree reports that the database was not changed with the reason—do not install the earlier version yet.

If an update that changes the database could not save a pre-update copy (for example, not enough free disk space), the update still proceeds and Orgtree shows a one-time notice banner in your local window explaining why and offering **Open Backups** (opens **App settings > Backups**, where you can run a backup now) and **Dismiss**; see [Backups](settings-and-usage.md#backups).

Orgtree keeps the program launches it needs for status checks, credential helpers and similar queries in a separate background worker, and saves settings in the background, so a slow antivirus scan or disk cannot freeze its windows (typing and scrolling stay responsive).

On every launch Orgtree prepares the graphics card's shaders before you first switch desks: 15 seconds after launch, once you have been idle for 5 seconds (or 30 seconds later at the latest, even if you are busy), it draws a sample canvas in a window that is never shown, then closes it. Set `ORGTREE_SHADER_WARMUP=0` to turn it off.

Right-click Orgtree's **system-tray icon** to check for updates, see download progress and choose **Update now** when the download is ready. The update can be completed from that menu. If an update fails or is cancelled partway, Setup puts Orgtree's startup tasks back as they were and records the failure in `orgtree-installer.log` (beside Setup, or in `%TEMP%`); it does not restore files it already replaced, so run Setup again to finish the installation, and keep that log if the repair fails (see [Getting started](getting-started.md)).

**Automatic updates** are on by default where the installation supports unattended updates. Turn them off in the tray menu or **App settings > Runtime** to stop background checks and idle installation. Manual update controls remain available. A download already in progress may finish; an installation already started completes.

The tray also provides organization navigation and controls for startup and **Exit on close**. With Exit on close disabled, closing the last window keeps the desktop available in the background; open it again from the tray. With it enabled, the desktop exits when its last visible window closes. On an all-users Windows installation, the separate background engine is not stopped by closing or quitting the desktop.

On an all-users Windows installation, **Run on boot** starts the background engine in Windows Session 0. A sign-in helper runs agent turns in your signed-in session when available; at sign-out, interrupted work resumes in Session 0. On per-user installations, the startup control is **Run on sign-in**. Turning automatic startup off prevents future automatic starts; it does not stop an engine already running or prevent an explicit start or recovery. See the [desktop runtime reference](skills/orgtree-app/app-settings/app-runtime-desktop/SKILL.md).

To switch an existing per-user Windows installation to all users, run Setup and choose **Advanced setup** → **Anyone who uses this computer (all users)**. After elevation, Setup gracefully closes and removes the invoking user's per-user copy and shortcuts while preserving your app data (`%APPDATA%\Orgtree v2`), updates the invoking user's login entry for the new all-users copy, and stops before installing all-users files if cleanup fails or is cancelled. If a different administrator account approves the Windows permission prompt, Setup leaves that administrator's own per-user installation and shortcuts untouched. See [switching a per-user Windows installation to all users](skills/orgtree-app/app-settings/app-runtime-desktop/SKILL.md#switching-a-per-user-windows-installation-to-all-users) in the desktop runtime reference and the [Windows release guide](windows-release.md#switching-a-per-user-installation-to-all-users).

On macOS and Linux, a test build (an alpha, a release candidate or another prerelease version) run beside your installed Orgtree never rewrites the installed version's startup registration. It uses the background engine that is already running, or starts its own, so trying a test build does not change how your installed Orgtree starts.

### See what changed in an update

The **Changelog** lists every published release, newest first, with its release date and time and what changed in it: the same text as the release on GitHub, built into the app so it works offline. The versions are a narrow list down the left, each in bold with its release date and time below it. Open it from the Orgtree menu with **Changelog…**, below **Usage history…**. The newest version is selected whenever it opens; select an older one to read it. In an organization window you can pin it or pop it out like other panels.

Major releases (X.0.0) stand out most, with the largest, heaviest version text and a strong theme-colored edge. Minor releases (x.Y.0) have medium emphasis, and patch releases (x.y.Z) retain the compact bold text. This treatment is provisional for feedback. Pre-release suffixes and build metadata provisionally follow the base version: 5.0.0-rc.1 uses major styling, 4.5.0-alpha.2 uses minor styling, and 4.4.5-beta.1 uses patch styling.

The first time Orgtree starts after an update that brings a newer published release, the Changelog opens by itself on that release. A fresh install never opens it, and neither does an update between test builds that brings no newly published release. To stop it opening, clear **Show this every time** in the Changelog's header, or turn off **App settings > Display > Startup > Open changelog after updates**: they are the same setting. Each listed release's date and time is when it was published on GitHub. A release's own build is made before publication, so until a later build includes its published entry, its own row uses the time of the commit it was built from. A local test build that is not a published release lists only the releases published before it.

<a id="account-fallback"></a>

## Recover a frozen agent

Read the freeze badge's reason, deadline and provenance. A quota limit, rejected login, exhausted balance and unavailable connection need different remedies. Old percentages after a reset can be unknown rather than fresh capacity.

For a usage deadline, **Organization settings > Autonomy > auto-resume** permits recovery one minute after the reported reset. It is on by default unless saved defaults/policy differ. A qualifying non-Muse quota refusal without a parseable future reset can use a one-hour fallback retry schedule; that is not a provider-confirmed reset or proof of fresh capacity. Muse keeps its typed quota reset authoritative. Turning auto-resume off keeps the hold; turning it back on is rechecked without an engine restart. Authentication/balance failures do not become quota resets simply because a timestamp exists.

Reset evidence can include a duration, a timestamp or a clock in the CLI host's local zone. Unknown named zones are not guessed. Applicable fresh same-account usage evidence can extend a hold; stale or unrelated readings cannot manufacture recovery. Read the recorded deadline and reason rather than assuming all similar errors use one timer.

**Resume frozen agents now** or a desk's thaw action explicitly clears the hold for retry. Agents do the same with `orgtree_thaw`; the old name `orgtree_unstick` still works as a hidden alias, so saved watchdog actions that name it keep running. It creates no provider allowance and leaves other holds, such as Halt, in place. A provider can refuse again. **Continue on…**, where offered, selects an eligible same-provider account and releases the freeze together. On a usage-limit frozen live agent, choosing an eligible same-provider account in **Settings > Model > Account** and clicking **Save** takes that same continuation path—checking continuation gates, releasing the freeze, resuming held work and starting a new prompt-cache namespace (see [Managing agents](managing-agents.md#change-model-effort-or-account) and the [account settings reference](skills/orgtree-app/agent-settings/agent-account-tab/SKILL.md#account)). For other freeze types (authentication, balance and untrusted-account freezes), a plain account settings edit is not the same recovery action and keeps its ordinary rebind behavior.

Clearing an account's recorded capacity mark is different again: it resumes nobody. Repair actual sign-in/billing problems at the provider, then use the appropriate retry. Avoid repeated clearing of a still-exhausted lane. Automatic account fallback and paid-key opt-ins are covered in [Providers, models and tools](providers-and-tools.md#automatic-fallback-and-metered-keys).

## Recover context without assuming everything was remembered

The context wheel measures conversation occupancy where the harness supplies it. A saved number is not a provider bill or quota reading. **Normal compact** is available for supported Claude/Muse routes; **Cheap compact** starts a new session with a bounded handoff summary. Unsupported, busy and unmeasured cases can be skipped with reasons.

The ordinary compaction threshold, known-cold fresh-start policy and measured-size/overflow recovery are separate paths. Disabling the known-cold policy does not disable all fresh-session recovery. A summary can omit detail, so keep requirements, next steps and exact evidence in docket items and working notes. Native Claude/Codex context overflow has a bounded fresh-session retry; it is not an unlimited retry loop for every model refusal.

After an engine stop or Windows sign-out interrupts work, an affected agent can receive a waking recovery message. Ask it to inspect its notes, mail, docket and actual files before repeating commands. Retained transcript text, a resumed provider session and a provider cache hit are separate evidence.

## Windows sessions and administrator rights

These controls apply on Windows only and are hidden on macOS and Linux (a non-Windows desktop viewing a remote Windows engine still shows **Desktop session** for that engine).

The all-users engine stays in **Session 0**, including restarts and updates. While signed in, its helper runs eligible agent CLIs in your signed-in session. Agents move between sessions at turn boundaries. Session 0 has no interactive desktop; screen/app automation and interactive sign-ins cannot work there as if a person were present.

An agent's Scope settings can prefer the signed-in, console, remote or Session 0 route for later turns (**Desktop session**, shown only when the serving engine runs on Windows). The Session 0 badge reports actual placement and can explain why the fallback happened; a saved preference alone is not proof of where the current process runs. After restart, turns can wait for the sign-in helper before falling back. Process warm-up and manual starts wait the same bounded time. With warming on, idle agent processes waiting in Session 0 move to your signed-in session when you sign in, up to three at a time, respecting each agent's session choice and any background work.

For Muse normal-write agents, actual CLI placement also changes sandbox enforcement: in Session 0 the OS sandbox is disabled, so native operations can exceed folder grants without an approval callback. A normal-write CLI hosted in the signed-in session keeps it. See [Managing agents](managing-agents.md#give-the-agent-the-right-access) for the permission choices and the separate read-only/Unrestricted policies.

**Run as admin**, in Runtime or the tray on Windows (hidden on macOS and Linux), changes both the engine and helper together. It is off by default, requires the warning/Windows permission flow and applies by restarting them, interrupting turns. With it on, their agents have full administrator rights on later starts without further prompts. Choose it only for work requiring those rights. Declining or failing the change leaves the saved choice unchanged and reports the reason. There is no separate one-off elevation button. The bundled PostgreSQL database still runs without administrator rights.

## Restart only when needed

**Stop engine** (in the tray after Restart engine, and in **App settings > Runtime > Engine**) stops the engine on purpose, so you can copy your data folder while nothing is writing to it, for example before an update. It asks first: every agent stops until you start the engine again. While it is stopped, every Orgtree window shows that the engine is stopped and offers **Start engine**, and nothing starts the engine again on its own. **Start engine** reopens Orgtree, which starts the engine and brings your windows back; reopening Orgtree yourself, or restarting the computer with Run on boot on, starts it too. Agents cannot use Stop engine.

The tray's **Restart engine / Start engine** is the explicit engine recovery control. On an all-users install it uses the boot task even with Run on boot turned off. A task-read failure starts no substitute engine; read the reported reason. A busy restart/update refuses a competing restart, and a click is not a readiness receipt.

Restarting stops active turns and can end dependent jobs. After reconnecting, inspect whether the requested operation already happened. The desktop can show a backend-restart notice with Reload now or a deferral for unsaved work. Other windows can reload automatically. Preserve unfinished edits before choosing Reload.

A renderer exception can show **Orgtree hit a problem and had to stop**, its error and Reload. Reload retries the UI and can discard drafts. It is different from resuming a usage-frozen agent. The local crash-report attempt is not proof a report was delivered successfully.

## Read history and collect diagnostics

**Organization settings > History** is a read-only retained-record browser. Select a collection and, where required, a live/archived agent. It includes transcript, agent/user/org mail, notices, documents, events, errors, watchdogs and turn usage. Older/Newer page through retained data; Refresh returns to the newest page. Opening a record does not replay it or undo an operation. The separate undo history reverses supported actions.

The agent History tab contains retained events; Chat contains its conversation. A failed history load is not evidence that no action occurred. The organization mail collection is unavailable while the outside mailbox is disabled, without deleting its retained mail.

**Developer > Open logs folder** opens local logs without sending them anywhere. Engine logs roll over to gzipped archives daily or at 256 MiB; to keep disk use bounded, Orgtree automatically prunes non-active engine logs and rotations at startup, after each rollover and daily when they are older than 14 days, then deletes the oldest remaining ones to stay at or under 5 GiB (never deleting or counting the active log, `codex-kills.log*` or unrelated files). **Verbose engine logging** adds diagnostic detail and volume under the logging/redaction policy; it saves immediately unless a process environment override fixes it. Packaged builds default to normal logging. Review logs before sharing, especially paths, identifiers and third-party output.

Normal logs keep each request's route and parameter names but replace the values with `****`, so a panel playing a file does not write its path into the log; **Verbose engine logging** keeps full query values and adds engine-method entry/return and request-header detail under the logging/redaction policy (while still keeping `convo::clip` thinking, assistant text and tool outputs—along with secrets and excluded chat/inbox HTTP bodies—out of verbose logs), so turn it off again and review logs before sharing. Engine diagnostics also record captured HTML presentation bundles, asset collections and raw byte buffers as file counts and byte sizes rather than serialized asset contents.

For intermittent freezes, the desktop records every freeze of the window or app of about half a second or more to `diagnostics/ui-stalls.jsonl` in the data folder: timings and counts, never message text. When a window stalls waiting on the graphics card, it also keeps one short, filtered graphics trace in `diagnostics/stall-traces` (no page text or addresses; set `ORGTREE_STALLTRACE=0` to turn it off). Attach these when reporting a freeze.

The **engine debug view** displays measured memory, socket backlog and docket traffic; its numbers alone do not diagnose a leak. The separate `/debug/freezes` view reads bounded browser-stall observations, with refresh/copy/clear controls. A UI frame gap is different from an agent usage freeze.

The quiet area below Developer controls reveals optional **EPIC mode**. While enabled, observed thinking, writing, tools, waiting and compaction add activity heat and action sounds (no continuous drone); this does not measure useful progress. The tray's **Mute EPIC sounds** appears while enabled, saves across restarts and applies to all windows/popouts. Muting leaves visuals and activity detection running; unmuting follows current activity without replaying missed sounds. Disabling EPIC stops its audiovisual effect.

When [reporting a bug](https://github.com/Maurdekye/orgtree/issues), include app/engine identity, operating system and version, reproducible steps, actual error and relevant redacted evidence. Say what was observed versus what you inferred. Do not publish keys, verification codes, private correspondence or personal paths.

## Data and privacy

In the desktop installation, the engine runs locally, and organization data and retained history are stored on your machine in its bundled database. The database listens on the local loopback interface. A standard Windows installation keeps Orgtree's data under **`%APPDATA%\Orgtree v2\data`** unless you move it in **App settings > Runtime > Data location** (which checks free space, permissions and unreadable entries up front — offering **Move without them** or **Cancel** when unreadable entries exist — records the chosen path in `%APPDATA%\Orgtree v2\data-location.json` and the move steps in `%APPDATA%\Orgtree v2\data-location-move.log` via **Open move log**, stops the engine and waits for the sign-in helper and other background processes to stop writing, lists any file another program is still writing (**Continue anyway** or **Cancel**), copies every readable file once into an owner-restricted folder (leaving top-level [temp folders](settings-and-usage.md#temp-folders) behind in the old folder), checking as it goes that each copy holds every byte read (there is no second pass after the copy, so a file another program is still writing is copied as it was when read), while leaving any skipped unreadable entries in the old folder and reporting them after restart, updates stored scratch and managed-profile paths on first start, and keeps the previous folder untouched unless you opt to delete readable contents on clean start or use **Delete previous folder**, which retains any unreadable entries and their parent folders; see [Settings and usage](settings-and-usage.md#data-location)). If a configured custom drive or folder is offline at startup, Orgtree prompts you to retry, pick another folder, use the default location or quit instead of creating an empty database. Account profiles outside `profiles/` can still use provider-specific locations.

Agent requests still go to the providers you configure. Local storage does not mean model inference happens offline. Folder and tool permissions are worth choosing deliberately, just as they are when running the provider's coding tool directly.

Using a mail hub sends the messages and files you route through it to that hub; its operator can read the mail it stores. A self-hosted model server may also run on another machine. Choose those endpoints according to where you intend the work to go.

Retained records are not a backup strategy. Use **App settings > Backups** ([Backups](settings-and-usage.md#backups)) for encrypted nightly and on-demand backups of the whole data folder while Orgtree keeps running. Updates that change the database are still one-way for the database itself, so Orgtree now copies the database automatically before such an update (**Copy the database before an update changes it**, on by default); **Go back…** (or the error box if the new version cannot start) puts that copy back so you can reinstall the earlier version, losing what happened since the update. **Stop engine** in the tray or in **App settings > Runtime** remains available when you want to copy the whole data folder by hand while nothing is writing to it; copying a live PostgreSQL directory mid-write is not a usable backup. User-mail deletion, presentation dismissal, retirement, permanent agent deletion and hub retention have different scopes, so do not treat any one as an erase-everything control.

## Advanced deployments

The packaged desktop is the ordinary starting point. A standalone Rust engine can run without the desktop and be managed through its authenticated HTTP/WebSocket API, directly or with the repository's Docker packaging assets. This is an operator deployment, not a second desktop sign-in wizard. Protect its token and data, and follow the [standalone engine guide](rust-engine/STANDALONE-ENGINE.md) for configuration. The repository's earlier verification did not establish a Docker/Linux real-provider deployment.

Standalone mode requires an absolute data root and a token of at least 32 characters, generated into that root when none is configured. It binds loopback by default and requires authentication for API/socket/UI requests. An explicitly remote bind needs the intended private-network or proxy arrangement; the engine does not add TLS itself. Keep this deployment separate from a desktop's owned data root.

It also exposes a **user MCP endpoint**: the app-wide endpoint finds/creates organizations, and the per-org endpoint provides a selected set of user actions for chart, mail, inbox, docket, hiring/retirement, interrupt and question answers. A compatible client sends authenticated Streamable HTTP requests. These act **as you**, not as a low-privilege agent. The endpoint is only available in standalone mode and does not yet cover attachments/reply quoting, all tree/settings/account operations or every agent tool. Consult the guide's current tool list and limits before connecting a client.

The per-org user inbox tool also reads/configures the outside-mailbox mode through its dedicated settings/configure actions. That user-token authority does not let an agent configure it. Each stateless POST accepts one JSON-RPC object or a sequential batch; requests with non-null IDs receive responses, while an all-notification POST returns HTTP 202 without a body. Tool calls require request IDs, and a batch is not atomic. GET does not open a stream. User mail is one recipient with nonblank text, without outside-mail or attachment/reply-reference support in this subset. Use the dedicated [standalone reference](skills/orgtree-working/runtime/standalone-engine/SKILL.md) for endpoint/tool differences instead of applying agent-only contracts to a user client.

User tool cards describe supported user operations. Unsupported options are refused before an action, including queued/restart interrupt flags even when false or null. User mail offers only one recipient, optional passive delivery and text. Agent-mail kind/urgency/tags/options, attachments and reply quoting are absent. Use the served fields rather than copying an agent tool call.

Headless provider sign-in, named/revocable client tokens and desktop attachment to a standalone engine remain deferred. Install and sign into the host's provider tools separately, or configure supported key routes. Serving a renderer bundle is not a supported remote-browser management workflow in this feature. When no user is present, user-bound requests can be denied rather than silently answered by an agent.

An independent mail hub is a different service: it relays mail, not model sessions. [Collaboration](collaborating.md#choose-a-hosting-arrangement) and [developer team setup](team-setup.md) describe that arrangement. For source builds and contributions, use the supplemental [Development](development.md) guide.
