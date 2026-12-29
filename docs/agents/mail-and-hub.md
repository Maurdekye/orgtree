# Mail and hub

## Multi-hub receiver fixtures (2026-12-20)

The original private fixtures at `811e84f` exercise the engine below the
verified-copy boundary with Mail hub `1c1894a8`. The separate payload
integration uses the private `c6b8d2d` gitlink. Until "Live receiver" below
the engine did not advertise receiver support or send redundant copies. A remote envelope or a
reported third-party route alone never establishes local custody.

- In `net/receiver.rs`, the fixture supplies a validated direct copy. Migration
  0109 records the first anchor per org and message ID. Its sender, recipient,
  owners, thread incarnation and digest must agree across copies. Legacy
  associations and conflicts grant no new receipt rights. Each direct holder
  records its local hub ID, address, instance UUID, attachment handles and
  separate delivery and read obligations.
- Admission serializes on the existing org inbox lock. Only one staged job
  publishes to that inbox and its agents. Check current membership and the
  thread before publication, verify attachment bytes, and commit the
  publication and receipt debt together. A new holder learns an existing
  read without another queue entry or wake. A failed hub retries separately.
- The first ID lookup is only a shortcut. Recheck publication and lockdown
  storage under the admission lock. A rejected inline copy gets a poll ACK
  only. Run phone setup after the winning commit and before explicit wakes,
  outside the transaction, using the body before reply quotes are stripped.
- Capture the hub instance UUID and recipient owner with a cancellation
  request. A delayed poll from a replaced identity cannot withdraw a copy.
  What a verified session says goes to `ot.net_unsent` (see "One hub's
  unsend" below). Only legacy mail uses `cancel_seen` or its slot-only
  in-memory cache to decide a read, and `cancel_seen_routes` is only for the
  offline fixtures.
- Claim eligible holders concurrently under the existing three-second limit,
  outside the transaction. If one of them records the read, the message is read
  and stays, though another says it was taken back. If none does and one says
  so, the agent doesn't get it. Without cancellation retain the normal
  availability rule.
  Sender settlement and recovery of additional holders remain future work.
- `net/receiver_tests.rs` pins the two canonical vectors from Mail hub
  `08f855aa4760e92146f896c23ac043f791f36d01:docs/routing-wire-v1.json`.
  Use only the disposable `orginbox_queue_fixture` PostgreSQL database,
  private test root, two loopback hubs and inert actors. The fixture drops
  and recreates the test schema. Its local digest projection is for these
  vectors only. These tests give no evidence of live signature negotiation.

### A mail hub's short name in feed mentions (2026-12-29)

- **The rules live in one place each**: the engine's `domain/hub_names.rs`, the client library's `feed_ref.rs` and the
  desktop's `feedrefs.ts`, pinned by one shared fixture (`testdata/feed-mention-fixture.json`, a byte copy: change it
  through its owner). A hub announces `slug` and `former_slugs` in `/healthz`; the engine never makes one up.
  [decided: user 2026-12-29 m401ae3d69933, m647a62b60b8a]
- **A hub that is down keeps its names** (`net.hub_names`, saved in `ot.orgs.net -> 'hub_names'`). Without that, a
  mention would change with a connection, and a name that two hubs share would silently mean the one that is up.
  A hub that never answered is `unknown`, never "without a short name": our own mentions then carry digits, and a short
  name alone is refused with that hub's name. Turned-off hubs count too. The computer's own hub counts once the
  organization was on it.
- **Forwarded text is judged by its original author**, not by who forwarded it or which hub carried it.
- **A tool call is read as the org's own text.** So a short name in someone else's text whose writer isn't on that hub
  gets a line below it wherever an agent reads it: a delivery, a digest, an inbox read, a feed read
  (`hub_names::note`). The stored text is never changed, and the desktop does its own check.
- **This computer's hub** is always given a name: the user's, else the computer's with `HUB_NAME_FROM=computer`, which
  the hub never tells others in delivery details. `HUB_SLUG` only when the user set one (`mailhub::name_env`).

### Live receiver and sending through several hubs (2026-12-22, 4.15.0 alpha)

Everything here depends on the hub: a Mail hub before 2.12.0, or a 2.12 one with
`HUB_MULTIHUB=0`, advertises none of it, and an organization on such a hub
sends and receives exactly as before.

- **This computer's hub always offers it** (`mailhub.rs`). Whether to use several
  hubs is the sending app's choice, so there is no setting. What 4.15 to 4.17
  saved for their switch (`multihub` in `mailhub-hosting.json`) is dropped,
  whatever it says. The engine passes no `HUB_MULTIHUB` and removes an inherited
  one: Mail hub 2.12 still reads it and is on without it. The build recipes here
  are plain `cargo build --release`, so while the pinned hub has a `multihub`
  feature it must be a default one (`tests/mailhub-multihub-feature.test.mjs`).
  [decided: user 2026-12-25 m354c72a72417, m6375615f9f38; replaces the switch of
  2026-12-22 m63f8e2d31af7]

- **The hub's key** (`net/payload/live.rs`, migration 0110). The first time an
  organization is connected to a hub instance that offers copies, the engine
  remembers the signing key from that hub's own `/healthz` answer. No message,
  receipt or other hub ever supplies one. A later key is accepted only when the
  remembered key signed it. Otherwise the saved key stays, the change is logged
  and that hub's mail is ordinary single-hub mail. Removing the hub from the
  organization and saving forgets its keys. `accepted` keeps how the first key
  was taken, for a comparison by hand later. [decided: @coordinator-opus
  2026-12-21 m7d8731b3f91a, on the approved routing design]
- **Mail keeps flowing.** The poller takes a marked copy down the verified path
  only when the hub has a session and the proof holds up
  (`payload::live::verifiable`). Anything else goes through `deliver_inbound`,
  where the message ID still keeps it to one entry.
- **Who can be reached** (`net/payload/routes.rs`). With each poll the
  organization shows a random routing number (`ot.net_route_ids`, never
  exported or logged, renewed when its hub identity changes) and asks which
  devices of its contacts the hub reaches. The answers live in memory only and
  go with the session. Which contacts have a device on which hub is stored
  (below).
- **Sending** (`net/legs.rs`, migration 0111). The shared planner picks the
  fewest hubs that reach every known device. One hub: an ordinary message
  through that hub. Several: one row per hub in `ot.net_sent_legs`, each with
  the exact request, written before anything is sent. The message is sent when
  the first hub accepts it. A leg that fails is repeated by itself with the
  same request, for up to seven days. When every leg has its outcome, each hub
  that has the message gets the full list of receipts. If every hub refuses the
  copies, the message goes once more through one hub under the same ID.
- **A hub that is down** (`net/payload/routes.rs`, migration 0113). Losing a
  connection says nothing about who is on that hub. What it last said counts for
  30 days, and for 5 minutes after its first answer when it is back, because a
  restarted hub shows nobody as open until each device asks it again. A hub that
  says how long it has listened (`listening_ms` in its answer) shortens the 5
  minutes by that time, so one that ran for 5 minutes or more is believed at its
  first answer; a device it names as closed keeps its copy either way. The rule
  is the shared module's, and a hub that doesn't say is waited for as before. A device only that
  hub reached gets its copy when the hub is back (`net_sent_legs.owed`); the
  message is sent with the first hub that is there. While every hub is
  away, a message waits, and then up to 30 seconds more until the first one that
  is back is known again: sent sooner, it could go through that hub alone. The
  rules are in the shared crate (`orgtree_mailhub_routing::sender`), the same as
  Hubchat's. [decided: @coordinator-opus 2026-12-22 mf71c73b42e98, mfcdee94036de]
- **A restart while a hub is down** (`ot.net_contact_hubs`, migration 0116). Per
  organization, hub and contact owner the engine stores that there was a device,
  and whether one was an old app; never a device's name or how many there are.
  Read before the first message of a run, it counts like what a hub said before
  its connection was lost. A row goes when the hub no longer names the contact,
  when the hub leaves the organization's list, and after 30 days without being
  seen. It replaces the earlier rule that this stays in memory only: 32 of 120
  messages missed a device that way. [decided: @coordinator-opus 2026-12-22
  m4b7290eb4130, md80cba4b906f]
  The contact's address is stored too (migration 0117), so a message right
  after a start knows who it is for before any hub has given its list
  (`routes::contact`). A message to a contact stored there waits while no
  connected hub reaches them, without a limit, and is never sent through a hub
  picked blindly (`net::drain`). A connected hub whose list names them takes it,
  also one that wasn't stored; the stored ones are owed theirs. With one hub, or
  a contact nothing is stored of, it goes as ever. [decided: @coordinator-opus
  2026-12-23 me82868166b36]
  A hub that answers that it doesn't know the contact (422, "no org registered
  as") can't have the message, so the message is no longer tied to it. It then
  waits for a connected hub that lists them, and is planned again. Its files are
  uploaded to the hubs it takes then (`transfers::unbind`, `ready_for`). A thread
  message still goes only where its thread is: if a hub that lists the contact
  doesn't have the thread, it is owed a copy of it first
  (`thread_owed::written`). If that hub can't take one, the message waits. Only
  a file that is on a hub and not here stays tied. [decided: @coordinator-opus
  2026-12-23 m816fe6db49f8; files and threads 4.15.1, USER 2026-12-23
  m45c0c25e3600]
- **A hub that is connected without a valid session** for more than 30 seconds
  counts as one that is down: it is owed a copy.
- **Every organization has its session before it is polled for**
  (`payload::live::ready`). All organizations on one hub share a poll. One
  polled for without its session looks like an old app to that hub for 90
  seconds, and until then its own messages take one hub only. So each one's
  health answer is read and its session opened first, also after a lost
  connection. One that isn't ready is left out and tried again every second,
  while the others go on over HTTP. After 30 seconds it is polled for as an
  ordinary one, because its mail must arrive. A refused key and a hub that
  offers no copies are polled as before, without waiting. [decided:
  @coordinator-opus 2026-12-22 m0732da0e22da]
- **One hub's unsend counts for every hub** (`receiver::cancel`,
  `ot.net_unsent`, migration 0118). What a hub says over its verified session
  removes the unread message with all its copies, also one that is still being
  downloaded. The ID is kept without a time limit, so a copy that comes later is
  acknowledged and dropped, also after a restart, also when the unsend was heard
  before any copy, and also as an ordinary message. A message an agent has read
  stays, and a hub whose copy comes later is told that it was read, so the
  sender's app can say "Already read". Ordinary copies go too, also those of
  another hub. If a hub's own message under that ID is a different one, verified
  or ordinary from another sender (`ot.net_receive_conflicts`), its unsend
  changes nothing. An
  unsend isn't signed by the sender: whoever runs one of the hubs could remove
  unread messages that other hubs carry too. The user was told and chose this.
  Known limit: if Orgtree reaches only the hub that hasn't heard of the unsend,
  the agent can still read the message. [decided: USER 2026-12-23 m45c0c25e3600
  and m8adb7aaa0ad0; replaces the 60-second wait of m0b2c4c73f5f6]
- **One hub never holds up another.** What is due is chosen from the hubs that can
  be asked now, each hub is asked side by side with the others, and a hub that
  gave no answer is not asked for the rest of that pass (`legs::drain`,
  `thread_owed::drain`). If the hub that is there refuses the copy, the message
  goes as an ordinary one, and hubs that are down get their copies afterwards.
