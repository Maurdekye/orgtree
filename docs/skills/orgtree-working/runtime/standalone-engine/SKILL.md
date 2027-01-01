---
name: orgtree-standalone-engine
description: Run the standalone engine and use its authenticated user MCP interface, with its supported tools and limits.
---

Up: [orgtree-runtime](../SKILL.md)

# Standalone engine

`orgtree-engine standalone` runs the engine without the desktop or boot host.
It owns its PostgreSQL cluster, scratch and settings in one persistent data
root. Provider CLIs still need installation and sign-in on that host, or an
API-key/OpenRouter account configured through the authenticated API. This mode
uses the providers' native login flows over SSH, rather than an Orgtree login
service. A desktop app (4.5.12 or later) can open this engine's organizations
as a remote engine. The way to connect it is an invite file made here:
`orgtree-engine invite create --org <slug> --address <url>` (org access) or
`--full-access` (see `orgtree-app-invite-files`). By hand: Homepage, Add a
remote engine..., with this engine's address and a full token (see `orgtree-homepage`). A browser UI is unsupported.

## Get it

Every Orgtree release from 4.5.11 on attaches the official standalone engine,
built from the desktop release's commit: `orgtree-engine-standalone-<version>-linux-x86_64.tar.gz`
(Linux x86_64, glibc 2.35+, with a README and the licence; PostgreSQL 16+ is
installed separately). The same build is a Docker image: the release's
`orgtree-engine-standalone-<version>-docker-amd64.tar.gz` for `docker load`, and
`ghcr.io/maurdekye/orgtree-engine:<version>` (`latest` = newest stable release).
The agents image, `ghcr.io/maurdekye/orgtree-engine:<version>-agents` (`latest-agents`),
adds Codex and Claude Code (pinned, auto-update off; Claude Code installs on the
first start), Node.js, ssh, python3 and the Docker CLI, with HOME on the data volume.
SHA-256s are in the release's `SHA256SUMS.txt`; `build-info-standalone.json` names
the image's config digest. Building
from a source checkout (`cargo build`, or `standalone/Dockerfile`) remains possible.
The checkout's `docs/standalone-engine.md` has the download and verify commands.

## Start and stop

Configure the process environment, then start the engine binary:

```powershell
$env:ORGTREE_DATA = 'D:/orgtree-standalone/data'
.\orgtree-engine.exe standalone
```

| Variable | Contract |
| --- | --- |
| `ORGTREE_DATA` | Required absolute data-root path. A fresh root can initialize the bundled cluster. The root lock prevents another engine owning it. |
| `ORGTREE_STANDALONE_TOKEN` | Optional token of at least 32 visible ASCII characters, without whitespace. A nonempty environment value wins; malformed values refuse startup. Otherwise reuse `<data>/standalone-token`, or generate it on first use. An invalid stored token refuses startup. |
| `ORGTREE_BIND` | IP address, default `127.0.0.1`; a hostname is refused. A non-loopback listener is an explicit operator choice. |
| `ORGTREE_PORT` | Optional exact port, 1–65535. Unset reuses the persisted port choice; read the ready line for the selected address/port. |
| `ORGTREE_P03_PG_BIN` | Optional PostgreSQL binary directory; otherwise use the bundled `postgresql/bin` beside the engine. The variable name is historical. |

A newly generated token is written to the root's token file (mode 0600 on
Unix) and printed to stderr once, on that creation run. It is not written to
the engine log. Subsequent starts reuse it unless the environment overrides it.
Keep the data root to retain the database, files, port and generated token.

Authentication is mandatory in standalone mode. Ordinary HTTP API, UI-bundle
and push-socket requests need `Authorization: Bearer <token>` or
`X-Orgtree-Desktop-Token: <token>`; missing/wrong credentials return 403.
The language-server proxy and credential bridge retain their separate secret
checks; the credential bridge still requires a loopback peer. Named client
tokens do not replace either capability. The token authorizes user access to this engine, not a restricted
agent identity. Remote access can use loopback with SSH/Tailscale or a chosen
private listener; built-in TLS termination is not supplied.

