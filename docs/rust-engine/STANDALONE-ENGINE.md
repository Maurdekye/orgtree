# Standalone Orgtree engine

The supported standalone engine has its own PostgreSQL cluster, mandatory
authentication, configurable bind/port, HTTP/WebSocket APIs, user MCP and
Docker packaging. Direct Ubuntu WSL and container execution are verified
below. Named clients supplement the bootstrap recovery key. The phase notes
retain the original implementation sequence; the Deferred section names the
remaining scope. Ordinary `serve`/`host` behavior remains separate.

## Phase 1 (this slice): `orgtree-engine standalone`

One new subcommand of the existing binary. `serve` and `host` are unchanged:
every standalone-only environment variable is ignored outside `standalone`,
and the desktop launch protocol (stdout progress/`ready` lines, the data-root
lock, `engine-port.json`) is kept verbatim, so a desktop pointed at the same
data root gets the existing root-owned refusal instead of a second engine.
(Desktop *attachment* to a running standalone engine is not part of this
slice: attach still goes through the boot host's descriptor, which
standalone does not write.)

Configuration (environment only; there is no management CLI):

| Variable | Meaning | Default |
|---|---|---|
| `ORGTREE_DATA` | data root (required, absolute; holds `pg/`, `scratch/`, settings) | — |
| `ORGTREE_STANDALONE_TOKEN` | API token, at least 32 characters | generated once into `<data>/standalone-token` (0600 on Unix), reused after |
| `ORGTREE_BIND` | listen address (an IP) | `127.0.0.1` |
| `ORGTREE_PORT` | listen port | the persisted `engine-port.json` choice, as today |
| `ORGTREE_P03_PG_BIN` | PostgreSQL binaries (existing variable) | `postgresql/bin` beside the executable |

Behaviour in standalone mode:

- **Authentication is mandatory and fail-closed.** A token always exists
  (from the environment or generated). Every request — `/api/*`, both push
  sockets and the UI bundle — needs `Authorization: Bearer <token>` or the
  existing `X-Orgtree-Desktop-Token: <token>` header; anything else is 403.
  The two pre-existing secret-gated bypasses keep their own secrets and are
  unchanged: `/ls/*` (per-boot language model server proxy secret) and the
  credential-bridge routes (per-agent credentials). Token headers are masked
  in the verbose wire log. A generated token is printed to **stderr once**, on
  the run that creates it, and never written to the engine log.
- **Loopback by default.** A non-loopback bind is possible only through
  `ORGTREE_BIND` in standalone mode, which always has a token. Intended
  remote access is loopback + Tailscale/SSH, or a LAN/Tailscale bind chosen
  explicitly; never a public listener assumption in the docs.
- **Persistence is the data root.** Standalone mode may create the bundled
  PostgreSQL cluster on a fresh root (the existing initdb path); everything
  (cluster, scratch, port, token file) lives under `ORGTREE_DATA`, which is
  the one Docker volume.
- **No desktop coupling.** No parent-process watcher, no core/boot-host
  assumptions. Unix keeps the existing SIGTERM/SIGINT/SIGHUP clean shutdown;
  Windows standalone gains Ctrl+C clean shutdown.
- The existing management surface is the API the renderer already uses
  (orgs, settings, hiring/retiring via `/api/orgs/{slug}/ops`, docket,
  mailbox, `/api/desktop/{identity,alive,status,shutdown}`), now reachable
  by an authenticated remote caller.

Direct run (Windows alpha):

```powershell
$env:ORGTREE_DATA = "D:\orgtree-standalone\data"
.\orgtree-engine.exe standalone   # first run prints the token to stderr
curl -H "Authorization: Bearer <token>" http://127.0.0.1:<port from the ready line>/api/desktop/alive
```