- **A closed device.** A hub names the devices of the last 30 days that aren't
  shown as open in a list of their own (`closed`, and `closed_legacy` when it
  can't name one: an old app, or a device not seen since the hub was updated).
  Closed and Invisible look the same there. Every hub that names one which no
  chosen hub has open, or that can't name one, also gets a copy. It never makes another hub unnecessary, because the
  device may have left that hub for good. Those hubs come after the ones where
  somebody is, also for files. With an old app closed on two hubs, that app may
  show the message twice: better than another device missing it. [decided:
  @coordinator-opus 2026-12-22 m911d5642affa, m1768d526ef38, mff7e01460a44]
- **A hub that goes silent** (`legs::stand_in`). When one hub is enough but
  another could take over, a text goes as a copy whose plan has room for one
  more hub. If its hub gives no clear answer within 10 seconds, or is gone, the
  message also goes through the smallest set of others that reaches the contact.
  The silent hub is asked again. Hubs are added only while no hub has the message,
  and it is settled only while no leg is open: one transaction on the rows of
  `ot.net_sent_legs`. Which browsers a hub alerts is worked out at every try. A
  message with files, or one an old app could show twice, waits for its hub.
  [decided: @coordinator-opus 2026-12-22, docket
  multi-hub-a-message-waits-when-its-only-chosen-h]
- **A hub that names no devices** (an older one, or one with several hubs turned
  off) takes a message alone or not at all. When the contact's latest message in
  the conversation came through it (`Way::wrote_here`; main conversation and each
  thread for themselves, never our own messages) and they are online there, the
  answer goes back through it: their app chose it for their devices. The rule is
  the hub contract's (multi-hub-v1.md, end of section 3). The rest of that section
  is about the sender's own other devices. An organization has none, so otherwise
  the choice is as before, also when the contact is online only on such a hub.
- **A new thread** is made first on the hub a message would take, and the
  typing signal goes through every hub it would take now (`threads::hubs_now`).
  While a call is written these are asked again every 5 seconds. What the message
  quotes and carries isn't known there, so in rare cases it takes another hub.
- **Threads** made here are put on every shared multi-hub hub, and a close or
  reopen is repeated on a hub that was down (`net/thread_owed.rs`, migration
  0112; [hub-threads.md](../rust-engine/hub-threads.md) section 17).
- **Sending files** (`net/legs.rs`, `net/transfers.rs`, migration 0114). Each
  chosen hub gets its own upload (`ot.net_leg_files`); its leg is sent once that
  hub has every file. `ot.net_transfers` stays the one entry per file that people
  see and control, and shows how far the first hub is. The files are hashed off
  the send pass, because the signed content names each file's size, hash and
  stored name (`wire::file_name`). Up to 8 MB together go to every hub at once.
  A larger message goes first to the hub that reaches the most devices; the
  others get it after it is sent, one file at a time. A hub whose
  `max_message_bytes` is too small is left out. A hub that refuses an upload or
  is full (507) counts as refused, and no other hub is looked for (first
  version). A file can be held or removed until the first hub is asked to take
  the message (`net_sent_legs.asked`).
- **Receiving files** (`payload::receive`, `net/incoming.rs`). A verified copy's
  files are never fetched in the poll: a large one would hold up all mail from
  that hub. The hub signed each file's size and hash, and the transfer worker
  checks the bytes before the message is shown. A second hub's copy with the
  same signed content downloads nothing. When a hub can't give a file, or can't
  be asked for 15 seconds, the next hub that has the message is used, from zero
  (`receiver::next_holder`). Each hub is tried once until somebody retries.
  [decided: @coordinator-opus 2026-12-22 m8170f74a07ff, m3945940e69a8]
- **Several hubs are not used** when a file is only on a hub (a forward), when the contact is
  somebody else on one of the hubs, when an older app that may show a message
  twice is reachable on more than one of them, or when the hubs have not said
  which of them notifies each browser.

[source: the files named above; tests `net/legs_tests.rs` and the last four in
`net/receiver_tests.rs`]

### Preparing the negotiated receiver (2026-12-20, private)

Run `node tools/check-receiver-text.mjs` from the repo root. It reads the
synthetic org and peer in `net/cancel_recipient_tests.rs` and the public
fixtures in `net/receiver-text-v1.json` and `net/receiver-files-v1.json`.
Ephemeral test signers produced the eight facts. Only their public keys
are retained. The checker verifies the frozen fact and rotation from
`08f855a`, four content digests and two holders per message. It checks
that a preview, a same-size change, a wrong opaque ID slot and the other
holder's key fail. This is an offline fixture check. The engine and a hub
have not run this exchange.

**Fixture recipe.** Set up two isolated hubs with the UUIDs and independent
pins from `config.pins` in array order. Supply `config.from` and `config.to`
as roster evidence. Keep this setup separate from the network payload.
For each case concatenate `recipe.repeat` exactly `recipe.count` times and
append `suffix` with no line ending changes. Serve the full UTF-8 bytes at
the authenticated message body GET. The last scalar of the 65,537-byte
body straddles a 64 KiB chunk boundary.

- Start each simulated poll message with `envelope`. Add its `body_bytes`,
  the first 20,000 Unicode scalars as `body` followed by the hub's
  `continues_line(body_bytes)`, and `received_at` from that copy's
  `fact.accepted_at`. Both texts exceed the poll character limit.
  For sync/history the 65,536-byte main message instead arrives whole
  without `body_bytes`. The larger message arrives with its plain prefix
  and byte count. Both are text submissions with no uploaded parts.
- Add the copy's `thread_ref` when present. Preload refs 42 and 83 as
  belonging to one verified incarnation. Require the echoed `thread_id`
  to match the named thread and hash null in that slot. Preserve the
  main message's opaque ID. Set `route_facts` to generation `"1"`,
  `settled: false` and a `facts` array containing only that hub's
  `fact`. A carried fact cannot authorize a second holder.
- Exercise both arrival orders and restart with a partial download.
  Expected results are one inbox row, one wake, independent receipts
  and the original bytes. For the larger body keep the existing
  `message.txt` presentation and derive the displayed prefix from
  verified bytes. Repeat with a changed final byte, a replaced hub, a
  reused thread name and a cancellation during the GET. No rejected
  copy should deliver, notify or overwrite a surviving copy.

**File cases.** Use the file fixture's own two pins in a separate world.
Start from the text case and copy at the corresponding indexes. Keep
the owners, conversation, local references, name and times. Replace
the message and fact IDs with the sample ID, both content digests with
the sample digest, the fact's hub and key version with the local pin's
values and its signature with the local holder's signature. Populate
`attachments` in `sample.files` order. Each number indexes `payloads`.
Pair it with the holder's handle at that position as `id`. Keep the
stored name and derive `bytes` and `sha256` from the decoded binary.

- `files-main` has an empty body and no `body_bytes`. Serve its binary
  attachment even though the message has no text.
- `mixed-named` uses the larger text case. Download zero is the body.
  Downloads one through four correspond to attachment positions zero
  through three. A real file named `message.txt` remains distinct from
  the generated long-body file. Preserve the zero-byte file and both
  occurrences of the binary file. One holder uses three distinct handles
  and the other uses four. Local handles never enter the content digest.
  On a holder switch after partial download, resolve new locators and
  revalidate the complete bytes before publication. Check that missing,
  reordered or changed files prevent custody even after a successful
  body GET. These are expectations for the future integration run.

**Requirements at the fixture baseline.** The private adapter below uses
the reviewed shared client and server. Activation remains separate.

1. On both HTTP and stream paths capture the per-org authenticated poll
   identity before dispatch. Validate negotiated raw JSON before conversion
   to a map. Distinguish genuine legacy mail from incomplete routed input
   before the ID-only shortcut in `net.rs::deliver_inbound`. Fail closed
   on ambiguous proof. Never let another slug in a batch supply evidence.
2. Require the configured connection's negotiated copy and fact support,
   independently enrolled UUID and key, verified owners and local thread
   catalog. Check key history and endorsed forward rotation. Suspend use
   of a changed key or unconfirmed alias, including withdrawals and receipt
   retries. Scope delayed work to the original org, owner and instance.
3. Check the direct signature and fetch the complete body outside the
   admission lock. Enforce declared length, configured limits and strict
   UTF-8 without NUL. Hash exact bytes with the shared content projection.
   In `net/incoming.rs`, a body download is separate from numbered file
   descriptors. Keep its own index and validate completed bytes on resume.
   The original fixture path rejects `body_bytes` and strips it at staging.
   Lifting that guard alone would lose the body or index the wrong file.
4. Keep incomplete evidence out of `ot.net_received`. Either leave the
   poll unacknowledged or first persist a bounded, recoverable per-holder
   pending record. Recheck identity, cancellation, inbox policy and
   incarnation under admission before promotion. Retain original signed
   facts separately from mutable outcomes. On a cancelled sender copy,
   metadata recovery can update an existing record only. It cannot create
   an inbox entry, wake an agent or settle an incomplete plan.

[verified: Mail hub `08f855a` docs/multi-hub-v1.md §§1,4–5 and
`487c76f` hub/src/api/{mail,copies,retention}.rs, Orgtree `811e84f`
net/{receiver,cancels,incoming,stream}.rs and net.rs, 2026-12-20]

### Private payload adapter (source only, 2026-12-20)

This branch uses Mail hub `e23574b` plus its client change `c6b8d2d`.
Only the transport-independent routing crate is a dependency. The engine
retains its own HTTP, WebSocket and credential handling. Keep the submodule
at the recorded gitlink when compiling the engine. Use a separate checkout
for the earlier isolated inline test and its original gitlink.

- Both poll transports parse the original JSON with duplicate detection.
  Dispatch checks for a copy marker before the legacy ID shortcut. A marker
  without proof or without an independently confirmed session leaves the
  message at the hub. A normal legacy attachment can lack a checksum.
- Only `net/payload::bind_fixture` in test builds can establish a session.
  The harness must provide an independent key, the credential fingerprint,
  a byte ceiling and an authenticated raw health answer for the specific
  endpoint. Both feature flags are required. The reviewed server keeps
  advertisement off. Substituting synthetic flags in a test would give
  no evidence of real negotiation. Pin history is confined to that run.
- The local signature covers the UUID, accepted time, owners, ID and
  content digest. Require both roster identities. Named mail also requires
  the current local thread reference and peer owner. Long text uses a
  validated UTF-8 stream and its own file position. Compare the ordered
  stored names, lengths and hashes, including repeated entries. Check
  actual bytes before admission and again on the publication path.
- The JSON column `ot.net_received_holders.files` holds a tagged direct
  fact, body hash and holder-specific projected envelope. Only the old
  tests may use bare arrays or null. The initial job adopts synced parts
  in its existing transfer directory. A replacement job starts fresh from
  that holder's locators and verifies every part. Absent trust stalls it.
  The session is checked again under org admission before publication.
- An unverified set-aside stays at the hub without a download or ACK.
  A concurrent policy change after staging still goes through lockdown.
  Interrupted work before database adoption may leave private files.
  Preserve them when a commit outcome is uncertain. Crash cleanup,
  durable enrollment, cancellation during long transfers, metadata
  recovery, operational limits and live interoperability require separate
  verification before any rollout.

[source: `net/{payload,receiver,incoming,stream}`, `net.rs`,
`domain/orginbox.rs`, Mail hub `c6b8d2d` client/routing/src/wire.rs]

## Graceful shutdown offline presence signal (2026-12-15, 4.13.0)

USER 2026-12-15 `mcdde184744a3` (@ticket:orgtree/orgs-go-offline-on-hubchat-at-once-when-orgtree-s): on a graceful Orgtree shutdown (desktop quit, restart/stop, updater/installer, `install_stop`, boot host/service stop, Unix signals, and Windows standalone `Ctrl+C`/`Ctrl+Break`/`CTRL_CLOSE`/`CTRL_SHUTDOWN`), orgs go offline immediately on Hubchat instead of waiting out the hub's 10 s hang-up grace (or 90 s presence window after a trailing poll/pass).

- **Wire & hub capability (`net/presence.rs::Features.offline`, Mail hub 2.10.1 `POST /api/offline`):** `/healthz` advertises `"offline"`. Older hubs without `"offline"` receive zero extra traffic and keep their existing timeout.
- **Engine shutdown (`net.rs::shutdown`, `net.rs::start`, `main.rs`):** `net::start` selects `pass(&eng)` against `eng.shutdown.cancelled()` so no trailing pass call can mark orgs seen again during shutdown. `main.rs` runs `tokio::join!(runtime::shutdown(&engine), net::shutdown(&engine))` before `mailhub::stop(&engine)`. `net::shutdown` immediately cancels all active hub pollers, skips safe-start/`ORGTREE_NET_OFFLINE=1`/rig-external/backed-off/token-held/non-`"offline"` hubs, and sends one batched `POST /api/offline` (space-separated `X-Org-Auth`, plus `X-Hub-Token` via `transport::send_for`) per eligible hub in parallel, strictly capped at `SHUTDOWN_OFFLINE_TIMEOUT` (1.5 s) with all errors ignored so shutdown is never delayed.
- **Tests:** `net::offline_tests` (synthetic loopback hubs only; zero live hub writes).

## Which hub a plain message takes (2026-12-08, 4.10.x)

- **Replies (2026-12-20).** For an unpinned main-chat reply the drain uses the first quoted network ID to look up the actual incoming hub for the same org, contact and main conversation. Prefer it when connected, registered, listing that contact and clear of backoff and token holds. Otherwise use the usual rule below. The agent handling the mailbox does not affect this choice. A named thread with neither inbound history nor a transfer pin can prefer the latest main-chat inbound hub among its own holders. No fallback creates a thread, changes its reference or sends a thread post to main. See `net/drain_tests.rs`. [verified: `net.rs`, `net/threads.rs`]
- **Default rule (`net.rs::pick_hub` -> `choose_hub`):** among the org's enabled hubs, in the org's order: a CONNECTED hub whose cached roster holds the peer; else any hub whose roster holds it (the message waits for a hub that can reach the peer rather than going where the peer is unknown); else a connected hub; else the first. The drain calls it on every pass, so a queued plain row moves to another hub as soon as the first one drops and comes back when it returns.
- **Users:** plain sends from the outgoing drain (`drain`, `(None, None)` rows), typing signals (`net/typing.rs`) when nothing is known of the contact's devices, and `attachment_limit`. Rows pinned to a hub and thread messages (`threads::hub_for`) keep their own choice; thread creation (`threads::hub_to_create`) asks the hub a message would take first (`hubs_now`) and then every other connected hub that lists the contact.
- **Why:** before, a hub listed first whose cached roster still held the peer won even while unreachable, and the row was only stamped "hub not reachable yet — …; retrying". On 2026-12-08 a Windows Update restart of primordial-hub's laptop held all of primordial-engine's mail to the user for 30+ minutes although pendragon (connected) also listed the user (@ticket:orgtree/mail-from-primordial-engine-stops-reaching-the-u). Tests: `net/pick_hub_tests.rs` (pure unit, no DB).
- **Workaround on older engines:** switch the unreachable hub's "Connection enabled" off in the org's Connections tab (disabled hubs leave `Part.hubs`); plain mail then goes through the other hub, thread messages for threads on the disabled hub wait, and switching it back on undoes it.

## Message reactions (4.10.0)

USER 2026-12-06 `m62b53813625d` (hub has no first-reaction logic; Orgtree infers first reaction), `ma0f35a53d38d` (user-authored mail reactions stay passive), `mbe788b12d853` + `m7e1199ae5380` (per-org `reaction_wake` setting: `"never"` / `"first"` [default] / `"always"`, removals never wake), `md912a2480367` (Q1-A `/healthz` `"reactions"` gate, Q2-A any canonical Unicode emoji, Q3-A multi-emoji 10/actor & 20/msg, Q5-A read-only org mailbox clicks, Q7-A org hub address ref-counted on wire), `ma51b02ef0fa9` (approved `REACTIONS` guidance). Docket: `reactions-part-2-orgtree-4-10-0-engine-orgtree-r`.

**Where the rules live (internal + Mail hub 2.9.0 wire sync):**
- `migrations/0100_mail_reactions.sql`: `ot.mail_reactions` (local + cross-org + synced `@net:` reactions), `ot.net_hub_reactions` (per-hub state for lossless multi-hub union), `ot.mail_reaction_state` (monotonic `first_woken_at` latch), `ot.mail_reaction_notices` (bounded passive net-delta queue with `claimed_turn` + `delivered_turn`), `ot.net_reaction_cursors`, `ot.net_pending_reactions`, and partial index `mail_pending_reaction_target`.
- `domain/reactions/emoji.rs`: pure-Rust single-emoji validator & canonicalizer (`<= 32` scalars, `<= 64` UTF-8 bytes, inserts `FE0F` on non-default emoji presentation, rejects plain text/multi-emoji/shortcodes). `domain/reactions_tests.rs::bundled_emoji_table_entries_all_pass_validator` verifies every base entry and skin-tone variant (3,521 canonical emoji) in the desktop's offline Unicode 16.0 + CLDR 46 table (`apps/desktop/renderer/src/canvas/emojiData.ts`, `Unicode-3.0`, surfaced via `+` -> `EmojiPicker.tsx` on `.react-picker` and `.ctxmenu-react-strip`, sharing `canonicalizeSingleEmoji` 1:1 with `emoji.rs` so literal single-emoji search preserves exact canonical values including toned and mixed-tone sequences regardless of saved skin tone). Flag rendering on Windows (where `Segoe UI Emoji` lacks flag glyphs) uses the bundled offline COLRv0/CPAL WOFF2 subset `apps/desktop/renderer/src/assets/TwemojiCountryFlags.woff2` (102,492 B, Twemoji v17.0.3 `CC-BY-4.0`, attributed in `THIRD_PARTY_NOTICES.md`), declared in `flagfont.css` with `unicode-range: U+1F1E6-1F1FF, U+1F3F4, U+E0061-E007A, U+E007F` so it lazy-loads locally only when a flag renders and sits first in `--emoji`, `--sans`, and `--mono`.
- `domain/reactions.rs`: single write/read authority (`agent_react`, `user_react`, `apply_hub_reaction_page`, `revert_outbound_add`, `list_for_target`, `attach_to_mail_entries`, `attach_to_org_inbox_entries`, `claim_notices_for_turn`, `claim_notices`, `preview_notices`, `acknowledge_notices`, `release_claimed_notices`, `recover_claimed_notices`, `recover_claimed_notices_for_turns`, `wake_mode`). Each delivered passive reaction-change notice line also emits one `kind = "reaction"` transcript card (`Changed reaction: ...` / `Removed reaction ...`, `notice: false`, no synthetic `id`, same `reply_to` quote) written into `convo` only after turn send succeeds (USER 2026-12-07 `m7b3bc78d2725`).
- `net/reactions.rs`, `net/presence.rs`, `net/stream.rs`, `net.rs`: `/healthz` `"reactions"` capability flag (Q1-A; older hubs receive byte-identical polls and `orgtree_react` refuses cleanly naming the hub), opt-in `"reactions"` map on `POST /api/poll` & `/api/stream` `poll` frames (applied strictly AFTER inbound messages), atomic cursor + multi-hub union commit with silent multi-page upgrade bootstrap (`boot:<cursor>`), ref-counted `ot.net_pending_reactions` outbound drain (`POST /api/reactions` with `X-Org-Auth`, race-safe `DELETE ... WHERE id=$1 AND op=$2`, `429 Retry-After`, terminal `403`/`404`/`422` drop + local revert). On any hub version change in `set_roster` (without disconnect), Orgtree immediately invalidates cached hub feature flags (`presence.features`, `blocking_feature`, `lockdown_feature`, `pictures.supported`) before publishing the new version, synchronizing reads, invalidations, and `/healthz` publications with a generation counter under one mutex so pre-invalidation `/healthz` responses can never publish or be read after invalidation, resets poller `wait = 0`, and kicks the network pass (cold-start first-seen matching version stays cached while still advancing the generation counter to fence earlier overlapping `/healthz` reads; `stream.rs` also re-probes `/healthz` on WS `1012`).
- `tools/defs.rs` & `tools/mailtools.rs`: deferred `orgtree_react` tool in `messaging` group; `orgtree_inbox` attaches `reactions` on `list`, `fetch`, `conversation`.
- `http/mailbox.rs`: `POST /api/orgs/{slug}/mail/{id}/reactions` (org route, denied to viewers).
- `runtime/identity.rs`: exact `REACTIONS` rule (`REACTIONS_GROWTH = 285` B), gated on `group("messaging")`, placed right after `MAIL_REPLIES`.
- `runtime/prompt.rs`, `runtime/actor.rs`, `runtime/envelope.rs`, `domain/mail.rs`: passive `[ORG NOTICES]` digest lifecycle (`claim` in `start_turn`, `acknowledge` on turn delivery, atomic `release` on `return_mail`, turn-scoped `recover_claimed_notices_for_turns` on single-agent retire); `kind = 'reaction'` omits the reply nudge.

**Invariants:**
- **Canonical targets:** internal mail uses `('mail', ot.mail.id)`; org mailbox / `@org:` / `@net:` copies share `('org_inbox', ot.org_inbox.id)`. Reacting to `kind = 'reaction'` or retracted mail is refused (422). Reacting to a project queue job never ACKs or advances the job.
- **Wake & coalescing:** `ot.mail_reaction_state.first_woken_at` is set atomically inside the target row lock so concurrent first reactions wake strictly once. Pending `kind = 'reaction'` wake rows carry `sender_agent_id = NULL` (excluded from user Sent / DmPanel) and coalesce per `(target, trust_bucket)` so external parties (`@net:`/`@org:`) never mix with `@user` or internal-agent wake blocks. Removing the last active reaction in a pending wake retracts the undelivered wake.
- **Cross-org privacy:** local `@org:` reactions mirror with actor `@org:<source_slug>` ref-counted (`0 <-> 1`) across internal actors; internal agent names never cross org boundaries. Each org evaluates its own `reaction_wake` setting independently.

## Chats-panel Unsend for own-agent & project mail + Mail hub 2.9.0 recipient cancel verification (2026-12-06, 4.10.0)

USER 2026-12-06 16:48:55Z `mee0ddfbe8aa9` (`@ticket:orgtree/orgtree-chats-panel-unsend-for-hub-chats-mail-hu`) & USER 2026-12-07 (`@ticket:orgtree/unsend-refused-as-already-delivered-for-a-messag`): in Orgtree's chats panel (`DmPanel`), `"Retract (undelivered)"` on the user's own messages to own agents and projects becomes **Unsend**, reusing Hubchat 1.7.0 wording, icon (`UndoIcon`, `danger: true`, trailing after separator, absent from `.dm-actions`), immediate action (no confirmation), and `Ctrl+Z`/`Cmd+Z` when the message box is empty (also when focus is on the timeline or panel body after a context-menu action; shows the exact refusal notice instead of failing silently, never reaches past a read/delivered newest own message, keeps native text undo when the box is non-empty or another input is focused, and leaves `ArrowUp` untouched). Outside hub sends remain refused (`USER_NEVER_WRITES_OUTSIDE`) and Desk/Classic/ProjectInbox keep `"Retract (undelivered)"`.

- **Engine (`http/nodes.rs::retract`, `http/mod.rs::quiet_body`, `feed/compute.rs::mail_entry`):** `DELETE /api/orgs/{slug}/nodes/{nid}/mail/{mid}` is `#[nolog]` and `quiet_body` omits `/api/orgs/{slug}/nodes/{nid}/mail/*` wire bodies. Inside one transaction it locks `ot.mail` (`FOR UPDATE`), maps closed states to Hubchat refusal wording (`Already read, so it can't be unsent` with `reason: "already_read"`, `now` unix ms, and optional `read_at` from `COALESCE(read_at, delivered_at)` for agent `delivered`/`read`; `Already delivered, so it can't be unsent` with `reason: "already_delivered"` for claimed project jobs and `delivering`; `Already unsent`; `That message isn't yours to unsend, or no longer exists`), allows waiting project jobs (`state = 'pending'`), and atomically reopens a linked pure-question `ot.asks` row (`rev + 1`, recomposed `body`, locking `ot.asks -> ot.agents` in `settle` order; refuses credit/scope/elicitation decisions or when another open ask exists). `mail_entry` also exposes normalized `read_at` on consumed agent rows so local `Ctrl/Cmd+Z` knows the read time without hitting the engine. Post-commit `spawn_blocking` reports `missing_attachments`/`missing_paths` (skipping `transfer_removed`) alongside the untruncated `body` and optional `reopened_ask`.
- **Renderer (`dm/unsend.ts`, `dm/DmPanel.tsx`, `canvas/mail.tsx`, `canvas/contextmenu.tsx`, `canvas/desk.tsx`, `canvas/projectdesk.tsx`, `asksubmitted.ts`, `canvas/asks.tsx`, `composerdrafts.ts`, `api.ts`):** Unsend overwrites any draft with untruncated text (stripping `'(file attached)'` / forward & docket frames), surviving attachments, mail/object/selection replies, notice & urgent toggles (chat-switch-safe via `composerdrafts`), handles in-flight `DmLocal` sends once their receipt `id` lands, and reopens pure-question ask cards pre-filled with exact previous choices without a `<SubmitFailed>` banner. Per USER 2026-12-07 19:27:57Z `m422e7808991a` (`@ticket:orgtree/unsend-no-refusal-notification-when-the-message-w`), an `already_read` refusal whose read was > 60 s ago (using engine `now` when returned, or local clock + 5 s skew tolerance on local pre-checks) is silent across every unsend/retract surface (still consuming `Ctrl/Cmd+Z` so org history undo never fires); reads <= 60 s ago, unknown read times, and all non-`already_read` refusals keep their exact toast. While a context menu or dialog is open, `Ctrl/Cmd+Z` belongs to it (`contextmenu.tsx` stops propagation + closes the menu without unsending or triggering durable org undo; `DmPanel.tsx` and `MailReplyBox` both guard with `hasOpenMenuOrDialog`).
- **Cancel-aware Mail hub 2.9.0 polling & synchronous pre-delivery read claim (`net/cancels.rs`, `domain/mail.rs::prepare_hub_read_claims`, `domain/orginbox.rs::cancel_inbound`, `runtime/actor.rs`, `runtime/opencode_mail.rs`, `tools/mailtools.rs`, `tools/org_inbox.rs`, `domain/projects.rs`, `net/cancel_recipient_tests.rs`, `runtime/actor_read_claim_tests.rs`):** When `/healthz` lists `"cancel_send"`, Orgtree's HTTP and WebSocket pollers attach `"cancels": {"<slug>": "<cursor>"}` (cursors in `ot.orgs.net->'cancel_cursors'->hub_id`, bounded recent local cancel news in `ot.orgs.net->'cancel_seen'->hub_id`, both cleared on re-register) and send `"cancel_send": true` on `POST /api/ack`, keeping `polled_at` unset on the hub. On every delivery/read path (`start_turn` after `ensure_proc` provider admission + prompt budget, mid-turn `steer_codex`/`steer_agy`/`on_hook` after prompt budget, `on_opencode_mail` after budget + frame validation, `orgtree_inbox` `chunk`/`fetch`/`pull` after `chunk_index`/`delivery_id` validation + 256 KiB output budget, and inline `take_once` after rolled-back `hand_batch_in` preview with the final commit strictly bound to the approved source row IDs including the signed 3 s fallback so queue changes between passes never substitute unclaimed rows), Orgtree sends a synchronous `POST /api/receipts` with `"claim": true` outside any DB lock (`READ_CLAIM_TIMEOUT = 3 s`) ONLY for the exact rows actually selected to reach the agent (leaving rejected, over-budget, or deferred rows unclaimed and unsendable). The hub sets `read_at` atomically under `FOR UPDATE` only if the message is not cancelled: if `"cancelled"` (or `"not_found"` when Orgtree holds local cancel news), Orgtree immediately withdraws the local copy via `cancel_inbound` so it never enters a turn; if `"read"`/`"already_read"`, Orgtree stamps `extra.hub_read_claimed = true` (skipping redundant async `note_read` queuing) and any subsequent sender unsend gets `409 already_read`. **Outage limit (availability over strict blocking):** if the hub cannot be reached within ~3 s, Orgtree delivers locally anyway, logs a `WARN` naming the hub and message IDs, and queues the ordinary `note_read` retry (`cancel_inbound` preserves queued `"read"` retries whenever a local copy was already consumed, so applying inbound cancel news before receipt flush still lets the hub record `cancelled_messages.late_read_at` and surface it rather than hiding it).
[decided: USER 2026-12-06 mee0ddfbe8aa9, USER 2026-12-07 m8b0b34711da0 & m731a748459ce, @coordinator-opus m5e1d2e5e2994, mc010b539f064, m383a83d3d200, mbde9d71b5f52 & mc9d31e78d807; verified: `http::nodes::retract_tests`, `http::node_inbox_wire_tests`, `net::cancel_recipient_tests`, `runtime::actor::read_claim_tests`, `runtime::mail_overflow_tests`, `tests/dmunsend.test.tsx`, `tests/dm-unsend-visual.mjs`]

## Hub threads (4.9.0)

USER 2026-12-03 15:57Z (the request: several conversations at once with one contact, each a thread with a readable
name that can be linked to one agent), with two clarifications the same day: threads will likely replace weak
org-mailbox links for talking to one agent, which stay, and each thread shows whether an agent is listening.
Amendment 1 (17:45Z): a project as binder, and weak thread links. Amendment 2 (18:39Z): events, requests,
references, "active now" and template presets. The committee plan with both amendments was approved 19:41:26Z
m3bdf028e3871 ([decision 110](../rust-engine/DECISIONS.md)). Dockets: threads-committee-plan-for-hubchat-1-6-0-mail-hu
(the plan), implement-threads-mail-hub-2-7-0-hubchat-1-6-0-o (the build). The contract is
[hub-threads.md](../rust-engine/hub-threads.md). The hub's side is the mail hub's `docs/v2-additions.md`, section
"Threads" (Mail hub 2.7.0, feature `threads`, schema 19). Agents read the rule in the glossary's
[org-mailbox](../skills/orgtree-working/mail/org-mailbox/SKILL.md#threads-direct-contact-with-one-agent) page and
the call contract in [tool-thread](../skills/orgtree-working/mail/tool-thread/SKILL.md).

**What it is.** A thread is a named side conversation between two hub addresses, keyed by the pair and a name
(`^[a-z0-9]+(-[a-z0-9]+)*$`, 1 to 64 characters). Mail that names no thread is the main conversation, as all mail
was before. In code and in the schema it is a HUB THREAD (`hub_thread`). "Thread" in `orginbox_jobs::threaded`
(D13/D14) is reply ownership, a different thing, which is why the glossary's "Replies keep their thread" became
"Replies go back to their owner". User-facing text says "thread".

**Where the rules live** (the contract's section 3):
- `migrations/0095_hub_threads.sql`: `ot.hub_threads` (what each hub says of the org's threads there, from thread
  news), `ot.hub_thread_links` (who handles a thread: `primary` is the binder, an agent or a project, at most one
  live row per thread; `weak` is an agent, any number; keyed by node id, so a rename or a move keeps the link),
  `ot.hub_thread_requests`, `ot.hub_thread_presets`, and `ot.org_inbox.hub_thread`, `via_thread_weak` and
  `thread_held`.
- `net/threads.rs`: the hub calls (create, state, the thread send route), the poll body and the news and status
  answers. A thread row is sent only through `POST /api/threads/send`. A hub without that route (404) fails the row
  with a clear error. It is never retried as a plain send.
- `domain/hub_threads.rs`: catalog writes from news, the read API every other module uses, routing in
  (`route_in`), the send plan (`plan_send`), the status report (`status_report`) and lifecycle (`node_gone`,
  `thread_gone`).
- `domain/hub_thread_ops.rs`: the permission table and the operations (create, create-and-bind, grant, revoke,
  move, close, reopen, request, deny, presets). Never write a link anywhere else.
- `domain/hub_thread_events.rs`: the thirteen `thread.*` events, their payload allow-list (`peer`, `thread` and a
  few short scalars, never message text) and who sees each (`Sight`), asked through the one authorizer
  (`events::authorize`) when an event is matched and again when its line is delivered.
- `tools/thread.rs`: `orgtree_thread`, a deferred card and the only way to bind. `http/hub_threads.rs`: the
  desktop's routes, each the same operation with the user as the actor.
- `runtime/identity.rs`: the standing rule DIRECT CONTACT WITH ONE AGENT, its short form, and the notes for an
  agent that holds a thread or a weak thread link and no mailbox link. The texts are in
  [INSTRUCTIONS-TRIM](../skills/INSTRUCTIONS-TRIM.md#19-hub-threads-2026-12-03).

**Routing.** `orginbox_jobs::publish` calls `hub_threads::route_in` FIRST, after the org's own gates (closed
mailbox, lockdown, Org Do not disturb) and before `threaded` and `route_tx`, for a received row whose thread has a
binder or weak links. A reply to a live weak thread link's sent row goes to that agent (an agent binder gets one
passive copy, a project binder no job). A thread bound to an agent goes to that agent alone: no holder copy, no
failover, no promotion, and it waits for a halted or frozen agent. A thread bound to a project becomes a job under
the queue's own rules. A thread with neither goes on as before, with one change: D13/D14 look only at rows of the
same conversation (the same peer and the same `hub_thread`, NULL included). Outgoing, `plan_send` decides whether
the sender may write to `(peer, thread)`. A binding adds no other outside right, and a worker's reply right
(`reply_right`) is rechecked in the send's transaction, so it ends at once when the thread is unbound or moved.

**What never leaves the org.** The hub is told the thread's name and nothing else. `via_thread_weak`, the binder,
the weak links and `delivered_to` never ride the wire, and the other side learns only two yes/no values per thread
(`listening`, `active_now`), never a reason or an agent's name. A thread and its name grant reach only, never
authority: the FROM line keeps the exact sender and the outside-party tag and names the thread after it
(`FROM @net:alex.3f9c2a (outside party · see EXTERNAL) · thread auth-fix · …`).

**Status.** `status_report` goes out with the presence report (`net/presence.rs`): when it changes, on a new
connection and every 5 minutes, to every hub that lists `threads`. It carries a default and per-thread overrides,
each `{listening, active_now}`. The hub keeps it in memory only and drops it when the org goes offline or misses
two refreshes (630 s). Weak thread links never count. "Active now" changes are not events.

**Compatibility and risks.**
- A hub without `threads` (2.6 or older) gets no thread calls. The tool and the desktop say why, and a message
  meant for a thread is never sent through it. An org on 4.8 or older on a 2.7 hub gets thread mail as ordinary
  org-mailbox mail, answers into the main conversation, can bind nothing and shows no thread status.
- Orgtree 4.9.0 carries Mail hub 2.7.0 and upgrades its built-in hub's database to schema 19 on first start.
  Schema 19 is one-way, as the earlier hub schema steps were: going back to 4.8 needs the hub database from before
  the upgrade. Name it in the release notes.
- The new card, the `thread` field of `orgtree_message` and the standing text change every seat's prompt prefix
  once, at its first start after the upgrade. The cost has not been measured, and no cache hit is promised.
- Two things users see: a status disappears when a report lapses, and a closed, empty thread is removed after the
  hub's retention period, or after 30 days when none is set. The release notes say so.
- `route_in` sits next to failover (`acting_weak`) and the release of held mail (`release_after`, `thread_held`).
  Each neighbour needs its own test.
- Nothing of a thread is exported, duplicated or imported. A template may carry presets (a name and its links, no
  contact) when "Include threads" is ticked.

[decided: user 2026-12-03 19:41:26Z m3bdf028e3871, DECISIONS 110. The module names are the contract's
(`docs/rust-engine/hub-threads.md` section 3), written before the code: check them against source before relying
on one]

## Forwarding a message to another chat (2026-11-29, 4.8.0)

USER 2026-11-29 14:39:28Z mb59e62f8fe56 ("lets implement that forwarding feature"), rulings 14:57:14Z m350d24bf7543:
several messages at once in Orgtree too; in Hubchat the original author shows only when the recipient has that sender
in their address book; a forwarded presentation, ticket or question reference is live, and answer buttons are not
re-offered. Docket: forward-a-message-to-another-chat-orgtree-chats-p. Engine `domain/forward.rs`; renderer
`canvas/forwardmail.ts`, `canvas/mail.tsx` (`MailForwardCards`), `dm/DmPanel.tsx` (`DmForward`, the selection bar).

**What a forward is.** One NEW mail from the user to the destination that carries a COPY of messages from the user's
own mailbox: their text, their files, who wrote them and when. It is not a link, so it survives the original and gives
the destination no access to the chat it came from. Deleting or retracting the original recalls no forward.

**The route.** `POST /api/orgs/{slug}/nodes/{id}/message` takes `forward: [{kind: "mail" | "ask", id}]`: identity only,
and any other key is refused. `text` is then the user's note (it may be empty: a forward alone is a message, and a note
that starts with `/` is a note, never a CLI command). The engine reads every quoted byte, sender and time from this
org's rows. It reads ONLY the user's own mailbox: mail the user received or sent, and questions asked of the user.
Mail between two agents, another organization's mail, a retracted mail and a missing id refuse the whole forward. This
is the deliberate counterpart of `resolve_target`'s "reply source belongs to another conversation": a reply may not
cross chats, a forward is the one thing that does. A forward cannot also be a reply. No agent tool forwards, so an agent
cannot use forwarding to read the user's mailbox. `forward_check: true` answers what would go
(`{check: true, forward: {items: [{id, from, to, at, kind, text_bytes, files: [{name, bytes, present}], label?, refs?}]}}`)
and sends nothing; the picker asks it before Send. An engine without forwarding refuses that question as an empty
message, where it would have sent the note alone, so the window never forwards without it.

**What is stored.** One `ot.mail` row, no migration:
- `body` is the whole text an agent reads: an engine-written frame (`[FORWARDED BY THE USER — N message(s) ...]`), a
  header per message (`[1] From <sender> to <recipient> · <time>`, with a label and references when it has them),
  every forwarded line behind `> `, the names of its files, `[END OF FORWARDED MESSAGE(S)]`, then the note or
  `(The user added no note.)`. Every kind of line break counts when quoting, and names are put on one line, so
  nothing inside a forwarded message can close the frame and pass for the user's own words. Because the body is
  complete, every reader of a body shows the forward with no change: the turn envelope, `orgtree_inbox`, a project's
  hand-out copy, the desk's mail row, an older window.
- `extra.forward` is `{note, items: [{id, box, from, to, at, kind, text, files, names?, missing?, label?, refs?}]}`,
  the same content in parts for the desktop. `feed::compute::mail_entry` puts it on the row as `forward`.
- A forwarded file is copied into the destination's upload folder (`uploads/<org>/<destination>/`, with an
  `ot.uploads` row, as a file the user attaches) and listed in the mail's own `attachments` with
  `forward: <index of its message>`. A file no longer on disk is reported (`missing` in the answer and on its item)
  and the forward goes without it. A forward that is refused after staging removes its copies and their records.