## Named client tokens

The bootstrap/startup token remains a recovery key. Every full client (the default)
acts as the user, including client-token administration; a viewer client is read-only
for one org (see "Viewer tokens" below). The standalone-only
HTTP API is `GET/POST /api/standalone/clients` and
`DELETE /api/standalone/clients/<id>`. POST takes `{"name":"My client"}` and
returns `id`, `name`, `created_at`, `scope`, `label` and a secret shown **once**. GET returns
`{"clients":[{"id":"...","name":"...","created_at":"...","scope":"full","label":"...","connected":true,"connected_since":"...","last_seen_at":"..."}],"you":{"id":"...","name":"..."}}`
(a viewer also shows `org`). `label` is what other people see for that client: the one it was given with
`PATCH /api/standalone/clients/<id>` and `{"label":"Sam"}` (1 to 40 characters; `null` clears it), else
the computer in "Orgtree desktop (computer)", else its name. `connected` says a connection that used
the token is open, `connected_since` since when, and `last_seen_at` when it last asked anything since
the engine started. `you` is whose token asked; the startup token's id is `startup`.

The orgless user MCP endpoint provides `orgtree_client_tokens`:

| Action | Fields | Result |
| --- | --- | --- |
| `list` (default) | none | Active id/name/created_at/scope (and org for a viewer), with label, connected, connected_since and last_seen_at. No secrets. |
| `create` | `name`; optional `scope` (`full` default, or `viewer`), `org` (required with `viewer`, refused with `full`; the org must exist) | New metadata plus one-time token. |
| `revoke` | `id` | Removes the client and immediately drops all its open HTTP/WS/MCP connections. |

Each action refuses unrelated fields. Names are trimmed, 1-100 characters,
without control characters; duplicates are allowed and IDs disambiguate them.
There are at most 128 active clients. Secrets contain 32 random bytes and only
SHA-256 hashes are persisted, in `standalone-clients.json` (Unix mode 0600).
An invalid saved registry refuses startup. Active clients survive restart;
revoked clients remain invalid. Creation/revocation logs contain IDs, not secrets.

Revoking the token you are using disconnects you; reconnect with another token
or the bootstrap key. No response is promised on self-revoke (EOF is acceptable).
A socket remembers every token authenticated on it; revoking any one closes
that shared socket. Unrelated sockets stay open. The bootstrap key cannot be
revoked by these operations. No expiry, rotation or desktop switch is supplied.

### Viewer tokens

`scope: "viewer"` plus `org: "<slug>"` makes a token read-only for that org. The engine refuses
(403 `this client token is read-only`) every route outside an explicit list (the org row,
records, selection, changes, foreground tree, node detail/states, the user's inbox and one `user`
mail, presentations read-only, the docket reads, and the org socket), except two writes: mark mail
read (`POST /api/orgs/<slug>/inbox/read`) and mark presentations viewed
(`POST /api/orgs/<slug>/documents/viewed`). A viewer cannot manage tokens, use MCP, read chats,
node mailboxes, files, history or other orgs, or reach the credential bridge. Its org socket is
listen-only: `watch`, `attract` and agent mail/history subscriptions are dropped, and 20 ignored
messages close it with code 1008. If the bound org is deleted, every request answers 403 until the
token is revoked. A test fails when a router route is not classified in `http/viewer.rs`.

The existing HTTP API manages organizations, settings, providers, mail and
tree operations. Authenticated `/api/desktop/alive` reports readiness and
`/api/desktop/shutdown` requests shutdown. Standalone does not watch a desktop
parent process. Windows Ctrl+C and Unix SIGINT/SIGTERM/SIGHUP use clean shutdown.