Docker: `standalone/Dockerfile` + `standalone/docker-compose.yml` provide a
multi-stage Rust build; the runtime image carries PostgreSQL, binds
`0.0.0.0` **inside** the container with the compose file publishing to
`127.0.0.1` only, `/data` volume, token from the environment. Both Dockerfiles
wrap their entrypoint with `/usr/bin/tini -s --` (and `standalone/docker-compose.yml`
sets `init: true`) so orphaned grandchildren (e.g. `git` or shell helpers from
agent CLIs/watchdogs) are reaped as PID 1 instead of exhausting the container's
process limit. `-s` avoids non-PID-1 warnings when an operator also enables
`init: true` / `--init`, and omitting `-g` forwards `SIGTERM` only to
`orgtree-engine` so graceful agent shutdown (including Codex/Muse durable kill
records), mail hub stop and `pg_ctl stop -m fast` stay in order. As defence in
depth on Linux, `src/reaper.rs` also activates whenever `orgtree-engine` runs
as PID 1 or a child subreaper (dormant otherwise), reaping unowned zombies via
`/proc` + `pidfd_open`/`waitid(P_PIDFD)` after a 2 s settle grace without
stealing exit statuses from `OwnedPid`-guarded or freshly exited children. The
image build
and synthetic Linux/amd64 runtime are verified below, along with a separate
direct Ubuntu WSL run. Real provider sign-in remains unverified.

### Packaging input repair (2026-10-24, 4.4.5)