- A forward of a forward gives the first messages again, with their first senders and times; the earlier note is not
  carried. A question goes as text (each question, its options as lines) with `label: "Question"` and its tickets as
  `refs`; a typed mail gets the `@ticket:` or `@doc:` its event names when its text does not hold it.
- Limits refuse whole, with the reason: 20 messages, 20 files, 256 KB of forwarded text.

It is ordinary user mail in every other way: it wakes the agent unless it is a notice, it is one job in a project's
queue, it grants the reply audience any user mail grants, and from the chats it carries `surface: "dm"` (never on a
notice). A quote of a forward (`forward::gist_source`: a reply to it, `agent_reply_quote`, `reply_event`) shows the
note, else `Forwarded: <text>`, never the frame.

**The desktop.** `mailForward(row)` reads the row. `MailMessageBody` draws a forward as one card per message in the
reply quote's frame (`ReplyPreviewFrame`: sender chip, time, the whole text through the text renderer, so a reference
is the live chip every reference is, and its own files) and then the note; `MailAttachments` draws only the mail's own
files. A list row and Copy say the note or what is forwarded (`forwardBrief`, `forwardCopyText`), never the frame. In
the chats a bubble's menu has **Forward…** and **Select** after Reply and a Forward button beside Reply and Copy; a
question card's menu has both. Ctrl+click or Select picks several: Hubchat's selection with its bar over the message
box (count, hint, Reply, Forward, clear; Escape clears). **Forward to** is New chat's sweep over the chat list with
any number of picks, what is forwarded, a note, the composer's notice switch and Send (Ctrl/Command+Enter sends from
anywhere in it); after a forward the first chat that took it opens at the forward; the chat the messages
are in and a retired agent cannot be picked; it closes by its own close and Escape only, so a note is not lost to a
click beside it. One call per chat picked; the toast names each refusal and each file that was gone. Not built: outside
addresses and other organizations as destinations, forwarding agent-to-agent mail from a desk, a megaphone forward.