These standalone-only environment settings do not configure ordinary `serve`
mode or `host`. In particular, an ordinary serve process with no desktop token is
not equivalent to the mandatory-authenticated standalone mode.

## Default headless mode

Standalone engines run organizations in per-org **headless mode** by default
(`orgtree-org-autonomy`, orgtree-app › org-settings):

- New organizations created on a standalone engine persist `settings.headless = true`.
- Existing organizations with no stored `headless` key (or `null`) also resolve
  to `headless = true` on a standalone engine.
- Operators can turn headless off for a specific organization (for example when
  attaching a remote desktop interactively) through **Org settings > Autonomy**
  or user MCP `orgtree_settings` (`scope: "org"`, `action: "configure"`,
  `settings: {"headless": false}`); that explicit `false` persists across
  restarts and reconfigures live agents for their next turn.
- While headless is on, agents receive `rules.headless` instructions, user-bound
  asks/credit/scope/user-audience/user-level presentation requests auto-deny,
  user-bound native questions and MCP elicitations decline immediately, and
  agent mail to `user` stores a record with a no-reply warning. Subordinate
  superior-routing, `orgtree_present project=<name>`, `orgtree_send_file` and
  `orgtree_work` remain available.

Current migrations require PostgreSQL 16 or later; the Docker runtime includes
PostgreSQL 17. Migrations apply automatically when a newer engine starts and there is no automatic reverse migration: an older engine is not guaranteed to open a newer data root, so the engine keeps a copy of the database from before such an update (`orgtree-engine backup go-back`, container stopped), and `orgtree-engine backup` manages full encrypted live backups while it runs (see [Backups](#backups-orgtree-engine-backup) below). Repository Docker assets use one persistent `/data` volume, bind inside the
container and publish to host loopback in the supplied compose file. Both
images wrap their entrypoint with `/usr/bin/tini -s --` (without `-g`, so
`SIGTERM` reaches `orgtree-engine` directly for clean agent and PostgreSQL
shutdown) and `standalone/docker-compose.yml` sets `init: true` so orphaned
subprocesses (such as `git` from agent CLIs or watchdogs) are reaped instead of
filling the container's process table; on older images or custom entrypoints,
add `init: true` to the compose service (or `--init` to `docker run`) and
recreate the container. As defence in depth on Linux, the engine also activates
an internal orphan-zombie reaper whenever it runs as PID 1 or a child subreaper
(dormant under `tini`), reaping unowned zombies after a 2 s settle grace
without disturbing the engine's own child waits. The
build embeds the glossary, charters, templates and the Changelog's release list
and notes, with an allowlisted build context excluding generated
targets/dependencies.
BuildKit retains compiler caches and accepts explicit compiler-profile build
arguments for constrained machines; those do not change API authorization.
Provider CLIs must be
installed in a derived image; host installations/logins are not automatically
visible in the container. Synthetic Linux/amd64 image checks verify fresh
database initialization, HTTP/WebSocket/MCP authentication, restart persistence,
embedded glossary and clean shutdown; a separate spotcheck verifies actual host
loopback publication. A separate direct Ubuntu 24.04 WSL proof with PostgreSQL
16.2 passes startup, authentication, persistence and clean shutdown outside
Docker. PostgreSQL data needs restrictive Unix ownership/permissions: on WSL,
use the Linux filesystem when the Windows-mounted drive lacks Unix metadata;
the binaries may remain on that drive. Real provider sign-in and turns remain
unverified. Use `docs/rust-engine/STANDALONE-ENGINE.md` in the development
checkout for those source and verification boundaries.

## Backups (`orgtree-engine backup`)

`orgtree-engine backup <command>` manages encrypted backups and restores for a
standalone data root (`ORGTREE_DATA`). Commands that need a running engine call
its local HTTP API (`127.0.0.1:<port>/api/desktop/backups`) with
`ORGTREE_STANDALONE_TOKEN` (or `<data>/standalone-token`) and `ORGTREE_PORT`
(or `<data>/.port`). Commands that replace or roll back data run with the
engine stopped, acquire the data-root lock and refuse if an engine is running.

When a command needs a recovery key, `place` on an existing backup folder reads
`ORGTREE_BACKUP_KEY`, and `restore --from` reads `ORGTREE_BACKUP_KEY` or prompts
on stdin; the key is never passed as a command-line option. Without the recovery
key, an encrypted backup cannot be opened on another host or after losing
`<data>/secrets`.

### With the standalone engine running

| Command | Behavior |
| --- | --- |
| `place <folder> [--replace-key]` | Sets the backup destination (must be an absolute path outside `ORGTREE_DATA`). Prints the newly generated recovery key once. If `<folder>` already holds backups, pass their key in `ORGTREE_BACKUP_KEY`; switching from an existing key requires `--replace-key` (earlier keys are retained). |
| `key` | Prints the active recovery key and any earlier folders' keys. |
| `now [--without <org>]...` | Starts a backup and waits for completion, printing progress and summary. Omitting `--without` uses saved nightly exclusions. |
| `status` | Prints destination, reachability, nightly schedule, retention counts, excluded orgs, last good backup, last error and any active job. |
| `list` | Lists saved backups in the folder (run ID, start timestamp, size, completeness and Orgtree version). |
| `set [--at HH:MM] [--nightly on\|off] [--daily N] [--weekly N] [--without <org>]... [--all-orgs]` | Updates nightly schedule (default on at `04:00`), retention (default `7` daily, `4` weekly; prunes oldest below 10% free space while always keeping the last 2 complete backups) or org file exclusions. |
| `check <backup>` | Reads back all stored data and test-starts the saved database (runs at full speed; can take hours on large backups). |
| `files <backup> <path>... --to <empty folder>` | Copies named paths (relative to `ORGTREE_DATA`) into a new or empty folder without touching live data. |
| `database <backup>` | Restores and verifies only the database into `<data>/pg/restored-<id>` and stages `pg/swap.json` for the next start; files stay untouched, the previous database is set aside in `pg/replaced` for 30 days (only the newest replaced database is kept), and all organizations start stopped. |

### With the engine stopped

| Command | Behavior |
| --- | --- |
| `restore --from <folder> [<backup>]` | Restores everything (newest backup if `<backup>` is omitted) into an empty `ORGTREE_DATA`, verifies the restored database and stores the recovery key. Resumes an interrupted restore when rerun into the same folder. Runs at full speed, so with a lot of data it can take hours and keep the host busy meanwhile. Every organization starts stopped on first start. |
| `go-back [--yes]` | Restores the pre-update database copy from `<data>/pg/before-update` and sets the replaced database aside in `pg/replaced` for 30 days (only the newest replaced database is kept); refuses without `--yes` when the built-in mail hub would stay off (versions older than 4.20.0). |
| `go-back --prepare` | Prepares the pre-update copy without touching the live database and prints `{"version","at","hub_off"}` JSON. |
| `go-back --ready` | Swaps in the copy already prepared by `--prepare` (or the desktop settings) without prompting. |

See `orgtree-app-backups` (orgtree-app › app-settings) for desktop UI controls and retention/damage rules, and [orgtree-tool-backup](../tool-backup/SKILL.md) for the restricted agent backup tool.

## Provider login over SSH

Run each provider's own login on the server as the engine's Unix user; open its
authorization URL in your local browser. Default Claude/Codex use that user's
`~/.claude`/`~/.codex`. A managed or imported account instead uses its stored
profile directory: get `credential.path` from the authenticated HTTP account
response and run login with that same directory. A default login does not
sign in every managed profile.

Claude uses `env CLAUDE_CONFIG_DIR='<profile>' claude auth login --claudeai`
and a browser URL plus code pasted back into the SSH terminal. Codex uses
`CODEX_HOME=<profile>` with its native login: a supported device-auth option,
or its browser callback with that port forwarded through SSH. The current
Orgtree identity reader requires the profile's `auth.json`; a keyring-only
Codex login is not detected. Muse managed login uses both
`XDG_CONFIG_HOME=<profile>/config` and `XDG_DATA_HOME=<profile>/data` with
`muse login`, without an inherited `META_API_KEY`. Muse folder import is refused.

Existing authenticated `POST /api/accounts` supports managed rows and
Claude/Codex imported folders. `GET /api/accounts/<id>/identity` refreshes a
registered row after login. For the default profile, force the provider read
with `GET /api/providers?force=true&force_provider=claude` (or `openai`). These
HTTP routes have user authority; `orgtree_accounts` also exposes add/list/identity.

In Docker, login must run inside the derived container as its user. Keep the
account profiles under `/data`; the supplied compose file does not persist
`/home/orgtree`. Antigravity signs in with `docker exec -it <container> agy`
(Google OAuth, paste the code); without D-Bus it keeps a file sign-in on the
data volume, which the engine validates with `agy models` (no account email
shown; profiles refused on Linux; one account per engine). The agents image
installs a pinned `agy` on the first start (`AGY_INSTALL=off` skips it).
Source inspection establishes the profile matching, not successful native
browser completion. The checkout's `docs/standalone-engine.md` gives the
operator recipes and their current verification limits.

## User MCP endpoint

Standalone exposes stateless Streamable HTTP MCP. A POST accepts one JSON-RPC
object or a batch processed sequentially. Requests with non-null IDs receive
response objects; a batch returns those responses as an array. A POST with no
ID-bearing requests returns HTTP 202 without a response body. Tool calls need
request IDs: an idless tools/call does not execute an action. A batch is not one
atomic transaction. GET returns 405, rather than opening a stream.
The routes return 404 outside standalone mode and require the same token. A desktop
serves the same tools to other programs on its computer another way: see
`orgtree-app-other-programs`.

| Endpoint | Served tools |
| --- | --- |
| `POST /api/mcp` | Engine-wide: `orgtree_list_orgs`, `orgtree_list_tiers`, `orgtree_create_org`, `orgtree_client_tokens`, `orgtree_settings`, `orgtree_accounts`, and every tool of the next row with the organization's slug as `org`. |
| `POST /api/orgs/{slug}/mcp` | Orgless tools except client tokens, plus `orgtree_chart`, `orgtree_message`, `orgtree_send_notice`, `orgtree_inbox`, `orgtree_work`, `orgtree_hire`, `orgtree_retire`, `orgtree_interrupt`, `orgtree_answer`, `orgtree_move`, `orgtree_reorder`, `orgtree_retool`, `orgtree_rehire`, `orgtree_reallocate`, `orgtree_questions`, `orgtree_feed`. |

Calls act **as the user**, using the desktop's user-operation paths. This is
not the agent dispatcher with an invented caller. Agent audience and
descendant permissions do not define this endpoint's authority. `initialize`
states the current organization; `tools/list` supplies its current cards.
Agent-only tools such as status, ask, audiences, watchdogs, present/send-file
and session controls are absent and refused if called.

User tool cards describe this endpoint's supported fields and user authority.
Unsupported fields refuse before an action, including `queued`/`restart` even
when false or null. Mail supports only `metadata.to`, optional
`metadata.notice` on message, and `body`; send-notice is always passive.
Agent-mail kind, urgency, tags, options, attachments and reply-reference fields
are not served here. Flat mail routing and the existing answer/work ID aliases
remain compatibility inputs; do not mix flat routing with `metadata`.

| Tool/action | User-endpoint differences and required fields |
| --- | --- |
| `orgtree_create_org` | Required nonblank `name` from which the slug is derived; optional `dirs` array of host folder paths. The answer has the slug, which the other tools take as `org`. |
| Message / send notice | `metadata.to` names one agent in this org (or a one-element array), with nonblank `body`. A notice is passive. Multiple recipients, outside mail, question-kind mail, attachments and `reply_to`/`replies` quoting are not supported here. |
| Inbox | The user's own inbox for list/fetch. `action=list` is default, with `limit` default 50, clamped 1–200 separately for pending/delivered/sent lists. `fetch` accepts 1–20 `message_ids`; unknown IDs refuse. `action=settings` reads the org outside-mailbox mode; `action=configure mode=normal\|dnd\|closed` changes it through the desktop policy path as the user. Those policy actions accept no other fields. Conversation, chunk and agent-only pull are not supported here. |
| Hire / retire | User tree-operation validation and Undo recording apply. A hire with no parent/target is top-level; a superior hire requires `hire_type:superior` and `target` naming the insertion anchor. |
| `orgtree_move` | `node`/`new_parent` or atomic `moves[{node,new_parent}]`. User tree validation and desktop Undo apply. |
| `orgtree_reorder` | `node` and zero-based final `index`, after removing the node. User tree validation and desktop Undo apply. |
| `orgtree_retool` | `node` plus supplied scope/charter fields; omitted fields stay. Folder restrictions propagate to descendants; existing user validation and Undo apply. |
| `orgtree_rehire` | Required `node`; omitted agent fields retain saved values. `target` and `hire_type` set placement; `index` is refused. Projects retain policy and refuse agent overrides. Existing user credit/scope validation applies; restoration is not an Undo-recorded operation. |
| `orgtree_reallocate` | `node`, signed `delta`; increases grant or takes unused credits back. User caps, committed-credit checks and credit-bubbling settings apply. |
| Work | Acts as the user on the org docket. Use the current tool card for fields; do not assume the agent's ownership/participant authority model. |
| Interrupt | Required `node` agent. Stops its current turn; a runtime that does not answer within 60 seconds refuses. Agent queued/restart orchestration is not implemented here. |
| `orgtree_answer` | Required `ask` question-card ID (discover with `orgtree_questions`); ordinary `answers` is positional, one object per question with `selected` option labels and/or `text`, or `dismiss:true`. Return `rev` from the card. Native elicitation cards instead take `action:accept\|decline\|cancel` and typed `content` for accepted forms; private submitted content is not echoed. Fields from the wrong kind of answer are refused. |
| `orgtree_questions list/get` | `list` defaults to 50, accepts `limit` 1-200 and the previous `next_cursor` as `cursor`; returns `questions` and nullable `next_cursor`. Open cards only, ordered by ID, including native permission forms. Live pagination may change as cards arrive/resolve; reread amended cards. `get` requires open-card `id` in this org. |
| `orgtree_questions credit` | Credit-only card: `id`, `decision:approve\|deny`, optional `granted` TOTAL, `rev`, `dry:true` preview. Existing user credit validation applies. Mixed requests require batch. |
| `orgtree_questions batch` | `node`, the card's `revs`, and every present part: positional `answers` (null explicitly skips), `credits` with exactly one of `granted`, `deny:true`, `skip:true`, and `scope` with approve/deny/skip per item. Existing user whole-request/revision/scope/credit validation applies. |
| `orgtree_feed` | The desktop's Feeds tab: `list` (the feeds the org uses with the agents subscribed and how; with `q`, a search of the org's hubs by a prefix of the slug or display name, paged by `cursor`), `read` (`feed`, `cursor`, `limit`; marks nothing for anyone, has no unread numbers, a long post comes as its preview with `body_bytes`), `subscribers`, `subscribe` (`feed`, `agent`, `wake`, `wake_on_reference`, `references_only`; `wake=false` is passive — posts arrive as quiet notices; for an agent already subscribed it changes only the fields given), `unsubscribe` (`feed`, `agent`) and `org` (`feed`, `org_references_only`: limit every agent of the org on this feed to mentions and replies, and make that the default for agents that subscribe without specifying). A subscription is the named agent's and needs that agent's own right; the user's authority does not replace it. No posting, files, removal, name or picture: people post in Hubchat. |
| `orgtree_settings` | Required `scope:org\|defaults\|runtime\|provider`; `action:get` default, or configure plus `settings` object. Org scope needs the organization's endpoint, or `org` on the engine-wide one; global scopes work on either and affect every org. Get accepts no write fields. Org read returns stored/effective settings; configure uses org_dirs and compact_at percent 50-95. App defaults retain desktop compact_at fractions. Existing user handlers validate values. Runtime includes credit_bubble_hire_enabled/credit_bubble_alloc_enabled. Provider get reads cached discovery; configure needs provider plus exactly one boolean enabled/apikey_fallback/subscription_inference in settings. No generic API passthrough. |

Runtime settings also include `wrap_object_mentions` (boolean, default false):
the Display > Text > Wrap object mentions switch. Configure it through
`orgtree_settings` with `scope:"runtime"` and
`settings:{wrap_object_mentions:true}`; false restores unbroken object links.
The setting persists engine-wide and is pushed to open windows immediately.

Ordinary open request cards use `kind:"batch"` with `tabs`, even for one question
or a credit-only request. Inspect tab kinds and request parts to choose the
answer/credit/batch action; the outer kind alone does not require several
decisions. Native permission forms retain their own card shape. Discover IDs
from the cards, never from a domain submission's human-readable receipt.

Example JSON-RPC calls, sent to the appropriate authenticated endpoint:

```json
{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"orgtree_create_org","arguments":{"name":"Example"}}}
```

```json
{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"orgtree_message","arguments":{"metadata":{"to":"worker"},"body":"Please inspect the assigned item."}}}
```

Other unlisted actions remain outside this MCP subset; the authenticated HTTP API
has its own operations. Tool errors return `isError` and explanatory text.
The ordinary agent tool pages describe a different caller/transport and must
not be used to infer extra user-MCP capabilities.

### Account administration

`orgtree_accounts` works on either endpoint and has engine-wide user authority.
Each action refuses unrelated fields and uses the existing desktop handler.
Native browser login remains separate; identity/key changes may contact the
provider. Secrets are accepted only through private MCP boundaries, never echoed
or logged. `list` exposes account metadata and profile paths, not stored keys.

The formatter also omits `tokio_postgres::query` records under debug/trace log
overrides: SQL parameter dumps can contain stored keys. Ordinary engine
operation diagnostics remain available.

| Action | Fields / behavior |
| --- | --- |
| list (default) | Optional org filter. |
| add | provider claude/openai/google/muse; kind managed, imported plus path, or apikey plus key. Muse imported folders are refused. |
| remove | id; normal user binding reconciliation. |
| enable | id, enabled boolean; normal admission/wake behavior. |
| identity | id; reread the registered profile using current user checks. |
| marks | id; inspect exact capacity-mark values before clearing. |
| clear_marks | id, source registry, pool, exact expected and reason; companion_expected where required. Changed marks write nothing; clearing adds no capacity and resumes no frozen agent. |
| claude_key_add | token from native setup-token; optional mint_config_dir. |
| order | keys array of account IDs in fallback order. |
| openrouter_key_add | key; optional label and harness. |
| openrouter_key_update | id; supplied key/label/harness. |
| openrouter_key_remove | id. |

## See also

Focused synthetic Linux verification passes 13/13 user-MCP tests, including
real database-backed user operations, private-form/log controls and fake
Claude/Codex managed-profile adoption. Real CLI/browser sign-in, Muse/Antigravity
login and provider-network key operations are not established by that proof.

- [orgtree-user](../../user/SKILL.md)
- [orgtree-turns-and-wakes](../turns-and-wakes/SKILL.md)
- `orgtree-app-runtime-desktop` (orgtree-app › app-settings) for the desktop installation's separate startup controls.
