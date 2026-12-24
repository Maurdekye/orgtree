# Hub threads (Orgtree 4.9.0, Mail hub 2.7.0)

A thread is a named side conversation between two hub addresses. Mail that names no thread is the main
conversation, as all mail was before. This page is the engine and desktop contract for threads in Orgtree.
The hub's side is the mail hub's `docs/v2-additions.md`, section "Threads" (feature `threads`, schema 19).

[decided: user 2026-12-03 15:57Z m-thread request, plan approved 19:41Z m3bdf028e3871 with Amendments 1 and 2;
docket implement-threads-mail-hub-2-7-0-hubchat-1-6-0-o]

In code and in the schema the thing is a **hub thread** (`hub_thread`), because "thread" already means reply
ownership in the org mailbox (`orginbox_jobs::threaded`, D13/D14). User-facing text says "thread".

## 1. What the hub gives (summary of its contract)

- Feature `threads` in `/healthz.features`. Only a hub that lists it is asked for anything below.
- A thread's key is the pair of addresses and a name: `^[a-z0-9]+(-[a-z0-9]+)*$`, 1 to 64 characters.
- Thread object: `{id, with, peer_owner, thread, state: "open"|"closed", rev, created_by, created_at, state_by, state_at}`.
- `POST /api/threads {with, thread, op}` creates (200 `{thread, created}`; same `op` again: `duplicate`; the name
  exists: 409 `{detail, thread}`). `POST /api/threads/state {with, thread, state, if_rev}` closes or reopens (200 `{thread}`). The engine sends `if_rev`, the revision it knows of that hub's copy: a thread the other side changed in the meantime answers 409 `{detail, thread}`, keeps its state, is recorded as the hub has it, and the caller is told (review 2026-12-04).
  `GET /api/threads?with=&state=open|closed|all&q=&after=&limit=` lists with `unread`, `last`, `status`.
- `POST /api/threads/send`: the ordinary send body with the thread's name in `thread_id`. Unknown thread: 422 with
  `unknown_thread`. A 404 on this route means an older hub. Plain `POST /api/send` always files into the main
  conversation. A new message into a closed thread reopens it.
- Thread news: the poll takes a JSON body `{"threads": {"<our address>": "<cursor>"}}` ("" from the start) and then
  answers `"threads": {"<our address>": {cursor, changes: [T | {id, with, thread, gone: true}], more, reset?}}`,
  names each polled message's thread in its envelope key `thread`, carries `active_at` on thread objects (Mail hub
  2.8.0 `client_kinds`), and carries live per-thread active peers `"thread_active": {"<our address>": {"<with>": ["<thread>", ...]}}`.
  The stream's poll frame takes the same `threads` in its body. A caller that does not ask gets exactly the 2.6 answers.
- Per-thread activity (`client_kinds`, Mail hub 2.8.0; legacy `thread_status` is retired): an org reports with
  `POST /api/presence`: `"thread_active": {"<with>": {"<thread>": {"active": b, "active_at"?: RFC3339}}}` alongside
  `"now"`. Live `active` is memory-only on the hub and ends on offline; `active_at` is kept monotonically on the
  thread row (`lo_active_at`/`hi_active_at`) strictly for per-thread last-seen display.
- History, conversation list and delete take `thread=<name>` or `main=1`. Typing may carry `thread`.

## 2. Storage (migrations 0095, 0096, 0097 and 0098)