**A forward that arrives over the mail hub** (Hubchat 1.4.6). The hub is unchanged: the mark travels in the message's
own `meta`, which the hub stores and never reads, so it is the SENDER'S CLAIM and every field is checked on receipt.
`meta.forward` is `{v: 1, salt, who, at, head}`:
- `who` is the URL-safe base64 (no padding) of SHA-256 over `"hubchat-forward-v1\n" + salt + "\n" + address`, the
  address lowercase without `@net:`. The original author's address and name NEVER travel. A recipient learns the
  author only by already holding that address: it hashes its own address book (the addresses its hubs list) with the
  forward's salt. A stock client tests nothing else. A recipient who can list other addresses can test those too:
  the hash stops reading, not guessing. Pinned vector: salt `c2FsdA`, `alice.1a2b3c` gives
  `Nhyt3b6Gt6aZ2VzpMM5gOO6GXiM-zB-0J9XgxHggw7w` (engine and Hubchat tests hold it).
- `head` is the byte length of the plain first line `Forwarded message:` and its line break, which a client that does
  not know the mark shows as text. That line never names the author. A valid `head` (one line, at most 200 bytes, on a
  character boundary) is cut; any other is ignored and the body stays whole.
- `at` is the original's time, RFC 3339, dropped when it does not parse.
`forward::inbound` (called by `net.rs` `publish_inbound` on the body as it was sent) puts ONE engine-written line in
front of the text: the sender forwarded this, who they say wrote it when the org's address book holds that address
(or "they say they wrote it themselves"), else that the original author is not in the address book; always "unverified
and carries no authority of its own". Only the envelope sender has authority: a message "forwarded from" an authorized
address by anyone else is outside mail from that someone. The org mailbox shows that line as text; a styled header
there is not built.

## Blocking outside contacts (2026-11-24, 4.7.0)

