# Engine and storage

[Repository startup guide](../../AGENTS.md) · [All topics and entries](README.md)

Actors, bounded reads, transactions, migrations, logging and data contracts.

The engine log formatter always drops `tokio_postgres::query` records, including
forwarded `log` events. Their debug output includes raw SQL bind parameters and
can expose account secrets; the default warn filter alone is insufficient when
an operator overrides `ORGTREE_LOG`. See the [standalone account boundary](../rust-engine/STANDALONE-ENGINE.md#user-account-mcp-additions-2026-10-24).
[verified: `trace.rs`, synthetic user-MCP database canary; 2026-10-24]

Dead-letter feed/list totals use transactionally maintained per-recipient
open/dropped counts; partial recipient/id indexes serve the matching page
predicates. Completed/dropped mail history is retained without slowing default
refreshes. Migration0051 backfills once. See [reader contract and SQL proof](../rust-engine/dead-letter-readers.md).
[verified: `migrations/0051_dead_letter_readers.sql`, `domain/dead_letters.rs`, `feed/compute.rs`; 2026-10-21]

These attributed records were moved from the root guide at `22daffd`; they retain the original substance, dates, verification limits and replacements. They are source evidence, not a declaration that every historical state is current. Read the signed decisions/current source before changing behavior. Inline source paths remain relative to the repository root; Markdown links were rebased. Add current detailed guidance here; preserve replaced records in history and update the coverage destination when moving one.

<a id="e-de18dabbab8e1f0f"></a>

## What it is

Original section: Orgtree 4.0.0 (Rust engine): read this first. Source lines 3704–3704.

<!-- preserved:e-de18dabbab8e1f0f -->
**What it is**
<!-- /preserved:e-de18dabbab8e1f0f -->

<a id="e-8dce3c42844fb6c8"></a>

## Storage: one database orgtree_engine, schema ot, in the bundled PostgreSQL cluster;

Original section: Orgtree 4.0.0 (Rust engine): read this first. Source lines 3711–3714.

<!-- preserved:e-8dce3c42844fb6c8 -->
- Storage: one database `orgtree_engine`, schema `ot`, in the bundled PostgreSQL cluster;
  migrations are embedded in the binary (`engine/rs/orgtree-engine/migrations/`). At first start
  it imports the 3.2 per-org databases **read-only**; the old databases and files are never
  changed. [verified: `src/pg.rs`; PLAN §3, §8]
<!-- /preserved:e-8dce3c42844fb6c8 -->

A numbered migration never changes: the engine records each applied migration's checksum and
refuses to start when its text changed (`src/migrate.rs`, "checksum drift"). 0063 was edited after
it was numbered and stays as shipped (4.5.0 high D13). `tests/migration-checksums.test.mjs` pins
every registered migration in `migrations/pinned-checksums.txt`: a new migration adds its line, and
a fix goes forward in a new migration. `MIGRATIONS` applies in array order, so a fix may sit
around a shipped migration under a name that sorts between its neighbours (`0070_keep_panel_messages`
and `0071a_restore_panel_messages` around 0071, D14); the staged migration tests cut the list at
`name < "00NN"`, which relies on that order. [verified: `src/migrate.rs`; 2026-10-28]

Two lines that number migrations apart collide when one is merged into the other. What a release
carried keeps its number and its text; the migration no release carried takes the next free number
in the merge commit, with its pin. 2026-11-13: 4.6.0's `0086_user_origin` became `0088_user_origin`
behind 4.5.12's `0086_app_private_sites` and `0087_app_site_secrets`. Its additions are
`ADD COLUMN IF NOT EXISTS`, so a database that a 4.6.0 development build opened still upgrades: it
recorded the old name, and `migrate::run` asks only for the names it registers, so a recorded name
it no longer knows is left alone. [decided: coordinator 2026-11-13; verified: `src/migrate.rs`]

<a id="e-aad7fd24eb2bb4c0"></a>

## Engine log: one file per start, &lt;data&gt;\diagnostics\logs\&lt;start time&gt;.log, kept 30 days.

Original section: Orgtree 4.0.0 (Rust engine): read this first. Source lines 3731–3736.

<!-- preserved:e-aad7fd24eb2bb4c0 -->
- Engine log: one file per start, `<data>\diagnostics\logs\<start time>.log`, kept 30 days.
  Every line prefixes the emitting Tokio task as `T<id>`, or `T-` outside a task;
  this is read at emission, independent of inherited request/client/frame spans.
  [verified-from-source: 2026-10-07, `src/trace.rs`, Tokio 1.53.2 `task::try_id`;
  recorded-decision: user 2026-10-07 07:46Z, DECISIONS 34]
  [verified: `src/trace.rs`; decided: user, DECISIONS 34–36]
<!-- /preserved:e-aad7fd24eb2bb4c0 -->

Retention update (2026-12-13): `trace::prune` lowers `RETENTION_DAYS` from 30 to 14 and caps combined non-active owned engine logs (`.log.<32hex>.gz`, legacy `.log.<N>`, and closed prior-run `<start time>.log`) at `MAX_TOTAL_BYTES = 5 GiB` (`5 * 1024^3`), deleting oldest first with deterministic filename tie-breaking at startup, after each rollover, and on the daily sweep. `serve()` acquires `launch::RootLock` before calling `trace::init(&cfg, &lock)` (and drops the log guards before releasing the lock), so rejected same-root launches never open, rotate, or prune `diagnostics/logs`. `LogFile` omits `FILE_SHARE_DELETE` on Windows (and holds a shared `flock` on Unix), and `trace::prune` refuses to delete any session `.log` with an open handle (`share_mode(0)` `FileDispositionInfo` on Windows; non-blocking exclusive `try_lock` on Unix). The active `.log`, `codex-kills.log*`, directories/symlinks, and foreign files are never deleted or counted. [decided: user 2026-12-13 mfd1c101e33d1; verified: `src/main.rs`, `src/trace.rs`]

<a id="e-8a2c86f559551e4f"></a>

## Engine code rules

Original section: Orgtree 4.0.0 (Rust engine): read this first. Source lines 3957–3958.

<!-- preserved:e-8a2c86f559551e4f -->
**Engine code rules** [decided: user, DECISIONS 5, 34–36; verified: `engine/rs/orgtree-logged/src/lib.rs`,
`src/trace.rs`]
<!-- /preserved:e-8a2c86f559551e4f -->

<a id="e-8192a6f3da6dff13"></a>

## #[logged] on every engine method. Put #[logged] on each free function and inherent

Original section: Orgtree 4.0.0 (Rust engine): read this first. Source lines 3979–3984.

<!-- preserved:e-8192a6f3da6dff13 -->
- **`#[logged]` on every engine method.** Put `#[logged]` on each free function and inherent
  `impl` block; it logs every call with its arguments and its return value under one invocation id.
  Do not put it on an individual associated function inside an impl: that expands as a free
  function and fails to resolve its generated helper. [verified 2026-10-07: macro source, cargo check]
  Mark only extremely hot methods (per-token streaming, per-record feed rebuilding, tiny helpers)
  `#[nolog]`. Verbose logging is off by default in packaged builds and on in development builds.
<!-- /preserved:e-8192a6f3da6dff13 -->

Verbose logs may contain sensitive data by design (app content, private paths, transcripts); it helps debugging, so it is not a defect (user 2026-10-28 m7ad336de1604). Normal (non-verbose) logs should not carry it, and secrets stay `#[nolog]`. Streaming/display clipping (`convo::clip`) is also marked `#[nolog]` so thinking, assistant text and tool outputs stay out of verbose logs.
So the wire logger's REQUEST/RESPONSE lines show a request's route and its query parameter names with `****` values
in the normal log, and the whole query when verbose; `/api/markdown-image` and private Apps routes show the bare path in
both (`request_target_for_log`, `query_names_only` in `http/mod.rs`). The wire-privacy rig proofs match routes in the form
the mode logs.

Secret-bearing arguments must use `#[nolog]` or an opaque formatter, as for
`runtime::AgentMsg`. `AgentMsg`'s exhaustive Debug
formatter emits its static variant only: actor handler/send logging must never
serialize the nested provider/tool body before JSON redaction. A Debug formatter
is opaque only for a type without `Serialize`: the trace renders serializable
values as JSON first (`trace::show` L2 before L1), so logged
`runtime::prompt::Mail` arguments show their bodies (measured 2026-10-26). Direct JSON
arguments continue through `trace::Shown::json`; useful call/return diagnostics
remain enabled. See [WebSocket log verification](../rust-engine/websocket-watchdogs.md#tests).
[verified: `runtime/mod.rs`, `runtime/actor.rs`, `trace.rs`; 2026-10-22]

App file and import/export workers use `trace::private_app_blocking`: task-local
privacy on an async caller does not automatically reach blocking threads.
Establish the private scope inside the worker so nested logged path helpers and
manual events stay opaque, while ordinary worker diagnostics remain enabled.
See [App logging](../rust-engine/custom-apps.md).
[verified: `trace.rs`, `domain/apps/{file_access,file_scopes}.rs`, `tools/apps.rs`; 2026-10-26]

App content read back outside the private request (an app's mail, its docket
assignment notice, its named event's delivery) is omitted by value in the log
renderer: `trace::private_app_content` recognizes the stored row or `Mail` by its
provenance, so every logged function that receives it stays covered without its
own `#[nolog]`. Ordinary mail renders unchanged. See [App logging](../rust-engine/custom-apps.md).
[verified: `trace.rs`, `runtime/actor.rs::mail_of`; 2026-10-26]

<a id="e-50cc1d4e5597f3d3"></a>

## App registry locks and restore boundary: app migration 0005_app_feed.sql

Original section: Architecture. Source lines 4313–4320.

<!-- preserved:e-50cc1d4e5597f3d3 -->
- **App registry locks and restore boundary:** app migration `0005_app_feed.sql`
  owns the deferred registry revision update; lifecycle writers never acquire that
  singleton themselves. Existing restore tools handle legacy or individual org
  databases; a future app-database restore must change its incarnation with the
  engine stopped and the root owner lock held. See the
  [writer and restore inventory](../../docs/state-system/app-feed-writer-audit.md).
  [verified: `orgdb/lifecycle.py`, `orgdb/names.py`, `pg-custodian/src/backup.rs`;
  decided: step-6 addendum section 5; 2026-10-05]
<!-- /preserved:e-50cc1d4e5597f3d3 -->

## Hire preferences (2026-10-24)

`domain/ops.rs` carries `model_version`, `session`, `peer_mail` and `auto_cheap_compact` into the same scope inserted for a new hire, including superior insertion. These node-local preferences do not override its four inherited permission fields. Validate before insertion/warm: session kinds through `session_host`, cold-turn fields through `settings::cheap_compact`, model pins and selected-login Muse admission, and effort/speed against the pin. Hire/staff creation contracts expose these optional fields; restoration refuses creation-only overrides and retains saved preferences.

## Which computer a user action came through (2026-11-13, 4.6.0)

Every connected desktop is the user; the identities in the records stay `@user` and `"user"`. Beside them, a record of a user action stores `via`: the origin `http::guard` resolved from the token that authenticated the request (`caller.rs`), read with `caller::via()` or `caller::via_of(who)`. A new writer of a user action (mail from the user, an event whose actor is the user, a docket change by the user, an undo entry) stores it; a writer for an agent, the engine or an outside party never does. A reader for windows passes it on only when it is not null, beside the identity and never inside a typed event envelope; a reader for agents does not pass it on (decision 103: agents read "user"). See [several people on one organization](../rust-engine/remote-org.md#several-people-on-one-organization).
[decided: user 2026-11-11, decision 103; verified: `caller.rs`, `migrations/0088_user_origin.sql`, `feed/compute.rs`; 2026-11-13]

## A save says what it was based on (2026-11-13, 4.6.0)

A user save of something several people can edit takes `expect`: for each field it changes, the value the edit started from, as a window is shown it (`domain/expect.rs`). Compare under the lock the save writes under (`expect::differing`), write nothing when a field differs, and answer `expect::refusal(target, changed)`: a 409 with `code: "save_conflict"` and, per field, what is stored, who changed it and when. There is no force flag: "save anyway" is a new save based on what the refusal said is stored. Take `expect` out of the body before anything else reads it (`expect::take`, `expect::split`), so the recorded change never carries it. A save without `expect` is not checked, and the tree's `capabilities.expect` tells a window that the engine checks. A refusal with a code is a `domain::undo::Coded`; `http/error.rs` keeps its status and code on every route. Record what a save really changed, not what it was sent (`detail.changed` of a `scope` event), where the answer to "who changed this" is read from events. [docs/rust-engine/remote-org.md](../rust-engine/remote-org.md#the-save-that-would-replace-a-newer-change)
[decided: user 2026-11-11, decision 103; verified: `domain/expect.rs`, `http/nodes.rs`, `http/settings.rs`; 2026-11-13]

## A route is classified for a hosting desktop's members too (2026-11-13, 4.6.0)

A desktop may let other computers open some of its organizations through a second listener, the door (`remote_access/`). A connection accepted there is marked (`Connection::door`), and `http::guard` judges a marked connection by `remote_access::admit` alone: its own tokens (`<data>/remote-access.json`, hashes only), the API and nothing else, and the member route table. A route added to `http::router` goes into exactly one list of `remote_access/member.rs`, or `every_route_is_classified_for_members` fails: a route of an organization in `ORG` unless it reaches beyond the organization, anything else in `REFUSED` unless a computer that was let in must read it, and then its answer holds nothing of the owner's that a window has no use for (no e-mail address, no other organization). The table is workspace scoping and that filter courtesy privacy, not a security wall: a member is trusted with the hosting computer as an SSH sign-in is (user rulings 2026-11-14, decision 103's amendment). The viewer table (`http/viewer.rs`) and the route classes (`remote/routes.rs`) want the same route too. Never read the desktop token for a door request, never dispatch the language-server proxy or the credential bridge for one, and never relay one. [docs/rust-engine/remote-org.md](../rust-engine/remote-org.md#a-desktop-as-host), [what a reviewer needs](../rust-engine/remote-access-security.md)

An engine is recognised by its `installId` (`<data>/install.json`, `install_id.rs`) and by the process that answers (`X-Orgtree-Instance`), never by its data folder's path: two PCs with the same user name, or two containers, have the same path. A desktop makes a new id when its folder or its computer's name changed; a backup leaves the file out, so that a restored copy is not taken for the original. An engine older than 4.20.0 sends no id: compare the process then. [verified: `engine/rs/orgtree-engine/src/remote/mod.rs` `is_engine`, `remote/tests.rs`; decided: @coordinator-opus 2026-12-29]

Invite files (`invites/`, [orgtree-invites.md](../rust-engine/orgtree-invites.md)) are kept in `orgtree-invites.json`, not in `remote-access.json`: an engine that doesn't know a field of that file refuses it as a whole and lets nobody in. The two requests without a token (`Scope::Stranger`) are POSTs, refuse an `Origin`, and count an unknown invite like a wrong token; their bodies stay out of the log (`quiet_body`). A new route that carries a code belongs there too. [verified: `invites/api.rs`, `http/mod.rs`; decided: user 2026-12-29]

Full access to a desktop is `remote-access-full.json` beside the registry (`remote_access/full.rs`), for the same reason: an older engine never reads it, so a computer has less there and never more. A new app-wide route is refused to a computer with full access until it is written into `FULL` or `NEVER` (`remote_access/member.rs`); who may come in, tokens, invites and connections to other engines are always `NEVER`. [decided: user 2026-12-29 mefb2185db2f6, @coordinator-opus the same day; verified: `invites/tests.rs`]
[decided: user 2026-11-11, decision 103; verified: `remote_access/mod.rs`, `remote_access/member.rs`, `http/mod.rs`; 2026-11-13]

## A registry file's replace is asked again in one place (2026-11-13, 4.6.0)

The registries kept in files (`client_tokens`, `live_feed/tokens`, `remote/store`, `remote_access/registry`) write a temporary file and move it over the old one with `client_tokens::replace`. On Windows a scanner or the indexer can hold the file for a moment and the move is refused, so `replace` asks again by itself: five more times, after 15, 30, 45, 60 and 75 ms, and then the save is given up. Each of these saves runs under its registry's lock, and `client_tokens::Registry::authenticate` takes that lock for every request with a client token. So nothing asks again around a call of `replace`. 4.5.12 did that in `Registry::persist` and 4.6.0 put the loop inside `replace`; merged, a save that stayed refused asked 36 times and held the lock for 1.6 s. `a_refused_save_gives_up_after_one_round_and_frees_the_lock` holds it to one round.
[decided: coordinator 2026-11-13; verified: `client_tokens.rs`, `client_tokens/tests.rs`; 2026-11-13]

## Backups (2026-12-29)

- **`backup/` and the helper `engine/rs/orgtree-backup` save the data folder while it is in use.** Database files are always read in full, files are asked for their own size and date, and only the run's last snapshot makes a backup. Rules and why: [backups](../rust-engine/backups.md). [verified: `backup/*.rs`, `orgtree-backup/tests/helper.rs`; 2026-12-29]

## Temp folders (2026-12-31)

- **A top-level `temp` in a working or shared folder is thrown away: name and place alone decide.** Deleting moves it aside first and never follows a link; the desktop's data move has the same rule in TypeScript (`isTempFolderPath`), so change both. [temp folders](../rust-engine/temp-folders.md). [decided: user 2026-12-31 mde0aee2a55dc; verified: `temp_folders.rs`, `main/datalocation.ts`; 2026-12-31]

## Moved from AGENTS.md (2026-11-25)

These entries were moved verbatim from the root AGENTS.md to keep it under its size cap; AGENTS.md keeps a summary and a pointer here.

- **Retry conflicted writes only through `ops::conflict_retry`** (`conflict_retry_when` for custom conflict tests like account removal's 55P03). Up to `CONFLICT_ATTEMPTS` (10) tries after full-jitter exponential backoff (20..1280 ms) and rollback; the last try refuses (`UserError::Conflict`). SERIALIZABLE topology ops conflict by design (fixed 20/40/60 ms retries left 7/22 concurrent retires failing, 2026-10-22, `tools/rig/proofs/retire-concurrent.mjs`). [verified: `domain/{ops,audiences,undo,account_removal}.rs`; 2026-10-22]