- `ot.hub_threads`: what each hub says of the threads this org has there (thread news), one row per
  `(org_id, hub, peer, name)`; `peer` is `@net:<address>` as in `ot.org_inbox.peer`; `hub_ref` is the hub's id of
  the thread (a name used again is another thread); `open`, `rev`, `created_by/at`, `state_by/at`;
  `peer_active_now`, `peer_active_at` (the contact's per-thread active / last-seen state; `peer_listening` is retired
  and kept NULL since migration 0098); `our_active_at` (monotonic per-thread high-water mark for this org's turns
  and sends in the thread); `stale` (a row from before that hub's news started over, until the hub names it again).
- `ot.hub_thread_links`: who handles a thread inside the org. `(org_id, peer, name, node_id, role)`, `role`
  `primary` (the binder: an agent or a project; at most one live row per thread unless the org allows several
  org-mailbox holders, section 15) or `weak` (an agent, any number);
  `granted_by`, `granted_at`; `pending` (create-and-bind noted, the hub has not made the thread yet);
  `create_op`, `create_hub` (the operation id a pending create goes to the hub under, and the hub it was sent to:
  `settle_pending` asks that hub about that operation each network pass once the links are a minute old; made: the
  links stand after the asker's right is checked again; another's name or a refusal: dropped; no clear answer: kept);
  `ended_at`, `ended_why`. Keyed by the node's id: a rename or a move keeps the link. A node is never both binder
  and weak link of one thread. A link is by `(peer, name)`, so it covers the thread on every hub that holds it.
- `ot.hub_thread_requests`: thread audience requests (section 8), keyed by `(org_id, peer, name, grantee_id, role)`.
- `ot.hub_thread_presets`: what a template brought (section 10): a name and its links, no contact.
- `ot.org_inbox.hub_thread` (text, NULL: the main conversation): the thread a received or sent row is in.
  `ot.org_inbox.via_thread_weak` (bigint, the `hub_thread_links.id` a sent row went out over, NULL otherwise).
  `ot.org_inbox.thread_held` (a received row held while its thread's create-and-bind is pending).
- The thread-news cursor per hub is kept in `ot.orgs.net -> 'thread_cursors' -> '<hub id>'`.
- Nothing here is exported, duplicated or imported. A template may carry presets (section 10).

## 3. Engine modules and who owns which file

| Module | Holds |
| --- | --- |
| `migrations/0095_hub_threads.sql` | the schema above. Frozen as the 4.9.0 alpha shipped it: a database made by the alpha records its checksum |
| `migrations/0096_outside_job_copies.sql` | the index of outside job copies by recipient and turn (`mail_outside_job_copies`), which replaces 0095's `mail_thread_job_copies` |
| `migrations/0098_hub_threads_active.sql` | `peer_active_at` and `our_active_at` on `ot.hub_threads` (Mail hub 2.8.0 `client_kinds` per-thread last seen) and clearing retired `peer_listening` |
| `migrations/0099_hub_thread_pictures.sql` | `peer_owner` and `picture_meta` on `ot.hub_threads`, plus bounded `ot.hub_thread_pictures` cache (Mail hub `thread_pictures` feature) |
| `migrations/0101_hub_thread_of.sql` | logical thread conversation token `thread_of` on `ot.hub_threads` and `ot.org_inbox` so pre-cutover replies survive hub turnover without reviving dissolved threads |
| `net/threads.rs` | the hub calls (create, state, send route), the poll body and the news/status answers |
| `domain/hub_threads.rs` | catalog writes from news; the read API below; routing in (`route_in`); the send plan (`plan_send`); the status report (`status_report`); lifecycle (`node_gone`, `thread_gone`) |
| `domain/hub_thread_ops.rs` | the permission table (section 6) and the operations: create, create-and-bind, grant, revoke, move, close, reopen, request, deny, presets |
| `tools/thread.rs` | `orgtree_thread` |
| `http/hub_threads.rs` | the desktop's routes (section 11) |

### The read API of `domain/hub_threads.rs` (other modules use only this)

```rust
pub struct Link { pub id: i64, pub node_id: i64, pub node: String, pub kind: String /* agent | project */, pub role: String, pub granted_by: String, pub pending: bool }
pub struct ThreadView { pub peer: String, pub name: String, pub open: bool, pub hubs: Vec<String>, pub known: bool,
    pub binder: Option<Link>, pub weak: Vec<Link>,
    /* our side, local canvas dimming + turn activity */ pub listening: bool, pub active_now: bool,
    /* the other side's per-thread active / last-seen (Mail hub 2.8.0) */ pub peer_active_now: bool, pub peer_active_at: Option<DateTime<Utc>>,
    pub created_by: Option<String>, pub state_by: Option<String>, pub state_at: Option<DateTime<Utc>> }
/// name grammar
pub fn valid_name(name: &str) -> bool;
/// '@net:<address>' from '@net:x', 'net:x' or a bare address; refuses '@org:' (threads are hub mail only)
pub fn peer_of(to: &str) -> Result<String>;
pub async fn list(c: &impl GenericClient, org: i64, peer: Option<&str>) -> Result<Vec<ThreadView>>;
pub async fn get(c: &impl GenericClient, org: i64, peer: &str, name: &str) -> Result<Option<ThreadView>>;
pub async fn binder(c: &impl GenericClient, org: i64, peer: &str, name: &str) -> Result<Option<Link>>;
pub async fn weak_links(c: &impl GenericClient, org: i64, peer: &str, name: &str) -> Result<Vec<Link>>;
/// every live link of a node (its audiences list, the desk header, ORG STATE)
pub async fn links_of(c: &impl GenericClient, org: i64, node_id: i64) -> Result<Vec<(String /*peer*/, String /*name*/, String /*role*/)>>;
```

## 4. Routing

### In (`orginbox_jobs::publish`, after the org's own gates: closed mailbox, lockdown, Org Do not disturb)

A received row with `hub_thread` set whose thread has a binder or weak links is routed by `hub_threads::route_in`
FIRST, before `threaded` (D13/D14) and `route_tx`:

1. **A reply to a weak thread link's message**: the row quotes (`box = org`) one of this org's sent rows of the same
   peer and thread whose `via_thread_weak` link is still live. It goes to that agent. An agent binder gets one
   passive copy (a notice-kind copy that does not wake it); a project binder gets no job.
2. **Bound to an agent**: one copy to that agent alone. No holder copy, no failover, no promotion: it waits for a
   halted or frozen agent. This wins over D13/D14, also for a reply quoting a holder's message.
3. **Bound to a project**: the queue's own rules, within this thread: a reply quoting a worker's job reply goes back
   to that worker (D13 `via_job`), a follow-up quoting the sender's own earlier message follows its job (D14
   `follow_up`), anything else is one new job in the project's queue (`extra.org_inbox` carries `hub_thread`).
   No holder copy.

**A thread without a binder is bound first** (USER 2026-12-04 m3f1af8bc29a9; this replaces the plan's "unbound
threads go to the mailbox holders"). It happens when the row ARRIVES (`orginbox_jobs::bind_thread`), also when the
row is then kept back for Org Do not disturb or behind a backlog: a held row is its binder's to pull and to be
handed when Do not disturb ends, never a holder's to take unbound (review 2026-12-04). Before the cases above are
looked at, `hub_thread_ops::bind_on_first_mail`
gives a thread that the catalog has, and that has neither a binder nor a pending create-and-bind, its binder, in
the same transaction, as `@system`:

1. the org mailbox's holder, agent or project (`orginbox::holder_rows`: the newest grant first);
2. else an agent with a weak link to the mailbox (one that can run first, then the earliest grant: the promotion
   order of `route_tx`);
3. else a top-level agent (one that can run first, then by its place among its siblings).

A node that holds a weak link to this very thread is passed over. The holders get one note and the new binder one
(a holder that became the binder gets one, not two), `thread.bound` is emitted and `thread_bind` is audited with
`auto: "first mail"`. The mail is then routed by the binder like any other. With nobody to bind (no holder, no
weak link, no top-level agent that is not a weak link of the thread) nothing is written, and the row goes on as
the mailbox's mail does (`threaded`, then `route_tx`), D13/D14 looking only at rows of the same conversation
(same peer and the same `hub_thread`, NULL included). Mail that names a thread no hub has told the org of binds
nothing.

- **Only today's thread, and only when proven.** A row records the thread it came in (`thread_refs`). Mail of a
  thread that was removed, handled after another thread took its name (it was held, or waited), neither binds
  that thread nor is delivered into it (`hub_threads::row_in_todays_thread`, checked by `bind_thread` and
  `route_in`): it goes as the mailbox's mail does, and an answer to it is refused as before. A row with NO
  recorded thread proves nothing: it is never bound or delivered through a current thread on its name alone and
  stays the mailbox's, as history (@coordinator-opus and @threads-astra 2026-12-04). The Do not disturb list and
  pull (`tools/org_inbox.rs`) choose rows by the same rule in SQL (`ROW_IN_TODAYS_THREAD`), and
  `jobs::pullable` gives an agent that is there only as a binder nothing but its own thread's proven mail.
- **A request for that binding is settled** by it as granted (`settled_by` `@system`), with
  `thread.audience.granted`, and the agent that asked is told when it is not the binder's own desk.
- **Waiting thread mail with no mailbox holder** is looked at by every release pass: the thread is bound once
  somebody can be (a top-level agent that joined), and the mail handed over; a thread row that still has no
  handler stays waiting, and the pass grants no mailbox audience (plain waiting mail still waits for a holder).

`delivered_to` is written as for any row. `thread.mail.waiting` is emitted for each real recipient (section 7).

A row that arrives while its thread's create-and-bind is `pending` is stored with `thread_held` and released once,
to whoever is then entitled, when the pending link is settled or dropped.

### Out (`mail::send` to `@net:` with a thread)

`hub_threads::plan_send` decides, in this order, whether the sender may write to `(peer, thread)`:

- the message names a thread (`thread`), or it replies (`reply_to`) to a row or copy that is in a thread: then the
  reply stays in that thread. Naming another thread than the answered mail's is refused.
- **the thread has no binder: refused for everyone** (USER 2026-12-04 m3f1af8bc29a9: "you should not have been
  able to reply to this thread without a binder"), the engine's own send included (`plan_free`). A user-origin
  outside send is refused before that, in `orginbox::send_extern`, thread or not (USER 2026-12-04 m20523d325eef:
  "the user shouldnt be able to send into the org mailbox or a thread directly at all"). The refusal says
  how the thread gets one: `orgtree_thread action=grant`, or the contact's own mail in it. `recheck_send` holds
  the binder's row `FOR SHARE` in the queueing transaction for every right.
- a mailbox holder (primary) or a top-level agent: any thread that has a binder.
- the thread's agent binder: its thread. A worker of the bound project: only through its job (D10 `reply_right`),
  and the answer goes out in the job's thread; the right ends when the thread is unbound, moved or the project
  retired (rechecked in the send's transaction).
- a weak thread link: its thread; the row records `via_thread_weak`.
- an org-mailbox weak link: no thread (it wrote in threads nobody was bound to; nobody writes there now).
- an agent whose only outside right is a thread link and that names no thread and replies to no thread mail is
  refused, and the refusal lists its threads.

When someone other than the agent binder writes in a bound thread, the agent binder gets one passive copy.
The hub is told the thread's name and nothing else (`thread_id` on `POST /api/threads/send`); `via_thread_weak`,
the binder and `delivered_to` never ride the wire. A thread row is only ever sent through the thread route: a hub
without it (404) fails the row with a clear error, it is never retried as a plain send.

### Pull under Org Do not disturb (`tools/org_inbox.rs`)

A holder never pulls mail of a bound thread nor a reply that belongs to a weak thread link. A bound agent may pull
only its own thread's mail, and not a weak link's reply. Projects, workers and weak-link agents do not pull.

## 5. Listening and "active now" (`hub_threads::status_report`, sent by `net/presence.rs`)

| Thread | listening | active_now |
| --- | --- | --- |
| not bound (the report's `default`) | today's routing would deliver a new outside message to an agent that can run (a holder, a worker of a project holder through relays, the acting holder, the top-level fallback) | whoever holds the mailbox's mail is in a turn (`orginbox::in_charge`) |
| bound to an agent | the agent is live, not halted, not frozen (its own Do not disturb does not count) | the agent is in a turn |
| bound to a project | an agent that can run has an armed `fair_queue` listener on it or on a project reached from it through relays | a worker is in a turn and holds a job of this thread (ACK: open; round-robin: delivered in this turn) |
| Org Do not disturb, closed mailbox, kill switch | false for every thread | a turn already running finishes (`active_now` stays true until it ends); closed mailbox or kill switch: false |

Weak links never count. Local `listening` stays inside Orgtree (canvas chip dimming and local `side: "us"`
`thread.listening.changed` events); legacy `thread_status` is retired and never sent over the hub wire.
To hubs that advertise `client_kinds` (Mail hub 2.8.0), `net/presence.rs` sends `thread_active` (`active` and
monotonic `our_active_at`) strictly for per-thread "active now" / "last seen". `our_active_at` is persisted at
real turn completion (`hub_threads::record_turn_end` for direct agent binders, bound-project workers whose
thread job was open or handled in that turn, and mailbox holders/workers for unbound threads), caught up from
direct binders' and holders' finished turns in `status_report` (workers' missed ones at the engine's start and every
5 minutes: `WORKED`, which reads the projects' own mail only, never all of `ot.mail`), and updated on outbound sends from the hub's original
`received_at` (`hub_threads::thread_sent`, adjusted for hub clock offset; duplicate retries never advance to
local retry time). `net/presence.rs` places all live `active: true` threads first on every post and drains
unacknowledged `our_active_at` timestamps in bounded `MAX_OVERRIDES` pages. The contact's per-thread activity
is kept in `ot.hub_threads.peer_active_now` and `ot.hub_threads.peer_active_at`, masked per-hub under closed
lockdown and merged across hubs after normalizing for hub clock offset.

## 6. Who may do what (`hub_thread_ops`)

| Action | Who |
| --- | --- |
| bind or unbind an agent or project | any superior of that agent, or any agent above that project, at any depth; a primary org-mailbox holder; a top-level agent; the user. The agent may give up its own binding. A project's members never manage its binding. |
| move a bound thread | someone with that right over both the old and the new binder |
| create and bind in one step | anyone who may bind that node (also a superior with no mailbox link) |
| create without binding | the user, a top-level agent, a primary mailbox holder |
| close or reopen | those who may create with that contact, the bound agent, anyone who may bind its binder, the user. Never a weak link. |
| add or remove a weak link | unbound thread: anyone who may bind that agent. Bound thread: someone with that right over both the agent and the binder; an agent binder may add its own reports. A superior may create a thread and add its report as a weak link in one step. The weak-link agent may give up its own. |
| ask for a link | any agent for itself (primary or weak); a project's manager for the project (primary) |

Nothing can be bound while the org mailbox is closed. The mailbox holders get a passive notice of every bind,
move, unbind and weak-link change, naming who did it; a bound project's notices go to its manager. The right to
bind gives no right to read or write the thread. A binding gives that thread and nothing more.

Lifecycle: a halted or frozen binder keeps its thread and the mail waits. A retired or deleted agent, or a retired
or dissolved project, ends its links (`node_gone`): later mail goes to the mailbox holders, who are told. A closed
thread keeps its links. A thread removed from every holding hub (full dissolution: `gone` on the last hub; removal on
one hub while another still holds it keeps the thread, links and reply continuity intact) ends its links (`thread_gone`),
the holders are told, and a thread made later under the same name does not get them or old reply continuity back.

Re-binding hands on what the old binder never got (USER 2026-12-20 08:40Z, docket
`threads-mail-left-undelivered-for-an-agent-that-c`: mail waiting for a frozen or halted binder was stranded when the
thread moved). Whenever a binder stops being one (a grant moves the thread, a revoke, `node_gone`) and when the next
mail binds a thread that has none, `hub_threads::hold_stranded` takes back every UNREAD direct copy of today's thread
held by an agent that was once its binder and is not one now (`state = 'retracted'`, `extra.thread_moved`) and drops
its name from `delivered_to`. A row nobody else got is kept back (`thread_held`): the held path (`release_held`
right after a grant or revoke, else the network pass's `sweep_held`) hands it on in arrival order to whoever the
thread goes to now, binding it first in the usual order when it has no binder, and later mail of the thread waits
behind it. What the old binder read stays its history; a binder that thaws later gets nothing twice. Passive copies,
rows pulled, read, set aside or held for Do not disturb, and a project binder's queued jobs are not moved. With
several binders, a row another binder already got is not sent again; only the leaving binder's unread copy goes.

## 7. Events (watched with `orgtree_watchdog kind=event`)

`thread.created`, `thread.closed`, `thread.reopened` (payload `by`: `us` or `them`), `thread.removed`,
`thread.bound`, `thread.unbound` (`binder`, `kind`, `replaced`), `thread.weak.added`, `thread.weak.removed`
(`agent`), `thread.audience.requested`, `thread.audience.granted`, `thread.audience.denied` (`requester`, `role`),
`thread.mail.waiting` (`route`: `binder`, `project`, `weak` or `mailbox`), `thread.listening.changed` (`side`: `us`
or `them`; `state`: `active`, `inactive` or `unavailable`). Every payload has `peer` and `thread`, and never
message text, a quote, a file name or a reason.

- `thread.mail.waiting` is seen only by an agent that receives that mail (the bound agent, the worker that takes
  the job, a weak-link agent for a reply to its own message, an agent binder for its passive copy, a primary holder
  for an unbound thread). Not for outgoing mail, not while Org Do not disturb holds the mail.
- The others: agents linked to the thread, agents that may manage its links, primary holders, top-level agents.
  A weak-link agent sees its own link's changes and the thread's state; a requester the decision on its own
  request; a former grantee the event that ends its link; an org-mailbox weak link the unbound threads.
- Checked when matched and again when delivered. "Active now" changes are not events.

## 8. Requests

`orgtree_thread action=request peer= thread= role=primary|weak reason=` (an agent for itself; a project's manager
for the project with `project=`). Decided by the requester's nearest ancestor that may make exactly that grant
(walking up: the binder itself, a primary holder, the lowest agent above both the requester and the binder, the
requester's top-level agent), else the user. Only a matching grant settles it and wakes the requester;
`action=deny` refuses. The requester learns only the outcome. A thread that does not exist yet may be requested;
granting it is create-and-bind. Shown in the "Audience requested" card and the Threads tab. No docket entry.

## 9. References

`@thread:<org>/<contact address>/<name>`, link `orgtree://thread/<org>/<contact address>/<name>`. `<org>` as the
other tokens' org, `<contact address>` a hub address (`[a-z0-9][a-z0-9._-]{0,127}`), `<name>` the thread grammar;
the same start and end rules as the other references. A chip that opens the org mailbox window at that thread.
It resolves against the thread that has that contact and name now (unknown or removed: unavailable). It never
creates, reopens, binds or requests, never falls back to the main conversation, and grants nothing.

## 10. Templates

"Save as template" gains "Include threads" (off). Saved per open thread that has a binder or weak links among the
saved nodes: its name, binder and weak-link agents; at most 25; never a contact, hub data, mail, status, requests
or who granted what. In the new org a preset is inert until `orgtree_thread action=create peer= preset=<name>`
(or "Use with a contact…") applies it as an ordinary create-and-bind, checked against section 6 then; a missing
node is skipped with a warning; two presets of one name need the caller to say which. A thread-event watchdog
whose filter names a thread or a contact is left out of a template with a warning.

## 11. What the desktop reads and calls

Feed group `org_inbox` gains `threads`: an array (its presence tells the desktop this engine knows threads) of
`{peer, name, open, hubs, known, binder: {name, kind, pending}|null, weak: [{name}], listening, active_now,
peer_active_now, peer_active_at, state_by}` for every thread with a link or that is open, capped at 500, and
`thread_requests` (the pending requests the viewer decides) and `thread_presets`.

Routes (desktop auth, `http/hub_threads.rs`), each the same operation as the tool with the user as the actor:

- `GET  /api/orgs/{slug}/org_inbox/threads` the whole list (open and closed), with links and active picture metadata (`picture: {revision, sha256, width, height, bytes} | null`, no bytes).
- `POST /api/orgs/{slug}/org_inbox/threads` `{action, peer, thread, agent?, project?, role?, preset?, reason?}`
  with `action` one of `create`, `grant`, `revoke`, `close`, `reopen`, `deny`, `apply_preset` (never reads host file paths).
- `GET  /api/orgs/{slug}/org_inbox/threads/picture?peer=<@net:address>&thread=<name>` returns `{picture: PictureRecord | null}` (verified square PNG bytes from `ot.hub_thread_pictures` or fetched on demand from a `thread_pictures`-capable hub).
- When a hub is first seen advertising `thread_pictures` (`ot.orgs.net -> 'thread_pictures_seen'`), `net/threads.rs` atomically clears `thread_cursors` and `thread_reading` for that hub once so the next poll replays with `start = true`, backfilling `picture_meta` and `peer_owner` for upgraded orgs without emitting spurious `thread.created` events.
- `POST /api/orgs/{slug}/org_inbox/threads/picture` `{peer, thread, data: base64 | null, crop?}` uploads (or removes when `data: null`) the thread picture natively and returns `{picture: PictureRecord}`.
- `GET  /api/orgs/{slug}/org_inbox?thread=<name>&peer=<@net:address>` filters the list to one thread.

Org mailbox entries (`orginbox::entry`) carry `thread` (the name) when the row is in one.

## 12. Tool

`orgtree_thread` (deferred, like `orgtree_block`): `action` = `list`, `create`, `grant`, `revoke`, `close`,
`reopen`, `picture`, `request`, `deny`; `peer` (`@net:<address>`), `thread` (the name), `agent` or `project` (the node),
`role` (`primary` default, or `weak`; a project with `role=weak` is refused), `preset`, `reason`, `picture` (agent-only readable local image path for `create`/`picture`), `crop` (`{x, y, size}`), `remove` (`picture` only).
`orgtree_message` gains `thread` for mail to one `@net:` contact. The inbox tool shows each message's thread and
filters by it. An agent's FROM line names the thread after the outside-party tag:
`FROM @net:alex.3f9c2a (outside party · see EXTERNAL) · thread auth-fix · …`.

## 13. Compatibility

- A hub without `threads` (2.6 or older): no thread controls for it; the tool and the desktop say why. A message
  meant for a thread is never sent through it.
- An org on 4.8 or older on a 2.7 hub gets thread mail as ordinary org-mailbox mail.
- Going back to 4.8 after 4.9 upgraded the built-in hub's database needs the database from before (hub schema 19
  is one-way).

## 14. As built: choices and deviations (first full draft, 2026-12-03)

Where the code differs from the sections above, the code is described here. Reviewers: these are the decisions
made where the plan leaves room.

Modules and signatures
- `thread_gone`, `node_gone` and `nodes_gone` live in `domain/hub_thread_ops.rs` (section 3 lists them under
  `domain/hub_threads.rs`). `net::threads` is a public module: the control path calls `create` and `set_state`.
- `hub_threads::list` and `get` take any `GenericClient`. `orginbox::queue`, `queue_row` and `publish_copies`
  gained a last parameter for the thread; `deliver_inbound_replies` keeps its signature as a wrapper around
  `deliver_inbound_in(.., thread)`.
- A new engine-event scope `Scope::Thread` carries the visibility check, so matching and delivery share it.

Mail path
- `via_thread_weak` is recorded whenever the sender holds a live weak link on the thread, even when the right it
  used was a holder's or a top-level agent's.
- A snapshot of the catalog read from the beginning emits no `thread.created`.
- A project job's right to answer in its thread is tied to the exact link id: jobs from before an unbind lose it.
- A holder who is itself the binder still sees its own thread's held mail in a pull.
- The drain keeps one outgoing queue per conversation (contact plus thread).
- A waiting row of an unbound thread that is bound later, while the mailbox has no holder, is NOT handed to the
  new binder (gap).

Control path
- `list` for an agent without standing shows only threads linked to it or to a node below it (and, with an
  org-mailbox weak link, open unbound threads). A binder outside its branch shows as
  `{name: null, kind, pending, elsewhere: true}` and foreign weak links as a count, so listing cannot reveal who
  holds a thread.
- The feed's `thread_requests` lists EVERY pending request with `decider` ("user" or the deciding agent's name);
  the tool's `list` gives `requests` (those the caller decides) and `your_requests`.
- `create` on an existing name is a refusal that names `grant`. `grant` of primary to a node holding a weak link,
  and of weak to the binder, is refused: nothing converts silently.
- "Close or reopen" is read narrowly: the user, a top-level agent, a primary holder, the bound agent, and whoever
  may bind the binder.
- A request's answer never names the decider; a denial names nobody and carries no card. A top-level agent or a
  primary holder that asks is told to make the grant itself. A request the user decides also puts a mail with the
  "Audience requested" card into the user's inbox.
- `revoke` works while the org mailbox is closed off (it only removes); everything else is refused then.
- When a node is retired, dissolved or deleted its links end (`nodes_gone`); open requests of a gone grantee or
  requester are settled as denied by `@system`; a request whose decider is gone goes on to the next agent that may
  decide it (found as at the first asking, with each candidate's relation to the grantee as it is now), and to the
  user only when there is none. Whoever decides it gets the same notice and "Audience requested" card as at the
  first asking, the agent's turn is started, and no second `thread.audience.requested` event is published.
- A preset is applied with `preset=<name>` or `preset=<name>#<id>` when two share a name; `agent=@extern` means no
  binder (the default mailbox routing); the preset stays after use.
- `orgtree_message thread=` is refused per recipient unless it has exactly one `@net:` recipient; nothing is sent.
- `orgtree_inbox thread=` filters `list`, and `conversation` with one `@net:` contact (its hint for the next page,
  its note and its result keep the thread); it is refused for any other correspondent. `fetch` and `chunk` return
  each message's `thread`.
- Event payloads take keys from an allow-list (by, binder, kind, replaced, agent, requester, role, route, side,
  state), scalars only. A weak thread link sees the thread's state events and events about itself;
  `thread.removed` reaches former link holders for an hour.
- Audit operations: thread_create, thread_bind, thread_unbind, thread_weak_add, thread_weak_remove, thread_close,
  thread_reopen, thread_request, thread_deny.
- Standing instructions grow by 67 bytes on every profile (the `@thread:` form), 383 with messaging, 721 with
  the org-mailbox text; an agent holding only a thread link gets a further 410 (binder) or 520 (weak link). The
  tool-card cap rose by the new card's 521 bytes.

Known gaps (marked `THREADS-TODO` in the code)
- (closed 2026-12-04) A hub row in the feed carries `features` (`last_active`, `threads`) once the hub's
  `/healthz` was read on the connection, so the desktop says beforehand, per contact, that a hub has no
  threads. A create is refused before anything is written, with the hub named (`net/threads.rs`
  `no_thread_hub`); the hub it is made on is the one a plain message takes when it has threads, else another
  connected hub that lists the contact and has them.
- (closed 2026-12-04) Inbox `fetch`, `chunk` and `conversation` know threads; `orgtree_chart` shows the caller's
  own thread links under its header line; database fixtures exist in `hub_thread_ops_tests.rs`.

## 15. Several binders (Orgtree 4.9.1)

[decided: USER 2026-12-05 mbfc246671045 "the setting that enables multiple primary org inbox holders should also
allow multiple bound agents to a single thread"; m626fc33b89af "should be symmetrical with how multiple primary inbox
holders function"; m8d0e03a58e71 "do send bound agents copies of each other's outbound mail in both threads and the
main org inbox"; docket threads-allow-several-bound-agents-per-thread-wh]

While `org_inbox_multi_holder` is on, a thread may have several `primary` links, agents and projects mixed. With it
off, a thread has one, as before.

- **Storage.** `0097_hub_thread_binders` drops 0095's unique index `hub_thread_links_binder` (0095 is frozen) and
  indexes the lookup. `hub_thread_ops::insert_link` keeps one binder per thread while the setting is off; every
  caller holds the org's row lock.
- **Grant and revoke.** With the setting on, `grant role=primary` ADDS a binder: the right over that node is enough
  (`may_bind`), nobody is moved, `replaced` is null. Off, it moves the thread, as before. A request to be a binder is
  decided the same way. `revoke` must name the binder when there are several. Several binders count as one for the
  table's functions (`combined`): the right over all of them, and "is the binder" when the actor is one of the agent
  binders.
- **Routing in** (`route_in` gives `In::Binders`; `orginbox_jobs::publish_binders`). A reply goes to the binders that
  own what it quotes: an agent binder that sent it; a project binder whose worker sent it through a job of that
  binding (D13 inside the project); the binders the contact's own quoted mail was delivered to (D14). Otherwise every
  binder: the agent binders that can run get copies, and when none can, each keeps a waiting copy and nobody stands
  in (the thread rule; holders fall back to a top-level agent). Each project binder gets its own job
  (`publish_project`). A reply to a weak link's message gives each agent binder one passive copy.
- **Passive copies out.** `copy_to_binder` copies a thread send to every agent binder except the writer: each binder
  hears what the others write, and what anyone else writes. Project binders get no job for it.
- **First mail** (`bind_on_first_mail`). An unbound thread is bound to every live holder (one with a weak link to
  the thread is passed over), with one note to the holders. With no holder, the fallback is unchanged.
- **Status.** Listening while any binder can take the mail; active now while any is in a turn (`our_side`).
- **The read API and the feed.** `ThreadView.binders` and `binders` in `view_json` list every binder, the first
  granted first; `binder` stays the first. The tool's `list` shows a binder outside the caller's branch as
  `{name: null, kind, pending, elsewhere: true}`.
- **Turning the setting off** is refused while a thread has several binders
  (`orginbox::may_leave_multi_holder`, used by the settings PATCH): "revoke extra thread binders before disabling
  multi-holder mode: <name> with <peer> (<n> binders)". The engine never chooses a survivor.
- **Holders' copies** (m8d0e03a58e71 part b, new for holders). With the setting on, what one primary holder sends to
  an outside party in the main conversation, `@net:` or `@org:`, reaches every other live agent holder as one
  passive copy (`orginbox::copy_to_holders`; `extra.holder_copy`; `hub_threads::copy_note` words its line). Nothing
  for a non-holder's send or a project holder.
- **Desktop.** A solid line from the chip to each binder; the chip is tinted as a project only when every binder is
  one. A drop on the chip and the Threads tab's **Add a binder…** add a binder; each binder has its own ✕ in the tab,
  the chip's menu and its desk header.
- **Templates** (@coordinator-opus m9bd3b8f6ee80). A preset keeps every saved binder: the first in `binder`
  (`binder_id`), the others in `more_binders` (`hub_thread_presets.more_binder_ids`, added by 0097; an older Orgtree
  reads the first only). Applied where several holders are allowed, it binds them all; where one is allowed, it
  needs `agent=` or `project=` to name the one binder and is refused otherwise ("preset <name> has <n> binders, and
  this organization allows one"). The desktop's preset row asks for that choice first.
- **Tool card.** `orgtree_thread` (agent and user cards) says a grant binds "one OR SEVERAL binders while several
  mailbox holders are allowed, else a move"; the agent card is shorter than before (492 bytes, was 493).

## 16. Cross-hub thread follow and multi-hub Close convergence (Phase 1)

[decided: USER 2026-12-08 m17608edc0def & m63d763b1b164; docket threads-switching-a-thread-s-pinned-hub-moves-th]

When a peer moves an existing thread to another mail hub (for example, after switching its pinned hub in Hubchat
while the old hub is down), Orgtree follows automatically with no new UI:

- **Logical thread identity (`0101_hub_thread_of.sql`).** `ot.hub_threads.thread_of` is shared across every live hub
  row holding the same `(org_id, peer, name)`; a brand-new thread or a replacement created after full dissolution
  (no sibling hub row left) mints a fresh token. Inbound and outgoing `ot.org_inbox` rows record `thread_of` so
  `row_in_todays_thread`, `ROW_IN_TODAYS_THREAD` and `still_that_thread_with_of` continue accepting replies to
  pre-cutover messages after the old hub drops the thread while another hub holds the same `thread_of`, while
  refusing replies once the thread dissolves and is replaced.
- **Queued reply rescue.** In `hub_threads::hear_news`, when a new hub joins an already-live thread (matching a live
  sibling row, never a post-dissolution replacement), queued outgoing rows for that thread whose `thread_refs` still
  match a live sibling gain the joining hub's `(hub, hub_ref)` entry and trigger `net::kick`.
- **Connected and recent-inbound routing (`net::threads::choose_thread_hub` / `hub_for`).** Outgoing thread sends
  prefer connected, non-backed-off hubs over disconnected hubs even when a disconnected hub's stale roster still
  lists the peer, and prefer the thread's most recent inbound hub (`last_in_hub`) over configuration order.
- **Attachment transfer re-targeting (`net::transfers::ready_for`).** When a queued thread message's route moves to a
  different hub (`t.hub <> '' AND t.hub <> new_hub`), non-removed, non-user-held `ot.net_transfers` rows reset cleanly
  to the new hub/address, `ot.org_inbox.hub` updates, and any in-flight worker token for the old hub is cancelled.
  `progress`, `upload` metadata updates and `settle` guard on `(id, hub, address)` so a cancelled old-hub worker
  cannot clobber a re-targeted row. Same-hub URL edits keep the existing permanent error.
- **Multi-hub Close convergence.** Both `hub_threads::views` and `hub_threads::merge_with_offsets` (plus `sent_note`)
  resolve `open` across hubs by the latest clock-offset-normalized `state_at` (`open` wins exact ties; rows without
  `state_at` stay open while any hub says so), so closing a thread on Hub B while Hub A is offline converges cleanly
  to closed.

## 17. One thread on several mail hubs (2026-12-22)

[decided: @coordinator-opus 2026-12-22 m6f14d9278975; docket threads-on-several-mail-hubs. Threads from before:
user 2026-12-22 through @coordinator-opus m7791f881de02, mb34675b3b3c8, ma4315c1e1829.]

What the organization owes a hub about a thread is a row in `ot.hub_thread_owed` (migration 0112), done by
`net/thread_owed.rs` in each network pass, before the mail, for at most 5 seconds. A row names the thread by its
`thread_of`, so a later thread of the same name is never meant.

- **A new thread** (`kind = 'make'`). When the thread tool or the desktop makes a thread, it is made on the usual hub
  as before. Every other hub of the organization then owes a copy, made under one stable operation id. It is made when
  the hub can be reached, has `threads` and `message_copies_v1`, and lists the same verified contact (the owner token,
  never the name alone). The shared rule is `orgtree_mailhub_routing::threads::need`. A hub that lacks one of these
  is not asked again by itself; one that refuses is asked again after a day.
- **A thread from before, or one the contact made,** is on fewer hubs. When somebody here writes in it, every hub of
  the organization without it owes a copy (`thread_owed::written`, in the message's transaction), also a hub that
  dropped its own copy. A hub's final no (`refused`) stands for a day. Older messages stay where they are, and the
  thread's maker is the one its oldest copy names.
- **The message doesn't wait** for a hub that is slow or down: it goes through the hubs that have the thread. A hub that
  is still to get it counts as one that is down (`thread_owed::coming`): a device only it reaches is owed a copy, sent
  under that hub's id of the thread once it has one, and dropped when the hub will never have it.
- **A closed thread is not copied**: a new copy is open and would reopen it. The row waits until it is open. If it is
  closed while the copy is being made, the copy is closed too.
- **A close or reopen** (`kind = 'state'`) that at least one hub took is repeated on the hubs that could not be
  reached. It is dropped when any hub's copy was changed the other way after the decision (each hub's `state_at` on
  this machine's clock), and replaced by the next decision. Every such call says how long ago it was decided (`age_ms`),
  so a Mail hub 2.12.0 dates the change by the decision, not by when it heard of it, and refuses it when something newer
  happened there. A copy of a thread is made with the age of the thread's state in the same way. When no hub took it, it is refused and nothing is kept.
- **A copy a hub dropped** (its cleanup removes a closed thread without mail there) is forgotten, and made again when
  somebody writes in the thread. Nothing is moved.
- **Pictures.** A copy gets the thread's picture when it is made, once. If that fails, that hub's copy has no picture.
- **Late mail.** Each copy of a message says how long ago it was written (`copy.age_ms`, `net/legs.rs`), so a copy
  written before the close doesn't reopen the thread (Mail hub `docs/multi-hub-v1.md`). Older hubs ignore it. The age
  is worked out as the copy leaves (`asked`), and the hub counts it back from the request's arrival. A message written
  before a close known here gets 30 seconds more, the longest a request can take, so a slow one doesn't look newer
  than the close. Known limits: a close not heard of yet can't be allowed for, and a message written right after a
  close can count as older when the hub's estimated clock difference is off or the close's own request was slow. It
  arrives all the same, and the thread stays closed there.

[source: the files named above; tests `net/thread_owed_tests.rs`]