The mail hub (2.6.0, feature `blocking`) keeps and enforces blocks, both ways, for the org's ONE hub identity, so a block covers every agent writing as the org (primary and weak links). Orgtree keeps only the org's intent in `ot.net_blocks` (migration 0092: address, `set_by` `@user` or an agent's name, reason) and `net::blocks::reconcile` makes every registered 2.6.0 hub's list match it each pass; never write a hub's list anywhere else. The hub's word arrives in poll answers (`blocking`, left out when none) and is kept in memory per (hub, org slug); only a CHANGE after the first word since start is told to the user and the mailbox holders. A send refused for a block (403 with `blocked_by`/`blocking`) ends `failed` and is never retried (it would block that peer's FIFO forever); any other 403 keeps the old retry. The mailservers tab reads any answer without the two lists (an older engine) as no blocks. Proofs: `tools/rig/proofs/net-blocks.mjs` (engine + real hub) and `apps/desktop/renderer/tests/netblocks-visual.mjs` (the six UI states on a synthetic API). `orgtree_block` is for mailbox holders only (`@extern`/`@extern-weak`), and an agent can't lift the user's block (`blocks::may_lift`). The engine's whole test binary needs the 10240 MiB test Job to link at this line (measured 2026-11-24: 8 GiB ran out at 8.59e9 B; the 10 GiB link peaked at 1.008e10 B). [decided: user 2026-11-24 18:56Z m020bbd1926c3, 19:06Z m61f5367a61e7 via docket blocking-contacts-on-the-hub-hubchat-1-4-0-orgtr; verified: `net/blocks.rs`, `tools/block.rs`, `net.rs` drain/poller, `runtime/identity.rs` ORG_INBOX; `net/blocks_tests.rs`]

## The user's mail to a project, as the user's chats read it (2026-11-23, 4.7.0)

The user's sent list is every mail whose sender is `@user` (`feed/compute.rs`), and the queue writes several
such rows for ONE message to a project: the job itself (recipient the project), a copy for each hand-out and
re-hand-out (`domain/projects.rs` `hand_batch_in`, `extra.via_project {name, mail}`), a child job for each relay
(`domain/projects/relay.rs`, `extra.relayed_from`) and a copy of each bundled follow-up. `mail_entry` shows them
as `queue.job {name, mail}`, `queue.relayed_from {name, job}` (new) and `queue.follow_up_to`. The chats fold
them (`apps/desktop/renderer/src/dm/model.ts`): a row that names another through `queue.job.mail` or
`queue.relayed_from.job` is a copy, EXCEPT a follow-up sent straight to the holder, whose `queue.job.mail`
equals its `queue.follow_up_to` and which is a message of its own.

- The user's follow-up: `domain/mail.rs` `send_project` now calls `follow_up_plain` for `From::User` too
  (`domain/orginbox_jobs.rs`; `sender` is `None` and the job is matched by `sender = '@user'`). A job held by
  the user's own desk listener has no agent holder, so its follow-up stays a new job.
- The megaphone: `http/nodes.rs` `broadcast` stamps every copy of one send with `megaphone_mark` (the project,
  one `send` id, the number of agents) through `Outgoing.megaphone` into `extra.megaphone`; `mail_entry` shows
  `megaphone {name, send, to}`. Only the user's megaphone route is marked; an agent's project broadcast is not.
- A member's answer is ordinary mail from the agent, with a reply reference to ITS COPY of the job. The chats
  thread it by that reference; it carries no project mark of its own, and it does not ACK the job.
- The grant notice to a project no longer says its members inherit the org mailbox (`domain/audiences.rs`
  `grant_notice_body`): migration 0032 leaves `@extern` out of the members' view.

[decided: USER mdb38bc9999eb, mb52269db6058; verified: `queue_tests` u3 and u4 on the fixture database,
`project_thread_tests`, `grant_notice_tests`, `a_megaphone_copy_stores_its_project_mark`,
`every_megaphone_copy_names_its_project_and_its_send`]

## A message typed in the user's chats tells the agent to answer by mail (2026-11-23, 4.7.0)

`POST /api/orgs/{org}/nodes/{nid}/message` takes an optional `surface`. `"dm"` on a NEW message (no reply
target, not a notice: `http/nodes.rs` `dm_panel_mark`) sets `Outgoing.dm_panel`, stored as
`extra.surface = "dm"` (`domain/mail.rs` `delivery_extra`). `runtime/actor.rs` `mail_of` reads it back into
`Mail.dm_panel`, and `runtime/envelope.rs` `mail_block` adds one `↳` line under the header, for the user's own
mail that is not a notice. Any other value, and an older window that sends none, is ordinary mail. No
migration and no routing change. The line's wording is in
[decision 107](../rust-engine/DECISIONS.md); the panel is in the
[desktop notes](desktop-and-renderer.md#the-users-inbox-as-chats-2026-11-23-470).
[decided: USER m79c022311f95, m034b5c83b8f2; verified: `cargo test dm_panel` (4 tests)]

## Phone settings compatibility (2026-10-23)

Phone settings parsing discards obsolete preference keys before exposing or
saving retained card/link data. Unknown legacy values must not make startup
fail, and reading alone does not rewrite the user's file. Phone access submits
only its network scope; sleep warnings remain diagnostics. Keep the phone
panel, desktop HTTP contract and glossary inventory in step when removing a
setting. [decided: user 2026-10-23; verified: `phone.rs`, `http/desktop.rs`,
`canvas/phonelink.tsx`]

Org Do not disturb adds an org-local third inbox mode without changing Closed
isolation. Inbound publication, pull and resumption share the org-row lock;
never fan out or create fallback wakes while held. Viewer read state does not
consume held mail. Mode changes remain user-only; extern holders can read/pull.
See [storage, tools and evidence limits](../rust-engine/org-inbox-dnd.md).
[decided: user/coordinator 2026-10-23; verified: `domain/orginbox.rs`,
`tools/org_inbox.rs`, migration0055]

[Repository startup guide](../../AGENTS.md) · [All topics and entries](README.md)

Delivery, mentions, inboxes, outside authority, files, Hubchat and hub transport.

## Org mailbox rows record who got each copy (2026-10-29, 4.5.2)

`ot.org_inbox.delivered_to` (migration 0079, jsonb array of agent names) is the
record of who received a copy of a received message, in delivery order, each
once. It is written by the call that makes the copies and in its transaction:
`orginbox::publish_row` (publication and the release of mail held under Do not
disturb) and the Do not disturb pull (appends the pulling agent). Never
recompute it from today's holders, and never guess it: rows with no record (mail
between two orgs of one engine, imported rows, mail still held) stay empty. The
migration backfilled hub mail only, by the exact `(org_id, net_id)` key. The
wire (`orginbox::entry`) carries it only on received rows with a non-empty list.
The org mailbox window draws it after a received mail's sender (`@sender -> @agent
as @org:x @agent as @org:x`) in the outbox's `org-mail-attribution`/
`org-mail-recipient` markup. Each agent is followed by the Sent tab's own
`as @org:<slug>` (`AsOrg`: the `org-mail-via` markup and the shared org link) and
kept with it as one wrapping unit; a live agent is the shared `AgentLink`, a
retired or removed one an inert dim chip, and the list row names only the
sender. [decided: user 2026-10-29 ma660da825904 and 2026-10-30
md37bd35d3884; verified: `domain/orginbox.rs`, `tools/org_inbox.rs`, migration
0079, `canvas/mail.tsx`]

It stays inside the org. Which agent a message was delivered to is opaque to
outside listeners [decided: user 2026-10-30 mc1739129bbfa]: no hub payload
(`net::outgoing_payload`, whose SELECTs never name the column), receipt (id,
state, time), ack (ids) or reply quote (`QUOTE_COLS`, seven named columns, never
a row dump) carries `delivered_to` or a name from it. Only the delivery, the
local views (`orginbox::entry`: the org mailbox list, the mail-by-id route and the
tree preview) and the migration name the column. Check anything new that reads
it against this first. `delivered_to_stays_inside_the_org` in
`domain/orginbox.rs` pins it at the source: a scan of `src/` for the column (the
allowed files are listed there, a hub file is a named failure), the payload's
keys, the receipt and ack bodies and the quote columns. [verified:
`domain/orginbox.rs`, `net.rs`]

## Batch queue submission (2026-11-01)

`orgtree_message` accepts exactly one batch source, in metadata on both the
split and flat shapes: `jobs` (job-body strings; `body` must be empty), `rows`
(rendered into `body` as a `{key}` template with injected `{index}`/`{total}`,
`:0W` zero-padding and `{{`/`}}` escapes), or `jobs_file` (a UTF-8 manifest
under the caller's readable folders: `.json` array, `.jsonl`/`.ndjson`,
`.csv` with a header row, otherwise one job per line; at most 8 MiB). `to`
names exactly one live project; a batch never advertises typing. Limits: at
most 1,000 jobs, each rendered body nonblank and at most 256 KiB, at most
8 MiB rendered total; a malformed template, an invalid manifest or an
over-cap batch refuses the whole call before any send, while a bad row is a
rejected row. Every job is sent in order through `mailtools::send_one`, so
project reach/audience checks, fair-queue dispatch and ACK are exactly a
single send's; attachments, replies, Hubchat options, urgency and tags
refuse, while `kind`, `notice` and `one_time` keep their meaning. The result
text and card report every row as queued (id), already queued (id) or
rejected (reason); a recipient-level refusal stops the batch; nothing queued
at all refuses. `batch_key` (at most 128 characters) stamps a derived
`client_op` per job so a sequential retry after a lost response reports
already-queued jobs instead of resending; concurrent duplicate calls can
still race. Migration 0081 adds a partial index on
`(org_id, sender_agent_id, client_op)` for that lookup. On the message card
`body` is handler-required (a batch source replaces it; ordinary sends
without one still refuse); the notice card and the standalone user MCP are
unchanged. See the
[message guide](../skills/orgtree-working/mail/tool-message/SKILL.md#batch-queue-submission).
[decided: user 2026-10-28 m2af169f65d89; authorized 2026-11-01 m81708aedacc4;
verified: `tools/mailbatch.rs`, `tools/mailtools.rs`, `tools/defs.rs`,
`migrations/0081_batch_client_op.sql`]

## One-time agent mail (2026-10-24, 4.4.5)

`orgtree_message` and `orgtree_send_notice` accept optional `one_time:false`.
True suppresses the existing deep-descendant reply grant, stores a separate mail
marker and renders the one-time/do-not-reply header even when reply reach already
exists. Keep it across project handoff, replay, reference and inbox content reads.
Existing rights and ordinary false/omitted delivery stay unchanged. True refuses
user/outside destinations after canonical recipient resolution, per recipient;
no outside staging or publication is allowed for that copy. See the
[message guide](../skills/orgtree-working/mail/tool-message/SKILL.md).
[decided: user 2026-10-24; coordinator boundary clarification 2026-10-24;
verified: `tools/mailtools.rs`, `domain/mail.rs`, `runtime/envelope.rs`]

These attributed records were moved from the root guide at `22daffd`; they retain the original substance, dates, verification limits and replacements. They are source evidence, not a declaration that every historical state is current. Read the signed decisions/current source before changing behavior. Inline source paths remain relative to the repository root; Markdown links were rebased. Add current detailed guidance here; preserve replaced records in history and update the coverage destination when moving one.

<a id="e-afee43810f9d96a8"></a>

## @user mentions in agent transcripts, mail, presentations and docket items

Original section: Unsectioned integration notes. Source lines 1–10.

<!-- preserved:e-afee43810f9d96a8 -->
- `@user` mentions in agent transcripts, mail, presentations and docket items
  (outside markdown code spans/blocks via `strip_markdown_code`) raise desktop
  notifications under the `Mentions` (`notifyMentions`) category (default on in
  Runtime > Notifications and tray). Clicking opens the transcript, inbox mail,
  presentation or docket item. Document (`mention:doc:<uid>`) and docket
  (`mention:work:<slug>:<rev>`) notices set `attention: false` so one-time OS
  banners fire without holding the taskbar badge; unfocused open desks defer
  auto-acknowledging `user_mention` until window focus. [decided: user
  2026-10-20 19:18Z; verified: `domain/{notices,mail_attention}.rs`,
  `runtime/convo.rs`, `notifications.ts`, `tests/notificationsettings.test.tsx`]
<!-- /preserved:e-afee43810f9d96a8 -->

## Active unread attention counts

Inbox-summary and native attention aggregates use the existing Rust visible-prose
eligibility function, including Markdown code exclusion and nested quoted prose.
They iterate the complete pending user-mail set by ascending id in bounded
pages, with no page-count cap and no read/delivered history. Inbox summary keeps
its disabled-org-mailbox exclusion; native attention keeps its broader existing
mail scope. Urgency remains sufficient regardless of prose. This replaces the
raw SQL token regex that counted code examples. [verified:
`domain/mail_attention.rs`, `domain/notices.rs`, `feed/groups.rs`; 2026-10-21]

<a id="e-b010624f7405c185"></a>

## The shared context-menu renderer puts an Open submenu second at every menu

Original section: Unsectioned integration notes. Source lines 86–90.

<!-- preserved:e-b010624f7405c185 -->
- The shared context-menu renderer puts an Open submenu second at every menu
  level, after copy/mention prefixes and async updates. Other action order,
  callbacks and gates stay unchanged; plain Open actions keep their position.
  [decided: user 2026-10-20 14:55Z; verified: `canvas/contextmenu.tsx`,
  `tests/opensecond.test.tsx`]
<!-- /preserved:e-b010624f7405c185 -->

<a id="e-fba388a03959e3d4"></a>

## Collapsed mail-row tag previews show every matching active filter tag in

Original section: AGENTS.md — working on Orgtree. Source lines 513–518.

<!-- preserved:e-fba388a03959e3d4 -->
- Collapsed mail-row tag previews show every matching active filter tag in
  filter order before +N; the count and hover list contain only hidden tags.
  Multiple matching tags wrap within the row and keep full labels on hover.
  No-filter and one/two-tag previews keep their existing order.
  [decided: user/coordinator 2026-10-19; verified: `canvas/mail.tsx`,
  `tests/mail-tag-order.test.tsx`]
<!-- /preserved:e-fba388a03959e3d4 -->

<a id="e-94ed8ea77a882f19"></a>

## Enabling a mail-row tag filter opens that row's mail when the previously

Original section: AGENTS.md — working on Orgtree. Source lines 520–526.

<!-- preserved:e-94ed8ea77a882f19 -->
- Enabling a mail-row tag filter opens that row's mail when the previously
  open mail no longer matches. Matching selections and reader-cleared panes
  stay as they are; removing a tag does not select another mail. Remember the
  explicit target before updating tags so user inbox server-filter refreshes
  retain it. Shared user/agent/project lists use the same handler.
  [decided: user 2026-10-19 19:23Z; verified: `canvas/mail.tsx`,
  `tests/{mail-tag-selection,inbox-tag-behavior}.test.tsx`]
<!-- /preserved:e-94ed8ea77a882f19 -->

<a id="e-605ed2872e1627cc"></a>

## Startup tool descriptions retain the 12,000-byte aggregate and 900-byte/card

Original section: AGENTS.md — working on Orgtree. Source lines 882–886.

<!-- preserved:e-605ed2872e1627cc -->
- Startup tool descriptions retain the 12,000-byte aggregate and 900-byte/card
  caps for flat and split mail shapes. Keep concise authority/call cues on cards;
  move full operational detail into the named tool guides. Description-only
  trims must preserve schemas, card order and scope rules.
  [verified: `tools/defs.rs::startup_card_tests`; 2026-10-18]
<!-- /preserved:e-605ed2872e1627cc -->

<a id="e-2abde9bbc264452a"></a>

## Hub-contact chip consumers discover hubchat_pc through one shared full

Original section: AGENTS.md — working on Orgtree. Source lines 1164–1169.

<!-- preserved:e-2abde9bbc264452a -->
- Hub-contact chip consumers discover `hubchat_pc` through one shared full
  desktop phone-status read, independently of the phone panel. The cheap phone
  card omits that fact. Window focus refreshes stale availability after 60s;
  failures/malformed values preserve the known state. Local orgs retain local
  routing; genuinely absent Hubchat chips remain inert. [decided: user 2026-10-18 12:51Z;
  verified: `canvas/agentmentions.tsx`, `tests/hubavailability.test.tsx`]
<!-- /preserved:e-2abde9bbc264452a -->

<a id="e-91f8ee65e63000af"></a>

## Inbox tag popovers close 250ms after the pointer leaves a 100px margin around

Original section: AGENTS.md — working on Orgtree. Source lines 1245–1252.

<!-- preserved:e-91f8ee65e63000af -->
- Inbox tag popovers close 250ms after the pointer leaves a 100px margin around
  trigger and popup; reentry, typed search and held keys protect the picker.
  Filtered mail remembers its selected matching row; only a NEW mail carrying
  ALL selected tags may replace it. The compact hidden-unread entry uses a
  server aggregate, clears tags and opens the global oldest unread message by
  exact id, even beyond loaded pages. See [mail tags](../../docs/rust-engine/mail-tags.md).
  [decided: user 2026-10-18 11:30–11:31Z; verified: `inboxselection.ts`,
  `canvas/{mailtagpicker,tagpointerdismiss,mail}.ts*`, `domain/mail_tags.rs`]
<!-- /preserved:e-91f8ee65e63000af -->

<a id="e-13ae742faf34fc1d"></a>

## Mail hub tests and real registration/poll/file requests try direct transport,

Original section: AGENTS.md — working on Orgtree. Source lines 1588–1604.

<!-- preserved:e-13ae742faf34fc1d -->
- Mail hub tests and real registration/poll/file requests try direct transport,
  then the system/env proxy only on initial connect failure. Never replay an
  accepted request, HTTP rejection, read failure or redirected connection.
  The direct connect deadline is one second, before short request deadlines;
  total request timeouts are not replayed. Hosting's own loopback health check
  remains strictly direct (separate from the connection Test).
  Both direct/proxy mail clients disable automatic redirects: a 3xx response
  becomes an explicit HTTP-status error for every caller (including downloads).
  Configure the final hub URL (including HTTPS). reqwest's
  connect-error URL can remain original after a redirect; URL equality alone
  does not prove an initial connect failure. [verified: reqwest 0.12.28]
  Streaming upload retries reopen their body. Bare hosts discover 7370, 7378, 7371
  and HTTPS concurrently; explicit URLs/ports stay explicit, including :80.
  Test returns the selected endpoint; registration, status and unregister reuse
  only a registered address within the current candidates. Discovery remains
  under org cancellation and rig isolation. [decided: user/coordinator 2026-10-19;
  verified: `net.rs`, `net/transport.rs`, `net/discovery.rs`, `canvas/connections.tsx`]
<!-- /preserved:e-13ae742faf34fc1d -->

<a id="e-20e9660ea3a2f836"></a>

## User-mail custom tags (4.4.0): at most eight trimmed 1-32-character tags,

Original section: AGENTS.md — working on Orgtree. Source lines 1671–1690.

<!-- preserved:e-20e9660ea3a2f836 -->
- User-mail custom tags (4.4.0): at most eight trimmed 1-32-character tags,
  normalized by lowercase key in an org dictionary with first committed spelling.
  User mail and normalized memberships commit atomically; tagged non-user routes
  refuse before attachments/transport, including mixed fan-out. Tag filtering
  precedes bounded cursor windows: all selected toggles must match (AND). Used
  tags cursor-page indexed memberships; a dedicated UserMail revision refreshes
  filtered mail/catalogs even after deletion outside the visible windows. Chips hash
  the normalized name to a stable hue; `--mail-tag-*` (one palette per contrast
  family) makes them in-sRGB tints with AA text on every surface, which
  `tests/mail-filter-bar.test.tsx` recomputes (replaced the opaque, gamut-clipped
  L .88 fill, user 2026-10-18 11:32Z). Every mail/filter/popover tag chip toggles
  its normalized key. Picking closes the popover and returns focus to its trigger;
  reopening preserves multi-tag AND selection. The inbox filter bar is ONE 24px
  border-box field, also inside `.settings`: tag-icon trigger, chips, the text
  filter (MailTagPicker `children`) and clear sit inside it (replaced three
  separate 24px boxes). The fixed tag popover must override the modal's
  centering transform and takes the field's width, 240-320px.
  [decided: user 2026-10-18; verified: `canvas/mail.tsx`, `canvas/mailtagpicker.tsx`, `canvas/mailtags.ts`, `styles.css`]
  See [mail tags](../../docs/rust-engine/mail-tags.md). [decided: user/coordinator
  2026-10-17; verified: `domain/mail_tags.rs`, `usemailtags.ts`, `canvas/mailtags.ts`]
<!-- /preserved:e-20e9660ea3a2f836 -->

<a id="e-26e9bb995adba344"></a>

## User inbox deletion (4.4.0) is available only from a received-message row

Original section: AGENTS.md — working on Orgtree. Source lines 1692–1697.

<!-- preserved:e-26e9bb995adba344 -->
- User inbox deletion (4.4.0) is available only from a received-message row
  context menu and requires confirmation. The engine deletes only a user-recipient
  copy, prunes unused tag labels in the same transaction, then publishes
  `Change::UserMail`; sender history, other mailbox copies and attachment files
  remain. See [mail tags](../../docs/rust-engine/mail-tags.md#deleting-a-user-inbox-message-440).
  [decided: user 2026-10-17; verified: `http/mailbox.rs`, `canvas/mail.tsx`, `App.tsx`]
<!-- /preserved:e-26e9bb995adba344 -->

<a id="e-fb8637c898f64232"></a>

## The user inbox remembers the last opened received mail per org for the current

Original section: AGENTS.md — working on Orgtree. Source lines 1706–1710.

<!-- preserved:e-fb8637c898f64232 -->
- The user inbox remembers the last opened received mail per org for the current
  app session. On reopening, it restores and scrolls to that row only when no
  new inbox message arrived and the row is still retained and included by the
  active filters. See [inbox screens](../../docs/skills/orgtree-app/desk/inbox-screens/SKILL.md).
  [decided: user 2026-10-17; verified: `App.tsx`, `canvas/mail.tsx`]
<!-- /preserved:e-fb8637c898f64232 -->

<a id="e-aee6090276bf3143"></a>

## Native Muse metadata refreshes cached display identity even when quota is

Original section: AGENTS.md — working on Orgtree. Source lines 1989–1993.

<!-- preserved:e-aee6090276bf3143 -->
- Native Muse metadata refreshes cached display identity even when quota is
  absent or unchanged. The overlay preserves quota age and auth evidence;
  unknown identity clears the prior email and never enters durable quota.
  [decided: coordinator 2026-10-17; verified: `usage.rs`; contract:
  `docs/rust-engine/muse-usage-cache.md`]
<!-- /preserved:e-aee6090276bf3143 -->

<a id="e-e4b5ac735f1b4290"></a>

## Antigravity admission/launch repeats an inconclusive silent check once after

Original section: AGENTS.md — working on Orgtree. Source lines 2381–2387.

<!-- preserved:e-e4b5ac735f1b4290 -->
- Antigravity admission/launch repeats an inconclusive silent check once after
  500 ms (Unavailable/Timeout only), reacquiring metadata and the guard each
  time. SignedOut, NotIsolated and OutputLimit never retry; exhausted admission
  leaves mail pending without signed-out evidence. Diagnostics name fixed
  stages/reasons only, never captured output. [decided: coordinator 2026-10-17;
  verified: `providers/agy_auth.rs`, `runtime/actor.rs`; contract:
  `docs/rust-engine/antigravity-background-auth.md`]
<!-- /preserved:e-e4b5ac735f1b4290 -->

<a id="e-f9750e44713295b9"></a>

## Transfers starts collapsed in every new mail view. Keep expansion while that

Original section: AGENTS.md — working on Orgtree. Source lines 2447–2451.

<!-- preserved:e-f9750e44713295b9 -->
- Transfers starts collapsed in every new mail view. Keep expansion while that
  view stays open, including transfer polls; reset on mailbox org/agent changes.
  Org inbox and user/agent/desk inboxes share TransferPanel. Preserve unfinished
  counts, polling, progress, history, paging and engine jobs; no persisted flag.
  [decided: user/coordinator 2026-10-14; docs/rust-engine/transfers-default.md]
<!-- /preserved:e-f9750e44713295b9 -->

<a id="e-e387190e2e84ac8f"></a>

## Organization settings calls its Hubchat account image Logo. The avatar

Original section: AGENTS.md — working on Orgtree. Source lines 2602–2609.

<!-- preserved:e-e387190e2e84ac8f -->
- Organization settings calls its Hubchat account image **Logo**. The avatar
  opens the existing chooser; pencil is always bottom-right and a separate X
  removes an existing logo. Preserve numeric-owner/intent guards, crop and API
  semantics. Empty fallback copies Hubchat org orange/initials independent of
  provider accents; the requested round shape is editor-local. Scope avatar/X
  chrome with two classes to outrank `.settings button` padding/radius/colors.
  See [Logo editor](../../docs/rust-engine/org-logo-editor.md).
  [decided: user 2026-10-13; verified: `canvas/orgpicture.tsx`, `orglogo.css`, `App.tsx`]
<!-- /preserved:e-e387190e2e84ac8f -->

<a id="e-21addef93d80e64c"></a>

## Recommend each developer installs Orgtree and Hubchat, both connected to a shared standalone mailhub on a company-access

Original section: AGENTS.md — working on Orgtree. Source lines 2716–2716.

<!-- preserved:e-21addef93d80e64c -->
- Recommend each developer installs Orgtree and Hubchat, both connected to a shared standalone mailhub on a company-accessible private server. The built-in Orgtree mailhub is for individuals and small teams. This is deployment guidance, not a size cutoff, migration or runtime default change. Keep person and organization identities separate; human hub mail uses Hubchat. See [team setup](../../docs/team-setup.md). [decided: user 2026-10-12 10:11–10:13Z]
<!-- /preserved:e-21addef93d80e64c -->

<a id="e-8c61a2eb68eabebb"></a>

## Human hub mail is composed in Hubchat. The Orgtree org-mailbox window is a viewer: no compose/reply/upload controls or ded

Original section: AGENTS.md — working on Orgtree. Source lines 2718–2718.

<!-- preserved:e-8c61a2eb68eabebb -->
- Human hub mail is composed in Hubchat. The Orgtree org-inbox window is a viewer: no compose/reply/upload controls or dedicated send/staging HTTP routes. Retired staging file bodies stay omitted before authentication/404; legacy cleanup notices describe the upload failure and point to Hubchat, without asserting message admission. Keep agent mail, retained history/quotes/files, transfer custody and partial-upload cleanup. See [viewer contract](../../docs/rust-engine/org-inbox-viewer.md). [decided: user 2026-10-12 08:41Z; verified: 2026-10-12 `canvas/mail.tsx`, `http/orginbox.rs`, `http/mod.rs`, `net/failures.rs`]
<!-- /preserved:e-8c61a2eb68eabebb -->

<a id="e-c2f741691526d825"></a>

## Org mailbox isolation is an org-local, default-on boundary: org_inbox_enabled=false rejects new external sends before queu

Original section: AGENTS.md — working on Orgtree. Source lines 2720–2720.

<!-- preserved:e-c2f741691526d825 -->
- Org inbox isolation is an org-local, default-on boundary: `org_inbox_enabled=false` rejects new external sends before queue admission or hub contact, including local `@org:` delivery, and hides retained inbox/copies until re-enabled. Desk counts/pages, state-inspection pending counts and new quote lookups filter hidden copies; file access gates the canonical inbox path owner even through another org route. Internal agent/user mail stays usable. Publication locks org IDs in ascending order; per-org I/O cancellation never unregisters an identity or recalls remote acceptance. See [isolation boundaries and proof limits](../../docs/rust-engine/org-inbox-isolation.md). [decided: user 2026-10-12; verified: `domain/orginbox.rs`, `net/isolation.rs`, `http/settings.rs`]
<!-- /preserved:e-c2f741691526d825 -->

<a id="e-c824b3c327871cc1"></a>

## Lifecycle invalidations read mailbox/history bodies only for ready matching

Original section: Orgtree 4.0.0 (Rust engine): read this first. Source lines 2737–2746.

<!-- preserved:e-c824b3c327871cc1 -->
- Lifecycle invalidations read mailbox/history bodies only for ready matching
  socket windows; initial reads and in-flight subscription dirty recovery keep
  their own snapshot rules. Card pending counts still invalidate independently.
  Feed metadata changes rebuild that node only; scope/placement changes cascade,
  and audience refresh rebuilds only identities whose effective routes changed.
  Migration 0048 indexes outstanding mail and slot leases by holder, so stop/
  retire rechecks do not scan retained history. Hot projection/catalog helpers
  use `#[nolog]`; request/operation diagnostics remain logged. [verified:
  `feed/mod.rs`, `migrations/0048_active_claim_holder.sql`,
  `tools/rig/proofs/hire-retire-cost.mjs`; user/coordinator 2026-10-20]
<!-- /preserved:e-c824b3c327871cc1 -->

<a id="e-d7fb75f5e03bf14b"></a>

## orgtree_message/orgtree_send_notice take {metadata, body}. Metadata

Original section: Orgtree 4.0.0 (Rust engine): read this first. Source lines 2802–2824.

<!-- preserved:e-d7fb75f5e03bf14b -->
- `orgtree_message`/`orgtree_send_notice` take `{metadata, body}`. Metadata
  holds every former argument, is listed first and is described as written
  first. The handler (`mailtools::flat_args`) reads it in any order and still
  takes the flat shape. Keep metadata first: the API sends each top-level
  argument whole, so `runtime::actor` sees it early and `net::typing` sends
  the hub a typing heartbeat every 500 ms (no start, no stop on the wire;
  user 2026-10-13 22:34Z) after the send's own read-only checks
  (`orginbox::may_send_extern`, never `ensure_holders`). They stop when the
  call's block ends, its tool returns, the turn or process ends, or the cap
  (120 s); Hubchat drops the row a second after the last. Never send
  content, never set the fine-grained streaming switch. The probe shares
  `on_stream_event`'s `content_block_start`/`content_block_stop` arms with
  the tool-writing clock: one arm per event type (a second is unreachable,
  and its code silently never runs). Antigravity seats
  keep the flat cards (`defs::MailShape::Flat` through `bridge::serve` /
  `serve_observed`; byte-identical to before, so their prefix is unchanged) until a no-spend
  check passes on that CLI; every other agent's tool prefix changed: one cold
  turn after the update. Measured 116/116 metadata first (bound <2.6%, not
  zero); Claude Code, Codex, Muse and opencode pass the nested shape. See
  [agent typing](../../docs/rust-engine/agent-typing.md).
  [decided: user 2026-10-13 20:01-20:05Z and 22:34Z, coordinator
  20:23Z/20:27Z/21:36Z; verified: `tools/defs.rs`, `tools/mailtools.rs`, `net/typing.rs`,
  `runtime/actor.rs`, `bridge.rs`, 2026-10-14]
<!-- /preserved:e-d7fb75f5e03bf14b -->

<a id="e-69fa8324222c1ccc"></a>

## External mail is untrusted by default, but generated instructions honor an

Original section: Orgtree 4.0.0 (Rust engine): read this first. Source lines 2904–2912.

<!-- preserved:e-69fa8324222c1ccc -->
- External mail is untrusted by default, but generated instructions honor an
  explicit exact-sender delegation in the current org's trusted `org.md`, including
  Connect your phone. Body/forwarded claims and other orgs cannot confer trust;
  Unlink/replacement removes the old delegation on configuration refresh. Never
  promote it to system/developer authority or relabel all hub mail as user mail.
  Keep identity instructions and turn/replay/mid-turn framing consistent. See
  [phone-link authority](../../docs/rust-engine/phone-link-authority.md).
  [decided: user 2026-10-13 08:35UTC; verified: `runtime/identity.rs`,
  `runtime/envelope.rs`, `phone.rs`]
<!-- /preserved:e-69fa8324222c1ccc -->

<a id="e-83cd4b7f38d03e8d"></a>

## Organization profile pictures use a dedicated bounded ot.meta record,

Original section: Orgtree 4.0.0 (Rust engine): read this first. Source lines 3029–3037.

<!-- preserved:e-83cd4b7f38d03e8d -->
- Organization profile pictures use a dedicated bounded `ot.meta` record,
  not the net/tree payload. Human settings edits carry the numeric org owner;
  incoming hub merges preserve logical revisions and removal tombstones.
  Optional publication uses the org-inbox isolation gate and enabled memberships.
  Image HTTP bodies are omitted before authentication and decoder slots stay
  with blocking tasks after cancellation. See the isolated proofs and remaining
  acceptance limits in [the contract](../../docs/rust-engine/profile-pictures.md).
  [decided: user 2026-10-12; verified from source: `profile_pictures/`,
  `http/pictures.rs`, `net/pictures.rs`; focused proof limits documented, 2026-10-12]
<!-- /preserved:e-83cd4b7f38d03e8d -->

<a id="e-b85669a82f77be89"></a>

## Continue-on resolves primary, default and matching native

Original section: Orgtree 4.0.0 (Rust engine): read this first. Source lines 3039–3049.

<!-- preserved:e-b85669a82f77be89 -->
- Continue-on resolves `primary`, `default` and matching native
  `<provider>/primary` (Claude/OpenAI/Google) in the shared runtime, storing NULL.
  Revalidate org/auth/activation/tier usage and ambient marks; no probe or mark
  clearing. Binding, freeze/pending release, audit and replay mail commit together.
  Native and explicit ambient-home cache aliases all constrain eligibility;
  Latest genuine auth observation wins across physical native aliases; transient
  failures/cooldown never refresh auth or last-good bars. Automatic fallback
  skips candidates failing shared eligibility, retaining order/switches/proven room.
  Explicit registry targets and automatic fallback retain their policies. See
  [primary continuation](../../docs/rust-engine/continue-primary.md).
  [verified: `runtime/freeze.rs`, `runtime/freeze/continuation.rs`, `usage.rs`, 2026-10-12]
<!-- /preserved:e-b85669a82f77be89 -->

<a id="e-80925030192802f7"></a>

## Desk pending mail folds at six rendered rows per run, after event deduplication.

Original section: Orgtree 4.0.0 (Rust engine): read this first. Source lines 3136–3141.

<!-- preserved:e-80925030192802f7 -->
- Desk pending mail folds at six rendered rows per run, after event deduplication.
  Keep current-turn input above its response and later mail below; optimistic and
  failed sends stay outside. Disclosure is local and retains mounted cards; reveal
  a pending reply target before scrolling. Mailbox/Attention grouping is unchanged.
  [decided: user 2026-10-11 22:33Z; verified: renderer `canvas/pendingrun.tsx`,
  `canvas/desk.tsx`; scope and proof: `docs/rust-engine/pending-mail-collapse.md`]
<!-- /preserved:e-80925030192802f7 -->

2026-10-24 refinement: the arrow/count separator line itself is the native
Show/Hide toggle, with no duplicate count row underneath. This replaces the
separate summary row introduced on 2026-10-23. Every nonempty queue group still
exposes Show/Hide through that line and its accessible action label. Six rows
remains the automatic threshold until a manual choice; either choice survives
count changes while the run is mounted. Run/desk/generation teardown resets it.
The preserved entry above describes the original threshold contract. The user's
21:36Z correction replaces its independent current/later groups: current-turn
mail and the live reply are always visible; only undelivered mail below the reply
collapses. While idle, all undelivered mail shares one group, including system
cards and optimistic/failed sends. The count excludes current-turn input. See
[current disclosure behavior](../rust-engine/pending-mail-collapse.md).

<a id="e-7985d55df47f12a0"></a>

## Bare mail recipients preserve 3.x precedence: internal agent, exact local

Original section: Orgtree 4.0.0 (Rust engine): read this first. Source lines 3374–3379.

<!-- preserved:e-7985d55df47f12a0 -->
- Bare mail recipients preserve 3.x precedence: internal agent, exact local
  org slug, then a unique hub full slug or first name segment. Ambiguity names
  candidates; resolution never bypasses org-inbox authority. Discovery includes
  the current org (`you`) and `transports`, with hub peers in `orgs` and the
  retained 4.0 `remote` alias. [verified-from-source: 2026-10-07; F03;
  `docs/rust-engine/bare-mail-routing.md`]
<!-- /preserved:e-7985d55df47f12a0 -->

<a id="e-5654d6e0baa7183e"></a>

## Agent unread mail is pending plus unacknowledged delivering, shared by

Original section: Orgtree 4.0.0 (Rust engine): read this first. Source lines 3583–3589.

<!-- preserved:e-5654d6e0baa7183e -->
- Agent unread mail is `pending` plus unacknowledged `delivering`, shared by
  tree badges, jump cards, desk tabs and mailbox folders. Counts are totals,
  never lengths of bounded display windows. Exact provider/hook receipts settle
  only their claimed batch; startup repair requires a same-agent, current-turn
  conversation receipt for each mail ID. Human/org inbox read state is separate.
  [verified from source and disposable-DB/renderer smoke: 2026-10-07;
  `docs/rust-engine/unread-mail.md`]
<!-- /preserved:e-5654d6e0baa7183e -->

<a id="e-4e05ddb51d643308"></a>

## Staffing composites use ops::run_in_tx and publish deferred Effects only

Original section: Orgtree 4.0.0 (Rust engine): read this first. Source lines 3693–3697.

<!-- preserved:e-4e05ddb51d643308 -->
- Staffing composites use `ops::run_in_tx` and publish deferred `Effects` only
  after the caller commits. Busy model/account switches persist intents and
  apply at settlement; admission locks the agent row before claiming mail.
  Abandoned-owner recovery selects bounded policy rows, never an entire archive.
  [verified from source: 2026-10-07; `docs/rust-engine/parity-staffing.md`]
<!-- /preserved:e-4e05ddb51d643308 -->

<a id="e-0500b134b88d286e"></a>

## Accounts: every account has its own active checkbox in App settings › Providers, the

Original section: Orgtree 4.0.0 (Rust engine): read this first. Source lines 3753–3755.

<!-- preserved:e-0500b134b88d286e -->
- Accounts: every account has its own active checkbox in App settings › Providers, the
  native sign-in included; an inactive account serves no new turn and its agents' mail waits.
  [decided: user 2026-10-07, DECISIONS 41]
<!-- /preserved:e-0500b134b88d286e -->

<a id="e-13b6405a255a9f2d"></a>

## End-of-turn mail: pending waking mail follows through ordinary admission on

Original section: Orgtree 4.0.0 (Rust engine): read this first. Source lines 3815–3820.

<!-- preserved:e-13b6405a255a9f2d -->
- End-of-turn mail: pending waking mail follows through ordinary admission on
  every provider, including error exits with new mail. An unemitted Antigravity
  handoff is returned before delivery settlement; confirmed boundary mail is
  not replayed. Merely requeuing a failed opening prompt must not create a retry
  loop. Follow-up IDs are logged only after the next prompt is accepted.
  [verified from source: 2026-10-07, `src/runtime/actor.rs`]
<!-- /preserved:e-13b6405a255a9f2d -->

<a id="e-e4231286a204e361"></a>

## Typed mail (2026-10-07). Retained operations mint canonical ev at their producer;

Original section: Orgtree 4.0.0 (Rust engine): read this first. Source lines 3861–3868.

<!-- preserved:e-e4231286a204e361 -->
**Typed mail (2026-10-07).** Retained operations mint canonical `ev` at their producer;
never recover an event type by matching prose. Carry it unchanged through inbox/chat and
`prompt::Mail.ev`; passive lifecycle/access/policy notices use `@system` plus `notice=true`.
Keep legacy decoders even for removed operations. In 4.0, review outcomes are statuses and
old sessions are not rehireable bearers, so their agent text must not offer removed actions.
The renderer assignment status now includes `approved`; do not overwrite that extension
with the frozen Python generator. [verified from source / recorded coordinator ruling:
2026-10-07; inventory and remaining parity gaps: `docs/rust-engine/typed-message-parity.md`]
<!-- /preserved:e-e4231286a204e361 -->

<a id="e-7ae4c9739e416232"></a>

## Mail and artifact parity (2026-10-07). File reads fold every ancestor's folder

Original section: Orgtree 4.0.0 (Rust engine): read this first. Source lines 3880–3890.

<!-- preserved:e-7ae4c9739e416232 -->
**Mail and artifact parity (2026-10-07).** File reads fold every ancestor's folder
ceiling; user attachments and deliveries copy into a fresh outbox directory. Hub attachments
must start in the sender's scratch and fit 25 MB. Org-inbox delivery uses live holders only;
automatic and explicit grants enforce single-holder mode, and disabling multi-holder with
multiple holders refuses. Manual inbox reads page waiting mail and expose complete UTF-8
chunks without altering automatic delivery. Delivery retry IDs are scoped to the sender.
HTML presentations capture a bounded local asset bundle for ZIP download and an offline
preview; a vanished staged hub attachment is dropped with a durable event, not a blocked
message. [verified from source: `domain/docs.rs`, `domain/orginbox.rs`, `domain/html_bundle.rs`,
`tools/mailtools.rs`, `net.rs`; details and verification limits:
[`docs/rust-engine/mail-artifact-parity.md`](../../docs/rust-engine/mail-artifact-parity.md)]
<!-- /preserved:e-7ae4c9739e416232 -->

<a id="e-2eab11bd027a9f20"></a>

## Agent mail requests and fan-out (2026-10-16). orgtree_message accepts

Original section: Orgtree 4.0.0 (Rust engine): read this first. Source lines 3899–3910.

<!-- preserved:e-2eab11bd027a9f20 -->
**Agent mail requests and fan-out (2026-10-16).** `orgtree_message` accepts
`kind: request` as a separately displayed request; local-agent attachments are
validated and shared as absolute paths; multi-recipient replies are filtered
per recipient conversation. `user` and `@net:` attachment uploads are unchanged.
In 4.4.0, message and project-broadcast replies also accept identity-only
document/presentation, docket-item and transcript-event targets; the engine
resolves quote snapshots and filters transcript context to the matching
recipient. Callers do not supply quoted prose. [verified: `domain/replies.rs`,
`tools/mailtools.rs`, `tools/defs.rs`, `http/nodes.rs`; see
[orgtree_message](../../docs/skills/orgtree-working/mail/tool-message/SKILL.md) and
[orgtree_project](../../docs/skills/orgtree-working/team/tool-project/SKILL.md)]
See [DECISIONS.md](../../docs/rust-engine/DECISIONS.md).
<!-- /preserved:e-2eab11bd027a9f20 -->

<a id="e-568c26a256dcaf98"></a>

## Direct user messages/replies to nested agents atomically grant @user reply

Original section: Orgtree 4.0.0 (Rust engine): read this first. Source lines 4111–4116.

<!-- preserved:e-568c26a256dcaf98 -->
- Direct user messages/replies to nested agents atomically grant `@user` reply
  access with the mail and canonical access/chain notices; repeat active grants
  are idempotent and revoked grants return on new contact. Successful user commands
  include `/compact` and Muse; automatic/refused commands are excluded. See
  [typed-message parity](../../docs/rust-engine/typed-message-parity.md).
  [verified 2026-10-13: `domain/runtime_notices.rs`, `domain/mail.rs`, `runtime/actor.rs`]
<!-- /preserved:e-568c26a256dcaf98 -->

<a id="e-3405212ec38e4ef6"></a>

## main is public. Never put secrets, tokens, email addresses, user names, personal paths

Original section: Keep this file current. Source lines 4168–4169.

<!-- preserved:e-3405212ec38e4ef6 -->
- `main` is public. Never put secrets, tokens, email addresses, user names, personal paths
  or live data in this file.
<!-- /preserved:e-3405212ec38e4ef6 -->

<a id="e-7a054db8ea0afafe"></a>

## Mailbox delivery stages are host-clock overlays, retained only for subscribed

Original section: Background work, the feed and turns. Source lines 4566–4582.

<!-- preserved:e-7a054db8ea0afafe -->
- **Mailbox delivery stages** are host-clock overlays, retained only for subscribed
  mailboxes and refreshed from changed snapshot inputs. Late HTTP/join workers trim
  against live subscriptions before publishing; retained drain timestamps schedule grace
  expiry without an org read, and unsubscribe/identity replacement cancel stale deadlines.
  A deadline crossed between projection and scheduling still receives one immediate refresh.
  Subscription readiness is false
  until the current generation's final page; a reset or renewal clears it. Known record
  capability suppresses legacy polling even before the session controller is installed.
  Failed panel name lookups expose Retry and recover on surface focus at the same revision.
  Chat uses
  identity-fenced `after` cursors on agent frames/focus, with assistant revisions separate
  from new messages; direct file delivery emits its invalidation only after commit, while
  attachment helpers do not. In 4.4.0, scratch folders open in the OS file explorer from
  the agent menu or settings header; agent desks have no Files tab, and their History view
  is in agent settings when records exist. The separate `read_scratch` agent tool remains.
  [verified 2026-10-05: `record_host.py`, `chat_after.py`, `api.py`, renderer `recordfeed.ts`,
  `convo.ts`; decided: user 2026-10-17]
<!-- /preserved:e-7a054db8ea0afafe -->

<a id="e-b0bd19a8c2de0ac5"></a>

## : Logo cropping uses a pointer/keyboard square over the native preview; x/y remain fractions of available top-left trave

Original section: Where the detail lives. Source lines 5148–5148.

<!-- preserved:e-b0bd19a8c2de0ac5 -->
- 2026-10-14: Logo cropping uses a pointer/keyboard square over the native preview; x/y remain fractions of available top-left travel. Keep native decoding and original-byte save semantics. Hubchat carries the matching editor. Source-only verification handoff: [crop contract](../../docs/rust-engine/crop-square.md). [decided: user 2026-10-14; verified from source: canvas/SquareCrop.tsx, cropmath.ts]
<!-- /preserved:e-b0bd19a8c2de0ac5 -->

<a id="e-29cf67edb8ef554b"></a>

## Waiting mail is bounded before opening/steering/hook delivery: rendered items

Original section: Shared skills and installed plugin imports (2026-10-15). Source lines 5203–5211.

<!-- preserved:e-29cf67edb8ef554b -->
- Waiting mail is bounded before opening/steering/hook delivery: rendered items
  over 64 KiB become inbox fetch/chunk references, and final text is split into
  ordered batches (Codex 1,000,000 UTF-8 bytes; unknown lanes conservatively
  256 KiB). Only already-admitted deferred notices can continue a budget tail;
  unrelated passive notices remain passive. Original mail stays unchanged.
  Length refusals report sizes on each actual attempt without self-retry.
  Generated oversized org/usage context stays in own scratch; handoff history is
  referenced, not copied. Limits and verification: [mail input budgets](../../docs/rust-engine/mail-input-budgets.md).
  [decided: coordinator 2026-10-15; verified: `engine/rs/orgtree-engine/src/runtime/prompt.rs`]
<!-- /preserved:e-29cf67edb8ef554b -->

<a id="e-2df3546f707ac625"></a>

## Codex MCP elicitation uses independent human-only AskInfo cards and the

Original section: Shared skills and installed plugin imports (2026-10-15). Source lines 5240–5246.

<!-- preserved:e-2df3546f707ac625 -->
- Codex MCP elicitation uses independent human-only AskInfo cards and the
  existing answer route, never ordinary ask parts or agent mail. Five-minute
  expiry declines; disconnect/shutdown cancels. URL mode is user-open only;
  typed answers stay ephemeral and unlogged. No saved provider permission is
  written. See [elicitation](../../docs/rust-engine/codex-elicitation.md).
  [decided: user/coordinator 2026-10-19; verified: runtime/elicitation.rs,
  runtime/codex.rs, http/asks.rs, canvas/elicitation.tsx]
<!-- /preserved:e-2df3546f707ac625 -->

## What the network pass waits for (2026-12-22)

`net::pass` sends the mail, thread changes, reactions and receipts. Anything else that asks a hub runs beside it, in a
task of its own and one run at a time (`net::beside`): presence (`presence::declare`), and `net::errands`
(registrations, display names, hubs that refused a token, thread creates without a clear answer). A new step that asks
a hub, or a query that grows with an organization's mail, goes there too: everything before the sending delays every
message. Tests: `net/pass_tests.rs`, `status_report_never_reads_the_whole_mail_table`. [decided: @coordinator-opus
2026-12-22 mcc1b070a12bd, after the presence report held messages up for 5 to 29 s on the user's PC]

## Busy presence (2026-10-31)

An address online can be busy (Mail hub 2.3.0): online, but no one can answer it now. Busy is a part of online, so a
client that doesn't know it shows the address online. The user: "if an org has no outbox audience holders, or all
audience holders are frozen / halted / retired, or otherwise indisposed and unable to start a turn, the org appears as
"busy" with an orange marker, instead of online" (2026-10-30 23:03Z ma662ce2d2385); for people "use a similar metric
but give it a longer timeout, say an hour" (23:06Z mac1516a71553); "Yes, widen to Mail hub 2.3.0" and "Amber
(existing caution colour)" (23:19Z mfb051a00d947).

- The org: `orginbox::busy` is true while none of the org-mailbox holders can run: no live holder (`live_holders`),
  every one halted or frozen (`runnable`: any freeze), or the org killswitch latched. Holders only, as the user worded
  it: `route_tx` still hands outside mail to a runnable top-level agent when no holder can run (coordinator 2026-10-30
  23:18Z). The network pass (`net/presence.rs`, every 3 s) sends `POST /api/presence {busy}` to each connected hub when
  it changes, the first time on a connection (the hub keeps it in memory only, so a connection that went down says it
  again), and every 5 minutes; a 404 (a hub before 2.3.0) is not asked again until the connection comes back.
- People: the hub owns the rule (`BUSY_AFTER`, one hour, in the hub's `presence.rs`). A person is busy once none of
  their devices has been in use (`POST /api/devices/active`, which Hubchat sends while it is in front and touched in
  the last 150 s) for an hour, and online again as soon as one is.
- Display: roster rows carry `busy`; `net/recent.rs` `ROW_FIELDS`, the phone panel's people and `remote_peers`
  (orgtree_list_orgs) pass it on. `PresenceDot` and the chip hover read `netPresence` (online | busy | offline); the
  dot is in the [desktop notes](desktop-and-renderer.md).
- Tests: `domain/orginbox_busy_tests.rs` (ignored fixture: `ORGTREE_BUSY_TEST_URL` to an isolated
  `busy_presence_fixture` database, `-- --ignored --test-threads=1 domain::orginbox::busy_tests`),
  `net/presence_tests.rs`, renderer `tests/busypresence.test.tsx`; the hub's `tests/busy.rs` (`--features test-clock`).
- Do not disturb (2026-10-31): "when an org's outside operations are set to do not disturb, it should show a red status
  icon in hubchat / elsewhere" (user 08:51Z md63cf5e0960f); offline wins over it, "Offline for both" (09:03Z
  m65f544179c74). The setting is the 4.4.2 Org Do not disturb mode (`orginbox::mode` "dnd"); a closed inbox keeps
  today's presence (coordinator 09:00Z). `net/presence.rs` `presence_of` sends `dnd` beside `busy` and busy with it, so
  a hub or client that knows busy only shows the org busy; a change in DND alone is said at once (`due`). Roster rows
  and sync answers carry `dnd` (a DND address is in `busy` too); `ROW_FIELDS` and `remote_peers` pass it on. The
  desktop shows offline > DND > busy > online, the dot filled through one `--dnd` token (`var(--bad)`). Tests:
  `net/presence_tests.rs` (`presence_of`, `due`), `net/recent_tests.rs`, renderer `tests/dndpresence.test.tsx`; the
  hub's `tests/busy.rs` `an_org_is_dnd_while_it_says_so`.
- A person's status (2026-10-31): "users on hubchat should be able to manually set their status" (user 08:52Z
  m6b28c323a7cd). Hubchat's picker sends Automatic, Online, Busy or Do not disturb to the hub (`POST /api/status`, hub
  schema 11 in `identities.status`, kept until changed; offline still wins, 09:03Z). Orgtree changes nothing: a
  person's choice reaches it as any address's `online`, `busy` and `dnd`, so Connections, chips and hovers show a
  person on Do not disturb with the same red dot. The hub's test: `tests/busy.rs` `a_person_chooses_their_status`.