The Docker build needs `engine/docs/charters`, `engine/docs/templates` and
`docs/skills` as well as the two Rust crates. The first two are compile-time
`include_str!` inputs; `build.rs` embeds the full glossary from the third.
Omitting the glossary can silently embed an empty library; omitting the other
assets fails compilation. The Dockerfile-specific context allowlist includes
all three and excludes targets and installed dependencies; it does not keep out
the rest of `engine/` and `docs/` (measured 2026-10-25, see
[Changelog build inputs](#changelog-build-inputs-2026-10-25-445)).
The recipe uses the checked-in Cargo lockfile, accepts `CARGO_BUILD_JOBS` and
`ORGTREE_BUILD_COMMIT` build arguments, and omits release debug information.
BuildKit cache mounts retain compiler/registry work across failed builds. Release
optimization, LTO and codegen-unit build arguments default to the workspace's
release settings and can be lowered explicitly on constrained build machines.
This is source-checked; Docker/Linux execution evidence is recorded separately.
[verified: `standalone/Dockerfile`, `orgtree-engine/build.rs`,
`domain/templates.rs`, `http/settings.rs`; 2026-10-24]

The image runtime uses PostgreSQL 17 on Debian trixie. Fresh-volume verification
found the old PostgreSQL 15 runtime cannot execute migration 0040, which uses
`pg_input_is_valid` (PostgreSQL 16+). The Debian bookworm Rust build remains
compatible with the newer runtime. The image revision label identifies packaging
separately from the engine's embedded build-commit field, allowing a runtime-only
recipe repair to reuse an unchanged compiled engine.
[verified: `migrations/0040_project_history.sql`, `standalone/Dockerfile`;
2026-10-24]

### Changelog build inputs (2026-10-25, 4.4.5)

The Changelog adds two inputs: `changelog.rs` embeds `docs/releases.json` with
`include_str!`, so omitting it fails compilation, and `build.rs` embeds every
stable `docs/release-notes-<x.y.z>.md`, so omitting them silently leaves the
notes empty. The build stage copies both. The allowlist gives each its own
exception and keeps out the pre-release drafts (`release-notes-*-*.md`), which
`build.rs` skips.

Measured at 950ac8a with Docker Desktop 29.6.2 (BuildKit 0.31.2), by exporting
a `FROM scratch` stage with the same COPY lines plus `COPY . /context/`: a
directory exception such as `!docs/` re-includes everything under it. The
context held all of `engine/` and `docs/` except targets and dependencies
(1526 files), `docs/releases.json` and every note among them, while the
602-file build stage had neither: only copied files reach the image, and the
COPY was what was missing. Patternmatcher's newer per-path rule (buildx#850)
would re-include only the folder, which is why each input also has its own
exception.
`tests/standalone-docker-context.test.mjs` applies the allowlist and the
build stage's COPY lines to the tracked files under both rules. It reproduces
the measured context and stage file for file, and requires the stage to hold
every compile input (workspace members, Cargo manifest and lockfile, each
`include_str!`/`include_bytes!` path and the `build.rs` inputs) and nothing
else. A new input outside the crates needs a COPY line and an exception.

The context excludes `.git`, so `build.rs` cannot read a stamped commit's
time: a release image's own Changelog row, which `docs/releases.json` does not
list yet, has no release time. No CI workflow builds this image.
[verified: `standalone/Dockerfile`, `orgtree-engine/build.rs`,
`src/changelog.rs`, BuildKit 0.31.2 context export; 2026-10-25]

A test-only input counts too (2026-10-28, 4.5.0): a template test in
`domain/apps/mod.rs` parses `docs/examples/apps/annotation-notes.orgtree-app`
with `include_str!`. The release build compiles no tests, so the image never
reads that file. The test still counts every include path, so the build stage
copies the file and the allowlist gives it, and its folders, their own
exceptions. Keep them while the include exists.
[verified: `standalone/Dockerfile`, `domain/apps/mod.rs`,
`tests/standalone-docker-context.test.mjs`; 2026-10-28]

## Phase 2 (this slice): the user MCP endpoint

User ruling 2026-10-16 20:40Z: remote MCP acts **as the user**. In
standalone mode the engine serves stateless Streamable HTTP MCP (one
JSON-RPC message per POST, one JSON answer; GET answers 405) behind the
same token:

- `POST /api/mcp` — engine-wide: `orgtree_list_orgs`, `orgtree_list_tiers`,
  `orgtree_create_org`, and since 2026-12-24 every tool of the per-org
  endpoint too, each with a required `org` (the slug), so one connection can
  create an organization and staff it.
- `POST /api/orgs/{slug}/mcp` — `orgtree_chart`, `orgtree_list_orgs`,
  `orgtree_list_tiers`, `orgtree_message`, `orgtree_send_notice`,
  `orgtree_inbox`, `orgtree_work`, `orgtree_hire`, `orgtree_retire`,
  `orgtree_interrupt`, `orgtree_answer`, `orgtree_create_org`.

These are not the agent dispatcher with a fake caller (agent tools read
the caller's own row and chain of command). Each tool runs against the
same internal paths the desktop's user actions take — `Actor::User` tree
ops (with the user's undo recording), `Who::User` on the docket,
`From::User` mail, the user's own inbox, the desktop's interrupt and
question-answer paths — so its authority is the user's by construction
(`tools::usermcp`). Agent-only tools (status, ask, audiences, watchdogs,
present/send-file, self/session tools…) are not listed; calling one is an
honest error. Outside standalone mode the routes answer 404; a desktop serves
the same tools to other programs on its computer from a listener of its own
([local-mcp.md](local-mcp.md)).

### User tool-card boundary (2026-10-23)

User cards must reflect the actual user handlers, independently of agent
authority and schemas. Shared chart/tier/hire/retire/docket descriptions name
user authority. Mail exposes one recipient, body and optional passive delivery;
inbox exposes only list/fetch/settings/configure fields; interrupt exposes node
without queued/restart. Unsupported root/mail/action fields refuse before
provider, database or runtime dispatch, including queued/restart set to false
or null. Existing flat-mail and answer/work ID aliases remain accepted without
advertising the agent-only options. Do not mix flat routing and metadata.

Pure `tools::usermcp::tests` cover card isolation, pre-dispatch refusal and
supported/compatibility inputs without starting an engine or database.
USER 2026-10-23 chose the documented subset, not implementation of the missing
agent options. [verified: `tools/usermcp.rs`; decided: user 2026-10-23]

Not on the endpoint: message attachments and reply quoting, inbox
`conversation`/`chunk`, and other unlisted actions. Their existing HTTP contracts
do not widen the smaller Oct23 user mail/interrupt tool cards.

### User tree MCP additions (2026-10-24)

The org endpoint exposes move (including atomic batches), reorder, retool,
rehire and reallocate over the existing desktop `Actor::User` operation paths.
The argument adapter maps move arrays to `moves` and rehire targets to parent,
as the agent adapter does, without inventing an agent caller. Recorded
operations use the existing user Undo path. Shared cards retain their fields
but describe user authority; agent cards and the Oct23 mail/interrupt refusals
remain unchanged. Source-based red control at the base finds all five tree
tools absent; focused mapping/card tests cover the new adapter.

### User question MCP additions (2026-10-24)

`orgtree_questions` lists/gets open cards through the existing `ask_card`
projection and ephemeral elicitation registry. Keyed per-org SQL filters open
requests, limits reads to page size plus one, and merges the bounded native
registry. ID cursors paginate a live view, not a durable snapshot. Credit and
batch actions call existing authenticated-user handlers. `orgtree_answer`
now uses the desktop answer handler for both ordinary and native permission
cards. Private input boundaries, validation and error serialization are
`#[nolog]`; answers bypass logged `Done::json`. The response never echoes native
form input. No agent ask/answer authority was added.

The shared `ask_card` projection normalizes ordinary open cards to
`kind:"batch"` with `tabs`, including question-only and credit-only requests.
Their tab kinds/parts determine the applicable decision; native elicitation
cards keep their own shape. Domain submission functions return prose receipts,
so the synthetic fixture obtains request IDs from MCP discovery.

The user card's positional `{selected,text}` answer objects are adapted to the
existing desktop string/list values before dispatch, including the whole-batch
handler. Ordinary answers check the card's question count and retain the user
handler's revision checks. The earlier direct forwarding of `answers` did not
match the ordinary handler's `selected` input; the focused synthetic test now
exercises selected labels and free text through the real user endpoint.

### User settings MCP additions (2026-10-24)

`orgtree_settings` exposes existing org/default/runtime/provider settings as
the user. Mutations call the desktop handlers without new authority or generic
RPC dispatch. Org reads use the existing effective-settings projection over
one org row. Defaults retain the desktop fraction convention for compact_at;
org writes use percent. Provider writes change one existing boolean switch per
call, with no partial multi-switch submit. Runtime settings retain the existing
user credit-bubbling controls. Global scopes work on either MCP endpoint; org
scope requires an organization. Oct23 mail/interrupt refusals remain intact.

### User account MCP additions (2026-10-24)

`orgtree_accounts` provides engine-wide registry list/add/remove/enable/identity,
exact mark inspect/clear, native Claude setup-token addition/fallback order and
OpenRouter key add/update/remove through existing user handlers. There is no
HTTP/RPC passthrough or new authority path. Account arguments, typed decoding,
errors and serialized MCP responses remain nolog; wire logging already omits
all MCP bodies. Invalid types never include submitted values in their errors.
Normal binding reconciliation and provider checks remain in the handlers;
real network/provider auth is outside the synthetic verification scope.

The engine formatter suppresses `tokio_postgres::query` records, whether native
tracing or forwarded `log` events, under every log-filter override. Its debug
records print raw SQL bind parameters, including account keys. The default
`tokio_postgres=warn` filter alone is not a private-input boundary. The synthetic
database proof checks stored-key canaries with the formatter's unfiltered
capture and a positive engine-log control.

New user-MCP handler futures are constructed with `util::boxed(|| handler(...))`
at the adapter boundaries, including the recorded tree path. The synthetic
database proof is split into separate tree/questions/settings/accounts helpers
with the same construction boundary, so a combined fixture does not accumulate
every group's large future on a test/runtime thread's stack. An initial focused
attempt at65aa1f6 aborted with stack overflow; temporary PostgreSQL/HOME/data
cleanup succeeded. That attempt is not a passing verification result.

## Provider sign-in: native CLI over SSH (2026-10-24)

USER 2026-10-24 chose separately installed provider CLIs and their native
browser login over SSH, without an Orgtree device-code service. See the
[operator guide](../standalone-engine.md#sign-in-to-provider-clis-over-ssh)
for commands and the distinction between source evidence and untested native
browser completion.

Default Claude/Codex use the engine Unix user's `~/.claude`/`~/.codex`, not
arbitrary profile environment inherited by an SSH session. Registered accounts
launch against their stored `config_dir`. Existing HTTP account creation
returns `credential.path`; login must use that directory with
`CLAUDE_CONFIG_DIR`/`CODEX_HOME`. Existing folder import and per-account identity
refresh already adopt/check Claude/Codex logins; no new login protocol is needed.
Codex identity currently requires `auth.json`, so file credential storage is
needed if the native CLI would otherwise choose keyring-only storage. Muse
managed profiles need both `<profile>/config` and `<profile>/data` XDG roots;
Muse imports remain refused. Antigravity's Linux headless/keyring behavior is
unverified. Docker host logins are not container logins: install CLIs in a
derived image and use `/data` profiles so the compose volume persists them.
No real provider login was performed in this source audit.
[decided: user 2026-10-24; verified: `providers/mod.rs`,
`providers/muse_models.rs`, `http/accounts.rs`, `runtime/actor.rs`,
`apps/desktop/main/providerlogin.ts`]

## Deferred (not in this slice)
- **A desktop "Remote control (MCP)" switch and a dedicated audit-log UI**
  (docket discussion 2026-10-13) remain separate from standalone token
  management. Named client tokens are implemented as described below.
- The approved tree, question and settings/credits/account MCP groups are
  implemented above. Other unlisted tools remain outside this endpoint; the
  2026-10-23 mail/interrupt refusals remain in force.
- **Desktop attaching to a standalone engine** (same or different machine)
  is out of scope for phase 1; attachment still runs through the boot host.
  The renderer bundle, if served, is reachable by any token holder, but no
  browser UI is a supported surface of this feature.
- **Separate engine repo/submodule extraction** (2026-10-12 note) stays
  optional; phase 1 is deliberately one binary in this workspace.
- TLS termination (use Tailscale/SSH/a reverse proxy), `.deb`/systemd
  packaging beyond the Docker assets.

## Test plan / verification (phases 1–2)

### User MCP groups and native-profile glue, 2026-10-24

Measured at `32682df99cd5e2da4597ecb7e95f6fb7dde5de1c`, based on `08f59c8`:
the focused `tools::usermcp::` selection passes **13/13** in 4.62 seconds,
with 1,221 unrelated tests filtered out and no ignored tests skipped. The
opt-in database fixture uses PostgreSQL 16.2 and dispatches through the real
user-MCP handlers. It exercises tree moves/batches/reorder/retool/rehire/credits,
paged discovery, ordinary selected/free-text answers, credit preview/approval,
mixed decisions, org/default/runtime/provider settings and account lifecycle.
Separate focused cases check native-form correlation, endpoint/card boundaries,
unsupported-field refusals and private-input diagnostics with positive controls.

Fake provider login writes native Claude/Codex files only into the managed
profile returned by account creation. Identity changes from unauthenticated to
the expected synthetic identity; the default profile stays untouched. This
verifies profile adoption, not a real CLI/browser sign-in, Muse/Antigravity
login, provider key validation or OpenRouter network-backed mutations.

The Linux test binary's SHA256 is
`b01fd8ca2dbfcd23b9423e1863e1d6fa575712a0e113b5d439ebfd3c31287ec5`.
Compilation took 153 seconds with six inherited warnings, one Cargo job,
engine opt0/dependencies opt1, no LTO, no debug info and 256 codegen units.
Both build and run were bounded to 6 GiB. The run used uid1000, an empty
native0700 temporary HOME/data root, fake CLIs, no capabilities and a
loopback-only network namespace with no external route. PostgreSQL stopped
without fallback; the temporary root and owned scope were removed.

Earlier attempts are retained as failures: a combined future overflowed its
stack before the frame-construction correction; two fixture assumptions used
prose receipts as IDs and raw credit kind instead of normalized tabs. A final
12/13 run exposed real `tokio_postgres::query` debug parameter dumps containing
stored keys. The formatter now drops that target for native tracing and
forwarded log records, with unfiltered canary captures and engine-log positive
controls passing. These are focused Linux dispatch/profile proofs, not a new
packaged image, Windows compile or full-suite verdict.

### Earlier startup and transport checks

- Unit (pure helpers, `config.rs`, `http/mod.rs`, `tools/usermcp.rs`): token
  resolution (environment valid/short, file generate + reuse), bind/port
  parsing, Bearer accepted only in standalone mode, header token in both
  modes, wrong token refused; the user-MCP tool cards (org-less can find and
  create but not manage; org cards carry the user tools once each and no
  agent-only tool leaks).
- Rig smoke `tools/rig/standalone-engine.mjs` (synthetic data root, fake
  CLIs, offline): first `standalone` start creates its cluster and token
  file; unauthenticated and wrong-token requests are 403 on HTTP and the UI
  path; Bearer and desktop-token headers reach `/api/desktop/alive` and
  `/api/orgs`; the app socket upgrades only with the token; a restart reuses
  the token and the port; a short environment token refuses to start;
  shutdown goes through the authenticated API. The same smoke then drives
  the user MCP endpoint over HTTP: refused without the token, `initialize`,
  org-less and per-org `tools/list` shapes, `orgtree_create_org` visible to
  the HTTP API right after, `orgtree_chart`, `orgtree_work` list,
  `orgtree_inbox` list, and an honest `isError` mailing a nonexistent agent.
- Unverified: any real provider sign-in/turn on a headless host. The direct
  Linux proof below is a separate WSL run, not a container result.

### Docker verification, 2026-10-24

Measured at source `d5766054287f4acad867d8f4227b3223bdd26935`:

- Linux/amd64 image builds with PostgreSQL 17 and runs as an ordinary user.
  The checked build used release opt-level 1, no LTO, 256 codegen units,
  debug info off and one Cargo job under a 6 GiB builder limit. A previous
  normal opt-level 3/thin-LTO attempt was OOM-killed at that same limit.
- The focused offline image check passes **33/33**: fresh-volume migrations,
  generated token and mode 0600, HTTP/UI/socket auth gates, user MCP org
  creation/chart/docket/inbox, unsupported interrupt-field refusal, embedded
  glossary, persisted organization/token/port, API and SIGTERM exits, database
  stop records and token absence from engine diagnostics. Only fake CLIs and
  synthetic profiles were supplied.
- A separate **5/5** spotcheck on the normal Docker bridge verifies actual
  host-loopback HTTP/MCP access, unauthenticated refusal and clean API shutdown.
  It used a fresh synthetic profile, fake CLIs and disabled external DNS.
- The original PG15 image failed migration 0040 before readiness; PG17 repairs
  that measured startup failure. The first offline-client adapter serialized
  HTTP statuses as strings; its corrected numeric contract is asserted before
  comparison. Failed/partial attempts are not counted as passing runs.

The verified image digest is
`sha256:c4764a4785b29ba6e2d77560cc209b79a2e57deae958fc4dea71bff5d3e35524`.
These are synthetic packaging/API proofs, not a provider authentication test or
a published image.

### Direct Ubuntu WSL verification, 2026-10-24

Measured outside Docker using the same release engine built at source
`d5766054287f4acad867d8f4227b3223bdd26935`, binary SHA256
`8f1a359c5af29b5ce7390403e85bd269ce0a3421c153ff26696dd7e9e4c49fe7`:

- Ubuntu 24.04, x86_64, WSL2 kernel 6.6.87.2, glibc 2.39, uid 1000.
  PostgreSQL 16.2 (`16.2-1ubuntu4`) server/client/libpq packages were extracted
  into an owned output tree; no root, system install, mount or distro
  configuration change was needed. Other runtime dependencies were already
  present. The cached 16.11 update-package URLs returned 404; the available
  base packages were used only for this isolated synthetic check.
- **40/40** checks pass: fresh database/migrations, generated 0600 token,
  HTTP/UI/WebSocket/MCP authentication, user org/chart/work/inbox, deliberate
  unsupported interrupt-field refusal, embedded glossary, restart persistence,
  API and SIGTERM clean exits, token absence from diagnostics, two database
  stops and removal of the temporary database and HOME.
- The direct process ran in a 6 GiB systemd user scope with an unprivileged
  network namespace: only loopback, no external IPv4 route. Namespace-local
  setup capabilities were dropped before launching the engine. Only fake
  provider CLIs and a minimal environment with an empty home were supplied.
- The mounted Windows output drive lacked Unix metadata: a chmod 0700 probe
  still read 0777. PostgreSQL data therefore used a fresh native Linux 0700
  temporary directory, removed after logs/results were copied out. Binaries
  remained on the Windows-mounted drive. This is an operator prerequisite,
  not an Orgtree mount-management feature.
- Two fixture failures preceded the passing run: loopback setup initially
  lacked namespace capabilities; then a sysfs interface check observed the
  host's existing mount. Socket enumeration and the process's route table
  verify the actual namespace. Partial runs are not counted as passes.

This verifies direct WSL Linux execution, not a generic Linux distribution
matrix or real provider login/turn. No engine source changed for this proof.
[verified: `pg.rs`, direct synthetic standalone run; 2026-10-24]

### Named client tokens, 2026-10-24 (4.4.5)

USER m786bcc0b3072: revocation must "Drop at once"; the bootstrap recovery key
stays and every client acts as the user. Coordinator m73ae357a3860 approved
self-revoke with no acknowledgement promise and tracking all credentials used
on shared TCP sockets. These replace the earlier single-token-only boundary.

- Standalone HTTP: `GET/POST /api/standalone/clients`,
  `DELETE /api/standalone/clients/{id}`. User MCP parity is the orgless
  `orgtree_client_tokens` list/create/revoke card. No agent identity, desktop
  switch, expiry or rotation is introduced. All clients may administer clients.
- Create needs a trimmed 1-100-character name without control characters;
  duplicate names are allowed, UUIDs identify revocation. A secret is 32 OS
  random bytes (64 hex characters), returned once. List returns only active
  id/name/created_at; at most128 active records. The independent bootstrap key
  is never included in, modified by or revocable through the registry.
- `standalone-clients.json` stores versioned metadata and SHA-256 hashes only.
  Writes use unique create-new 0600 temporary files, file fsync and atomic
  replacement. Failed persistence does not accept a create/revoke; malformed
  persisted state fails startup. A parent-directory fsync is attempted on Unix.
- The standalone listener carries a cloned raw TCP shutdown handle through
  ConnectInfo and upgrade. Authentication registers the socket before reading
  the body. The registry mutex serializes registration and durable revocation;
  removing a key shuts every live registered socket in both directions. It
  cuts idle keepalive, partial requests/inflight MCP and upgraded WebSockets.
  Any token used on a shared socket binds it to that key's future revocation;
  unrelated sockets remain open. Ordinary serve/host use their prior listener
  and bootstrap-header behavior.
- Self-revoke includes the calling socket, so EOF may replace a200/MCP result.
  Reconnect with another token or the bootstrap key. This is deliberate.
- Secret-bearing helpers/MCP return boundaries are nolog; HTTP token-admin
  and MCP bodies are omitted at the wire boundary, including unknown/rejected
  token-admin descendants. Safe create/revoke log entries contain only IDs.
- The guard also preserves `ConnectInfo<SocketAddr>` from the trusted client
  connection before the existing credential/language-server bypasses. The
  credential bridge's local-only peer and separate secret checks are unchanged;
  a named user token cannot replace that capability. [verified: `http/mod.rs`,
  `credential_bridge.rs`;2026-10-24]

[decided: user/coordinator 2026-10-24; verified: `client_tokens.rs`,
`client_tokens/transport.rs`, `http/{mod,client_tokens,usermcp}.rs`,
`tools/usermcp.rs`]

Focused Linux verification at `738cbb03b9515a309ed015447c1297ed5f663073`:
`cargo test --release -p orgtree-engine --bin orgtree-engine client_tokens::`
passes **3/3** (1,201 unrelated tests filtered out). Actual router, middleware,
TCP keepalive and upgraded WebSockets run over a database-free synthetic
Engine fixture. They cover idle HTTP, partial MCP body, shared socket and
self-revoke closure; unrelated-client survival; restart validity; HTTP/MCP
administration; hash-only persistence; Unix0600; active limit and malformed
saved-state refusal. A controlled build omitting raw socket shutdown fails
with all four socket-drop observations false. The corrected source passes.

Compilation used one job, a6GiB builder limit, engine package opt0 and
dependencies opt1/noLTO/debug0/256codegen units. The first fixture dropped its
unserviced app-feed inbox too early; retaining the inbox keeps its real
WebSocket open without database work. The first green command then reused the
red Cargo artifact due to Docker-layer source timestamps; forcing a fresh
transport-source timestamp caused an actual recompile and the passing run.
Those partial attempts are not passing evidence. This slice has a Linux
compile/socket proof, not a newly packaged build or real-provider test.

The peer-extension follow-up is separately verified at
`bf747991b515e7d1541687164d21c90fe26e1d31`, based on integrated `cbb3013`.
Removing only the legacy peer insertion makes the bridge reject a legitimate
loopback synthetic release with503 instead of200 (one expected red failure).
Restored source passes **4/4** focused client-token tests, including that
bridge case, wrong-secret/named-token refusal and a synthetic non-loopback
peer refusal. The release targets an absent synthetic broker; no pipe,
provider, real credential or running broker is touched. Fresh Linux compile
passes under the same6GiB/job1 limits. Windows compilation remains a separate
combined-build check.

### Client labels and who is connected, 2026-11-13 (4.6.0)

USER 2026-11-11 18:56:17Z meba39d75fade ("Accept all 9", several people on one organization).
DECISIONS entry 103; contract: [remote-org](remote-org.md#several-people-on-one-organization).

- A client record may carry `label` (1 to 40 characters, no control characters): what other people
  see for that client. `PATCH /api/standalone/clients/{id} {"label": text | null}` sets or clears it
  (a full token; a viewer token cannot). Without one a client goes by the computer in
  "Orgtree desktop (<computer>)", else by its own name.
- `GET /api/standalone/clients` rows gain `label`, `connected`, `connected_since` and `last_seen_at`
  (since this engine started), and the answer gains `you`: `{"id", "name"}` (and `"on"`) of the token
  that asked, with the id `startup` for the bootstrap key. This replaces "List returns only active
  id/name/created_at" above. `orgtree_client_tokens` lists the same fields and sets no label.
- `standalone-clients.json` is version 3 only while some record has a label; without one it is
  written as version 2, so an older engine still reads it. A labelled version 2 file fails to load.
- `Registry::authenticate` returns the scope and the origin (`caller::Origin`). `http::guard` runs
  the request inside that origin; no header or body can set it. When a request presents the
  bootstrap key and a client's token, the client is the origin.

### Viewer-scoped client tokens, 2026-11-11 (4.5.12)

USER 2026-11-11 08:39:55Z m27cc41f6b6d1 "A: extend apps" and 08:56:16Z mbad040c63ccb "Accept all,
build it" (spec: orgtree-apps-make-a-read-only-remote-orgtree-vie, piece 1). DECISIONS entry 99.

- `standalone-clients.json` is version 2: each record may carry `scope` (`full`, the default for
  version 1 files, or `viewer`) and `org` (required for a viewer, absent for full). An unknown
  scope, a viewer without `org` or a full token with `org` fails to load. Version 1 loads as `full`
  and is rewritten as version 2 on the next change.
- `Registry::authenticate` returns `Option<Scope>`; the bootstrap key is `Full`. When a request
  presents two tokens (header and Bearer) the narrower scope wins. `http::guard` computes the scope
  once, before the language-server proxy and credential-bridge dispatch, and stores it as a request
  extension; the org socket reads it.
- `http/viewer.rs` holds `ALLOWED` (method plus route literal) and `DENIED_FOR_VIEWER`; the default
  is refuse. The test `every_route_is_classified_for_viewers` parses `router` and fails for a route
  in neither list. A refusal is 403 `{"detail":"this client token is read-only"}`, or
  `this viewer token's org no longer exists` when the bound org is gone. Both allowed and refused
  viewer requests log one line with the client id, the method and the route cut at
  `/api/<a>/<b>` (plus the fifth segment below `/api/orgs/{slug}`), never an id or a value
  (`viewer::log_line`; `Scope::Viewer` carries `org` and `client_id`). Create refuses an org that does not exist (404).
- `feed/viewer_gate.rs` filters a viewer's socket messages: `ping` passes; `subscribe` keeps only the
  `archived_all` and `archived_under` windows; `unsubscribe` passes; everything else (`watch`,
  `attract`, unknown, invalid JSON) is ignored and counted; the 20th closes with 1008.