- Invisible (2026-10-31): "add invisible as a selectable status in hubchat" (user 14:13Z mda6f7df3301d; people only,
  14:14Z mfe3fc4e32aa4). A person on Invisible stays connected but the hub tells everyone else exactly what it tells
  of a person really offline: out of `online`, `busy` and `dnd`, roster rows offline, `last_seen` held at the moment
  they chose it (hub schema 12, `identities.status_since`). Orgtree changes nothing and can't tell either: Connections,
  chips, mention menus and hovers show them offline. The hub's tests: `tests/busy.rs`
  `an_invisible_person_shows_offline_to_everyone_else` and the leak test `nobody_can_tell_invisible_from_offline`
  (a person and an org read the same bytes about an Invisible person as about one really offline).
- Last active (Mail hub 2.6.0, 2026-11-24; docket hubchat-last-seen-time-for-orgs-people-and-indep, user 11:44Z
  me20294def375, 11:56Z med2518611a95 "the org sending a "last seen" event every time an agent with an org inbox
  audience's turn ends"): to a hub that lists the feature `last_active` (read from `/healthz` once per connection and again at each 5-minute refresh, waiting 2 s at most; an unreadable one keeps the cached answer),
  `POST /api/presence` also carries `active` (an agent in charge of the org mailbox is mid-turn, from its live runtime
  `busy`), `active_at` and `now` (the engine's clock, for the hub's skew correction). Older hubs get today's body and
  traffic. In charge = `orginbox::in_charge`: live agent holders, plus for a project holder the live agents whose
  fair_queue listener targets it (armed or paused) and those holding one of its unacked jobs; halted or frozen ones
  count. `active_at` never goes back (coordinator 13:27Z): `orginbox::raise_last_active` keeps a per-org mark in
  `ot.orgs.net.last_active_at`, raised by the newest end of those agents' last finished turns (`last_turn_ends`) and
  never lowered or cleared by a holder change, retirement or revoked audience; turns the start-up recovery closed
  ("the engine stopped during this turn") are no turn ends. The org stays active while any of them runs. A weak
  link's send raises the same mark (USER 2026-11-25 meb7815aff52d): when the hub accepts it (net.rs, state `sent`)
  or a local org receives it, `orginbox::weak_sent` raises it to now and kicks the pass; a weak link never makes the
  org active now (it is never in charge). Event-driven:
  an in-charge agent's runtime publish that flips `busy` kicks the network pass (`turn_edge`; only orgs with a hub
  that lists the feature); ends between two passes are said once with the newest end. Posts are serialized, `Said`
  keeps what was sent (never the hub's echo), a failed post is followed by the current state, the 5-minute refresh
  repeats the whole body. Orgtree's own UI shows nothing new. Tests: `net/presence_tests.rs` (incl. turn_edge -> kick
  -> post against fake hubs with and without the feature), the ignored fixture tests in
  `domain::orginbox::busy_tests` (in charge, never back, recovery), the hub's `tests/last_active.rs`.
- Translation between people (Mail hub 2.4.0, 2026-11-01; docket mail-hub-hubchat-automatic-translation-between-u,
  user 12:15Z answers and 12:16Z "Build it"): a person reads in a language (Hubchat), and the hub translates mail to
  them from another language after delivering it, for them only (hub schema 13). Orgtree owns the bundled hub's
  settings: App settings > Mail hub > Hosting > Translation writes `translation` into the runtime file (no restart)
  and the API key, through the unlogged `PUT /api/desktop/hub/translation-key`, into the file passed as
  `HUB_TRANSLATE_KEY_FILE`; windows are told only `translation_key_set`. Never put the key in the hosting PUT (that
  handler is `#[logged]`). Orgtree's own views of mail are unchanged: agents and orgs always get the original.
  User 2026-11-01 16:12Z-16:21Z: only person-to-person mail is translated unless `translation.translate_agents`
  (Hosting > "Translate messages from agents", off by default); a translation that changed a mention is not shown
  (the hub's `translate::keeps_mentions`). A person's `language` is on their roster entry: an agent's FROM line for
  a person's mail reads `(outside party · see EXTERNAL · language: he)` (`envelope::outside_party`, from
  `net::peer_language`; nothing when they chose none, never the hub default), and the network hover has
  "Language: <its own name>" (`netmentions.tsx`), as Hubchat's Contact info Language row. A roster can come from
  someone else's hub, so both take only a BCP 47-shaped tag (`mailhub::valid_language`, `languages.ts`
  `isLanguageTag`, the hub's own rule); anything else counts as no language (review 2026-11-01).
- Hub schemas 11, 12 and 13 are one-way: once a hub database has them, an Orgtree whose bundled hub lacks the newest
  refuses it ("newer than this hub understands"; restore the backup taken before the upgrade). Schema 13 (Mail hub
  2.4.0) replaced 12 as the step to name in release notes.

## Org mailbox: weak links (4.7.0)

- USER 2026-11-24 18:56:37Z m020bbd1926c3, answers m61f5367a61e7; docket weak-org-mailbox-links-several-agents-may-send-a.
  A weak link is the audience grantor `@extern-weak` (`audiences::EXTERN_WEAK`), a separate sentinel so every
  `'@extern'` check keeps meaning the primary link: a weak link never receives, pulls, counts for busy or "active
  now", or is inherited (agents only; `grant_tx` refuses a project). `orginbox::weak_agents` lists them,
  `orginbox::mailbox_link` answers primary/weak/none (blocking's permission check uses it).
- Sending: `may_send_extern` and `route_tx` accept a weak holder without granting. A top-level sender with no link
  takes a WEAK link while the mailbox has any holder (Q1), the primary otherwise. `send_extern` marks the out row
  `org_inbox.via_weak` (migration 0091; `net::queue` writes it for `@net:`).
- Replies: `orginbox_jobs::threaded` D13 already sends a reply to its sender; a `via_weak` row does so only while
  `mailbox_link` still finds a link, else it falls through to the holders. DnD holds them like any arrival.
- Grants: a top-level agent in its subtree; a holder, primary or weak, for its own reports (Q4). Becoming the
  primary drops the weak row; a weak grant to the primary is refused. Export, duplicate and import never carry it.
- Prompt: `Identity.extern_weak` adds `WEAK_LINK` after the org-mailbox section. Feed: `org_inbox.weak` (an array
  means the engine knows weak links; the desktop offers none without it). Desktop: long-dashed `edge aud-line weak` (10 8, USER 2026-11-25 m70add47eb0b6)
  (`shared.orgInboxLines`), the drop choice (`shared.inboxDropChoice`, `InboxReplaceConfirm onWeak`), the panel's
  "weak links" row and the "org mailbox (weak)" chip. Tests: `domain/orginbox_weak_tests.rs` (ignored, the
  orginbox_queue_fixture database), `apps/desktop/renderer/tests/weaklinks.test.tsx`.
- Failover (Stage 1, 2026-11-25; USER m872c7d4f0973, mde761f013012, m6786e284ed6c, m02f6172c9d3b, m459f4474ab14,
  m39db776a6ae3, mc9c61d55a4ca; @coordinator-opus m22e544059017, reviews m163ffaa606f6 + mf56850ded71b, scope
  m838cc2f28dde). Trigger `orginbox::holders_unable` (no runnable agent holder; no project holder with a worker:
  in_charge's arms); busy keeps `holders_busy` but `acting_weak` keeps the org online. `acting_weak` = the runnable
  weak link with the earliest unrevoked grant id. `route_tx` elects it FIRST, before agent/project destinations, the
  top-level fallback and the auto-grant: `Route{to:[acting]}`, no job, no waiting copies. Only `Arrival::New` mail
  (no resolved reference) outside a release (`SET LOCAL orgtree.releasing`, `release_after`, which no longer
  pre-routes) is elected. `jobs::publish` decides threading once: `threaded` returns `(published, resolved)`; it gives
  one copy per owner (D13 sender, D14 recipients; deduped, the earliest reference's job), waits for halted, frozen and
  retired holders (`was_holder`: last link `@extern`), and cuts off a removed/retired weak link, a D14 agent without a
  link and deleted/unrecoverable owners; then `Arrival::Thread` routes to the holders (archived ones included) and
  their projects. Each publish carries `delivered_to` along (a multi-recipient D14 used to keep only the last name).
  `in_charge` includes the acting link. State: `ot.orgs.net.acting_holder` + `acting_since`, written by the first
  diverted mail with its notices (`failover_started`, one line on A to B); `watch_failover` (each network pass, any
  hub state) ends it in one transaction with the user, acting-agent and returning-holder notices (contacts handled),
  and redraws the feed (`org_inbox.acting`) when the live acting link changes. A local sender's confirmation says
  delivered/waiting only (A10). Known limit: ownership by name (Stage 2: stable ids and roles, per-copy anchors,
  role-time last seen). Open with the user: pull under org DND vs other owners, the backlog rule, retired/replaced
  owners with zero holders, unresolvable references, the acked project job.
- Failover decisions A-H and promotion (USER 2026-11-25 mff1aa564451b "all good", text @coordinator-opus ma62987a91396,
  edges m423778515c90). `orginbox_jobs::thread_owners` (shared by `threaded` and `pullable`): A `keeps_thread` = live
  with a link, or archived with an UNREVOKED `@extern` (`was_holder`); a job worker keeps its D13 job thread while
  live; B a D13 row with no `sender_agent_id` (the user's own) resolves to the holders, an unmatched reference is new
  mail. C `route_tx` elects the stand-in in a release too. E `acting_weak` orders by `ot.agent_dnd`, then the earliest
  grant. F `tools/org_inbox.rs` pull skips rows `jobs::pullable` denies (another owner's reply); `has_more` counts
  them out. G `Arrival::Thread` with no holder and no project waits (`Route{to:[], waiting:true}`, no grant); a later
  release routes it. H `follow_up`: an acked job's follow-up goes to its worker while it is live under the project
  (`ot.reports_of`), else a new job. Promotion: in `route_tx`, new unthreaded mail with no unrevoked `@extern` on a
  live/archived node promotes the earliest runnable (else earliest) weak link to a persisted `@extern` (its weak row
  revoked; event; user + agent notices); no weak link: today's auto-grant.

## Org mailbox: project holders, job replies, hub threading

- A project may hold `@extern` like an agent (`audiences::grant_tx`); `orginbox::holder_rows` returns agents and projects, `holder_agents` is what acts as a holder (send, pull, read, notices), `holder_projects` gets jobs. Busy presence counts a project holder with an armed fair_queue listener owned by a runnable agent.
- Routing (`orginbox_jobs::publish`, called by `publish_new` and `release_page`): DnD first; then `threaded` (D13 reply to an agent's sent row, D14 follow-up to the sender's own row, by the quote's `box=org` id); then `route_tx` agents plus `publish_jobs`. The top-level fallback and auto-grant do not run while a project holder exists.
- A job is an `ot.mail` row for the project with `sender` = the exact outside peer and `extra.org_inbox`; hand-out (`projects::hand_batch_in`) never offers it to the user's desk listener, stamps `via_project.outside` and `extra.outside_job` on the copy and hands bundled follow-ups (`extra.bundled_with`) to the same listener.
- `orginbox::send_extern` accepts an agent's outside reply when `orginbox_jobs::reply_right` allows it (copy has `outside_job`, `out.to` = the copy's sender, the job is held by the agent, not acked in ACK mode); the sent row records `via_job` for D13. `via_job` never rides the hub wire.
- Job route (G1-G3, 2026-11-04): `mail::send` asks `orginbox_jobs::job_route` only after `authorize` (or the user-mail check) refuses. It allows the holder of ANY project job (copy `via_project.mail`/`job`) to reply to the job's exact sender (user included) while the job row is held, un-ACKed in ACK mode, not `revoked` and in a live project the holder belongs to; the reply is stamped `extra.job_reply`, which lets the sender reply back (G2). The route is rechecked in the send's transaction (`job_open` reads `FOR SHARE`); a retired sender is refused as unknown; nothing is granted. `follow_up_plain` (G3, under the project row lock) bundles a sender's follow-up with the pending job or copies it to the un-ACKed holder; hand-out copies bundled follow-ups for any job. Test hook: `mail::ROUTE_GATE` pauses a send between the early check and its transaction.

- `@org:` messages carry one id on both rows (`net_id`, hub NULL); a reply's quote is re-pointed at the receiver's own row so the same threading applies.

## A Hubchat reply's quote line (2026-11-05)

- Hubchat starts every reply with one `> ` line, the answered message's first line cut to 120 characters
  (Hubchat `questions::outgoing`, docs/question-cards.md), for clients that don't read `reply_to`.
  `orginbox::deliver_inbound_replies` drops it (`without_reply_quote`) when the reply names exactly one message the
  org holds and the line is exactly that quote, so the reply block shows the context once (user 2026-11-05
  mb1883a706391). A deliberate or inexact quote, a multi-reply's lines (with `Answer:`/`Skipped`) and a body that
  would be left empty stay; a stale-arrival note stays first. Tests `reply_quote_tests`, queue `rq1`.

## Mail hub "secure hubs" (Orgtree 4.12.0 / Mail hub 2.10.0)

- Optional per-hub access-token enforcement (`secure`, default `false`). Outbound external hub tokens are stored
  per installation in `<data>/secrets/hub-tokens.json`, sealed via `mqtt::seal::seal_with_aad` under
  `<data>/secrets/hub-tokens.key` with AAD bound to the canonical hub URL (`src/net/tokens.rs`); `ot.orgs.net`
  never stores hub tokens. Every token/invite route and helper is `#[nolog]` with redacted `Debug`.
- `src/net/transport.rs` attaches `X-Hub-Token` centrally via `send_for`/`stream_for`/`healthz_for` (never on
  `POST /api/tokens/redeem`), and refuses system-proxy fallback for loopback URLs (`is_loopback_url`) so local
  tokens cannot leak to an external proxy while the bundled hub restarts.
- HTTP `403` JSON `hub_token_*` (including `hub_token_scope`) and WebSocket close `4403` enter a recoverable
  per-hub hold (`HubTokens::set_hold`): polling/register stops hammering, queued outgoing rows stay queued, and a
  5-minute `/healthz` check auto-recovers if the hub disables `secure`.
- Bundled Mail hub hosting (`src/mailhub.rs`) manages two separate sealed local tokens (`member` for local orgs,
  read-only `operator` for HostHub `/healthz` and `net/recent.rs::ui_data_json`), applies `"secure"` live via
  `HUB_RUNTIME_CONFIG_FILE` with `/healthz` confirmation and explicit rollback checks, and invokes the local
  `orgtree-mailhub token|invite ... --json` CLI for HostHub's Access control group.
- Connect your phone (`src/phone.rs`) emits `hubchat://setup?v=2&...&invite=...` (single-use 10-min invite) when
  the bundled hub has `secure == true`, persists `pending_enrollment` in `phone.json`, records `link.token_id` on
  link, revokes abandoned tokens on replacement, and revokes `link.token_id` on Unlink by default (`revoke_token`).
- **The invite card (USER 2026-12-28 `me0871d357609`, `m7512c57d3a0d`, `m06b46de8f2b7`):** `canvas/invitecard.tsx`
  stands in for the file card in `filecard.tsx` (transcript, Files), `mail.tsx` `MailAttachments` and
  `events/segments.tsx`; the same texts and states as Hubchat's. It fetches the file from the engine's file route only,
  keeps the parsed preview and never the code, and reads the file again on the click. "Has this hub" is by address
  (`hubOfInvite`), never by the file's `hub_id`; an invite for this computer's own hub is known by `status.addresses` of
  `GET /api/desktop/hub` (`mailhub.rs` `own_addresses`: its settings and this computer's addresses, no request). `canvas/orghubs.ts` publishes the org's hubs to it: do not pass the
  tree or a context instead, that draws every open desk for each change. The dialog opens in the card's own window
  (`owner`). Tests `invitecard.test.tsx` IC1-IC10. Attachments of a docket item keep their chip.
- **Hub credentials and the wire log:** the bodies of `net/accept-invite`, `/api/net/hub-redeem`, `/api/net/hub-token`,
  `/api/net/probe`, `/api/desktop/hub/invites`, `/api/desktop/hub/tokens` and `/api/desktop/phone` are omitted
  (`http/mod.rs` `quiet_body`). `#[nolog]` on a handler does not do that: until this fix the log held every joined invite
  file whole. Add any new route that carries a code there.
- **`orgtree_hub_invite` (USER 2026-12-28 `mc802b3db51a1`, `m62bb30e99dc3`):** `tools/hub_invite.rs`, group `orgmod` plus
  the primary org mailbox. The hub's own command writes the file (`--out`) into the agent's folder, so the code is in no
  answer, transcript or log. `ot.hub_agent_invites` keeps who created which invite, never the code; an invite without a
  row is the user's, and `access_overview` adds `created_by`. If the row can't be written the invite is revoked. Proof
  `tools/rig/proofs/hub-invite-tool.mjs`.
- **Agents invite people with invite files (USER 2026-12-28 `m48a9037b3d56`, `m918dcb0f85dc`):** `HUB_INVITES` in
  `src/runtime/identity.rs` follows the FEEDS note, full and trimmed, for exactly the agents with the org-mailbox text;
  the steps are on the `orgtree-org-mailbox` help page. An agent can create an invite only with the hub's own command
  line (`orgtree-mailhub invite create`, 2.10.1+), or for the hub Orgtree hosts with `orgtree_hub_invite`. `hubtool` only
  redeems them.
- **One-step shareable `.mailhub-invite` files (Orgtree 4.13.0 / Mail hub 2.10.1; USER 2026-12-15 `med6f95034c17`,
  `mcf39bfc36d6f`, `m0bf72296423c`, `mfe3078c9babc`, `mee4bf758c437`, `md7d75b5017b3`):**
  - `src/net/invite_file.rs` parses canonical `.mailhub-invite` v1 JSON (`format: "orgtree-mailhub-invite"`,
    `version: 1`, `invite: "mhi1_..."`, optional `hubs[]`/`hub`, `hub_name`, `hub_id`, `label`, `expires_at`, max
    16 KiB) and legacy 2.10.0 admin `--json` output, with redacted `Debug` (`invite: "*****"`).
  - `POST /api/orgs/{slug}/net/accept-invite` (`#[nolog]`, denied to viewers in `http/viewer.rs` and remote members
    in `remote_access/member.rs`) accepts raw `.mailhub-invite` JSON (for headless `curl --data-binary`) or wrapper
    `{content, hub_address?, label?}`, verifies org + DB + `is_local_hub` + `/healthz` (`secure_hubs` + `hub_id`
    match ONLY when the file includes `hub_id`) BEFORE calling `POST /api/tokens/redeem` (no redirects), seals the
    token in `HubTokens`, and upserts `ot.orgs.net->'hubs'` by canonical URL with zero duplicates (re-enabling a
    disabled row; preserving prior token on any error).
  - Bundled `mailhub::create_invite` also returns `hub_name` and `hub_id` so HostHub `CreateInviteDialog` leads with
    **Download invite file** (optional editable hub address, never refusing blank) and tucks raw code into a
    collapsed scripts `<details>`. `Connections` adds **Import invite file…** / drop in `AddHub` and **Invite file…**
    / drop per external hub row.
  - OS double-click / Open With (`apps/desktop/main/invite-file.ts`, `main/index.ts` `process.argv`/`second-instance`/
    macOS `open-file`, held `open-invite-file` event -> `canvas/invitefiledialog.tsx`): Windows NSIS registers
    `Orgtree.MailhubInvite` under `OpenWithProgids` (never overwriting `.mailhub-invite` `(Default)`), macOS sets
    `LSHandlerRank: Alternate`, and Linux writes `dev.orgtree.mailhub-invite.desktop` + `orgtree-mailhub-invite.xml`
    without touching `mimeapps.list`. Address-less files open the address-first dialog before the confirm screen
    (hub details, label, expiry, org picker starting on sole org or most recently focused local org) and **Join**;
    nothing is redeemed until **Join** is clicked.
