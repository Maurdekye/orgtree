import type { QuickChatDefaults } from './quickchat'
import type { EventReplyWire, MailReplyWire } from './eventReply'
import type { TypedReplyReceipt } from './generated/events'
// API payload types — the frontend's half of the seam (typing wave, docs/typing-plan.md).
//
// Derived from the BACKEND source, which is the ground truth:
//   - backend/orgtree/schema.py     (TypedDicts for the persisted org document)
//   - backend/orgtree/ledger.py     (Org.tree() — the projection the UI renders)
//   - backend/orgtree/api.py        (endpoint request/response shapes)
//   - backend/orgtree/supervisor.py (read_chat / state — the chat payload)
//
// Ground rules (mirror of schema.py's): describe what the code writes TODAY;
// where a field's type is not provable from the backend, use `unknown` or a
// wider union — never invent. Runtime-inert: types only, no values.

// ---------------------------------------------------------------- primitives
// schema.py: NodeState / DirMode / Visibility / PermissionMode / BearerState
export type NodeState = 'live' | 'archived' | 'unrecoverable'
export type DirMode = 'rw' | 'ro'
export type Visibility = 'self' | 'team' | 'subtree' | 'full'
export type PermissionMode = 'default' | 'acceptEdits' | 'bypassPermissions'
// "lost" = a generation whose transcript is gone (schema.py:34, ledger.py:2448)
export type BearerState = 'knowledge' | 'preserving' | 'lost' | null
export type Effort = 'low' | 'medium' | 'high' | 'xhigh' | 'max'

/** Backend-owned, generation-safe forecast for the next provider turn. */
export type CacheForecastState =
  | 'known_incompatible'
  | 'expired_known_entry'
  | 'uncertain'
  | 'compatible_observed'
/** D-226. What the badge RENDERS, as opposed to `state`, which is what was
 * observed. Binary in normal operation; `diagnostic` is grey and is reserved
 * for an enumerated fault that stopped an opinion being formed at all. */
export type Readiness = 'ready' | 'not_ready' | 'diagnostic' | 'none'

export interface CacheForecast {
  generation: string
  state: CacheForecastState
  /** ⚠ OPTIONAL ON THE WIRE ONLY. A payload without it is not "fine by
   * default". A row with NO triple but a recognised `state` is a pre-D-226
   * forecast from an older backend and the badge re-derives its verdict from
   * `state`/`source`/`lane` the way the server would (desk.tsx
   * `legacyReadiness`, mirroring `cachecontinuity.legacy_readiness`). An
   * unrecognised readiness value, a verdict with no cause, or a row with
   * neither a triple nor a known state is the named `internal_error`
   * diagnostic — never green. */
  readiness?: Readiness
  readiness_cause?: string
  readiness_detail?: string
  reason: string
  source: string
  lane: string
  last_receipt_at: string | null
  ttl_seconds: number | null
  expires_at: string | null
  /** Safe component labels only; underlying values/hashes remain backend-only. */
  changed_inputs?: string[]
  precompact_action?: 'will_compact' | 'miss_expected' | 'not_applicable'
  /** Next-turn verdict if this authoritative entry expires without another event. */
  precompact_on_expiry?: 'will_compact' | 'miss_expected' | 'not_applicable'
  precompact_reason?: string
}

// schema.py DirGrant
export interface DirGrant {
  path: string
  mode: DirMode
}

// schema.py ToolGrant — `mcp` is a sorted server-name list; ["*"] = all
export type OrgtreeToolGroup = 'docket' | 'team' | 'messaging' | 'inspection' | 'watchdogs' | 'runtime' | 'user' | 'orgmod' | 'logo'
export interface ToolGrant {
  bash: boolean
  web: boolean
  edit: boolean
  subagents: boolean
  /** Explicit per-agent opt-in; missing/legacy values are off. */
  orgtree_disabled?: boolean
  mcp: string[]
  /** Missing groups stay enabled, including scopes saved by older versions. */
  orgtree?: Partial<Record<OrgtreeToolGroup, boolean>>
}

/** `raise_tools` of a settings save or a hire: the tools the user turned on although the superior lacks them */
export type RaiseTools = Partial<Pick<ToolGrant, 'bash' | 'web' | 'edit' | 'subagents' | 'orgtree_disabled' | 'mcp' | 'orgtree'>>

// schema.py NodeScope — permission_mode / org_visibility are `str` there, so
// they stay `string` here (old docs may carry values outside today's literals)
export interface NodeScope {
  /** Per-agent faster inference; ignored when this model has no support. */
  fast_mode?: boolean
  /** Node-local subordinate mail policy; absent=ON, never inherited. */
  peer_mail?: boolean
  permission_mode: string
  add_dirs: DirGrant[]
  tools: ToolGrant
  org_visibility: string
  /** per-agent thinking effort — set/popped by ledger.py update_scope
   *  (ledger.py:2093-2096); absent = CLI default */
  effort?: string
  /** which model VERSION inside the tier (ledger.MODEL_VERSIONS) — a
   *  subcategory of the tier, never a tier of its own. Absent = the tier
   *  default; the ledger re-validates it against the node's current tier. */
  model_version?: string
  /** where the agent's CLI runs among the user's Windows sessions (user
   *  2026-10-16 12:08Z-12:13Z): absent = any signed-in session; 'session0',
   *  'console', 'remote', or an ordered list of kinds (orgtree_session
   *  `prefer`); Session 0 is always the fallback */
  session?: string | string[]
  /** item 12 (user ruling 2026-09-04): does a luna try the reserve pool
   *  FIRST (true — the default, and what ABSENT means) or its plan pool
   *  first (false)? The other pool is the fallback either way. Stored for
   *  any tier so it survives a switch; only luna acts on it. */
  account_fallback?: boolean
  prefer_reserve?: boolean
}

// schema.py Denial (№7)
export interface Denial {
  tool: string
  arg?: string | null
  /** codex approval seam only (2026-09-05): the working directory the
   *  request named; scrubbed like `arg` on the tree */
  cwd?: string | null
}

// schema.py TurnStat (№15)
export interface TurnStat {
  at: string
  cost: number
  ms?: number | null
  denials: number
  /** codex lane only (2026-09-05): escalations orgtree's approval seam
   *  answered "accept" — APPROVED, not observed to run. Absent on lanes
   *  with no such seam; never read absence as zero. */
  approvals?: number
  /** killed-turn accounting (2026-08-04): output tokens, the kill marker,
   *  and whether the cost is derived rather than API-reported */
  toks?: number
  killed?: boolean
  estimated?: boolean
  cost_complete?: boolean
  cost_source?: string
  cost_unknown_fields?: string[]
  /** OpenRouter lane only (2026-09-05): what the CLI REPORTED about the
   *  messages it delivered this turn — never what SERVED it. On a gateway
   *  lane the reported model is routinely an echo of the id that was
   *  REQUESTED. A summary over the turn: every distinct value, `mixed` when
   *  more than one was seen, `truncated` when the per-message records hit
   *  their cap (the lists are then what was kept). Absent on every other
   *  lane and on every historical row. See `reportedLabel`. */
  reported?: {
    requests: number
    models: string[]
    providers: string[]
    mixed: boolean
    first_id?: string
    first_request_id?: string
    truncated?: boolean
  }
  /** audit C-2, OpenRouter lane only: did the `modelUsage` lookup the cost
   *  path performs — keyed by the id ORGTREE asked for — match a key the CLI
   *  actually wrote? Recorded so a miss stops being indistinguishable from a
   *  hit. Diagnostic only; not rendered. */
  model_usage_key?: { asked: string; matched: boolean; keys?: string[] }
}

// schema.py AudienceGrant (§7.3)
export interface AudienceGrant {
  grantee: string
  grantor: string
  granted_at: string
  reason: string
  /** kept but not in effect: its holder is retired */
  paused?: boolean
}

// api.py node_message builds {name, path, bytes}; schema.py only proves
// list[dict[str, Any]] (extern attachments ride other paths) — all optional
export interface MailAttachment {
  name?: string
  path?: string
  bytes?: number
  /** a file of a forwarded message: the index of its message in the mail's `forward.items` (canvas/forwardmail.ts) */
  forward?: number
  [k: string]: unknown
}

export type ReactionWakeMode = 'never' | 'first' | 'always'

export interface MailReaction {
  emoji: string
  by: string
  actor_kind: 'agent' | 'user' | 'net' | 'org' | string
  actor_id: string
  at: string
}

// schema.py MailEntry (№11/№17)
export interface MailEntry {
  /** A project mail back in its queue (taken back, released, retried): since when it has waited there again. Absent
   *  on mail never requeued (it waits from `at`), on handed mail and from an older engine. */
  queued_at?: string
  /** Which computer a mail from the user came through (people.tsx). Absent on
   *  an older record, on mail that is not the user's, and from an older engine. */
  via?: unknown
  /** Same mailbox attention as urgent; does not change the urgent marking. */
  mailbox_attention?: boolean
  dnd_held?: boolean
  /** Mail to an agent: its CLI has taken it (true) or not yet (false). Absent
   *  on mail to the user, on retracted mail and from an older engine: then
   *  nothing is known, and the chats show no mark. */
  delivered?: boolean
  /** When the agent consumed/read this mail (RFC 3339 UTC), when recorded. */
  read_at?: string
  dnd_read?: boolean
  tags?: string[]
  reply_to?: MailReplyWire
  replies?: MailReplyWire[]
  /** Raw wire data is decoded against the generated schema. */
  ev?: unknown
  ev_raw?: unknown
  ev_error?: unknown
  id: string
  from: string
  kind: string
  body: string
  at: string
  /** The hub thread outside mail lies in (a holder's copy or a project's job of mail in a thread). Absent for the
   *  main conversation, for mail that is not hub mail and from an older engine. */
  thread?: string
  /** The hub row that brought this mail from outside: whose hub a feed mention in it may name (canvas/feedrefs.ts
   *  `FeedText`). Absent for other mail and from an older engine. */
  net_hub?: string | null
  /** One message of the user's inbox, from its by-id lookup: still pending (not read). Only that box keeps per-message read
   *  state, so no other box's lookup carries it (canvas/mailrefs.ts: an @mail: link's unread flare). */
  unread?: boolean
  /** 4.0 passive delivery is independent of the typed message kind. */
  notice?: boolean
  relationship?: string | null
  attachments?: MailAttachment[]
  delivering?: boolean
  retracted?: boolean          // api.py node_mail_retract mirrors into the log
  /** D-169: user-bound mail its sender tagged urgent. A user can arm urgency
   *  without a reason; agent-origin urgent mail still requires one.
   *  ⚠ These reach the mailbox by a DIFFERENT route from `urgent_unread`:
   *  GET /api/orgs/{slug}/inbox returns `user_inbox` verbatim, with no
   *  per-entry rebuild, so unlike the tree projection there is no key list
   *  here that could silently drop them. */
  urgent?: boolean
  urgent_reason?: string
  /** a project mail's place in its queue (user 2026-10-18 08:01Z): who was
   *  handed it and whether it is acked, released, or an ack record */
  queue?: MailQueueState
  /** the messages the user forwarded with this mail: `{note, items}` (canvas/forwardmail.ts `mailForward` reads it;
   *  USER 2026-11-29 mb59e62f8fe56). `body` is then the whole text the agent reads. Absent on any other mail. */
  forward?: unknown
  /** emoji reactions on this message (4.10.0, Mail hub 2.9.0) */
  reactions?: MailReaction[]
  [k: string]: unknown
}

export interface MailQueueState {
  held_by?: string
  /** Recorded project claim time, not the message's sent-at. */
  held_at?: string
  ack?: boolean
  acked_at?: string
  ack_mail?: string
  ack_waived_at?: string
  released?: { by?: string; why?: string }
  ack_of?: string
  /** an org-mailbox follow-up: the queue job (project mail uid) it follows */
  follow_up_to?: string
  dead_letter?: { by?: string; why?: string; attempts?: number }
  purged?: { by?: string }
  attempts?: number
  /** this mail IS a job the project's queue handed this mailbox (the user's
   *  inbox; engine `compute.rs`): `id` the project's node id, `ack` whether
   *  its queue was in ACK mode, `mail` the project's copy, `acked_at` set
   *  once the user acknowledged it */
  job?: { id: number; name: string; mail?: string; ack?: boolean; acked_at?: string }
}

// schema.py OrgInboxEntry — the inter-org bridge log
export interface OrgInboxEntry {
  id: string
  dir: 'in' | 'out'
  peer: string
  /** the hub row that brought it (`dir` in) */
  net_hub?: string | null
  body: string
  at: string
  by?: string
  // F-06: @net: outbound delivery ladder (net.py _stamp_row, monotonic)
  state?: 'queued' | 'sent' | 'delivered' | 'read' | 'failed'
  state_at?: string
  net_id?: string
  // §10: per-message delivery failure, copied off the spool entry when a
  // wire try fails (cleared when a later try lands)
  tries?: number
  last_err?: string
  attachments?: { name: string; bytes: number }[]
  /** the message this one answers: its quote (who, when, a gist) and the
   *  org-mailbox row it links to; only `net_id` when this org never had it */
  reply_to?: { id?: string; kind?: 'mail'; box?: 'org'; from?: string; at?: string; gist?: string; net_id?: string }
  replies?: MailReplyWire[]
  /** received mail: every agent the engine delivered a copy to, in delivery
   *  order, as recorded AT delivery (never today's holders). Absent when
   *  none was recorded: old mail between two orgs of one engine, or mail
   *  held under Do not disturb that nobody has pulled yet. */
  delivered_to?: string[]
  /** the hub thread this message is in, by name (4.9.0, Mail hub 2.7.0); absent: the main conversation */
  thread?: string | null
  /** emoji reactions on this message with full local + external attribution (4.10.0) */
  reactions?: MailReaction[]
}

/** A hub thread as the org mailbox carries it (docs/rust-engine/hub-threads.md section 11): a named side
 *  conversation with one contact. `peer` is `@net:<address>`. `known`: a hub has told the engine of it.
 *  `listening`/`active_now` are this org's own local side (canvas dimming); `peer_active_now`/`peer_active_at`
 *  are the contact's per-thread last-seen activity (Mail hub 2.8.0 `client_kinds`). */
export interface HubThread {
  peer: string
  name: string
  open: boolean
  hubs: string[]
  known: boolean
  /** who gets its mail: an agent or a project; `pending` while a create-and-bind waits for the hub. With several
   *  binders, the first granted (`binders` lists them all) */
  binder: { name: string; kind: 'agent' | 'project'; pending?: boolean } | null
  /** every binder, the first granted first: several while the org allows several org-mailbox holders (USER
   *  2026-12-05 m626fc33b89af). An engine before 4.9.1 sends none: then `binder` is the only one. A binder outside
   *  the reader's branch has no name (`elsewhere`) */
  binders?: { name: string | null; kind: 'agent' | 'project'; pending?: boolean; elsewhere?: boolean }[]
  /** agents that may write in it and get the replies to their own messages */
  weak: { name: string }[]
  listening: boolean
  active_now: boolean
  peer_active_now: boolean
  peer_active_at?: string | null
  /** which side closed or reopened it last */
  state_by?: string | null
  /** when its newest message came or went (RFC 3339); absent with no message yet and from an older engine */
  last_at?: string | null
  /** verified thread picture metadata (Mail hub 2.8.0+ `thread_pictures`); null/absent when unset or removed */
  picture?: HubThreadPictureMeta | null
}
export interface HubThreadPictureMeta {
  revision: string
  sha256: string | null
  width: number
  height: number
  bytes: number
}
/** A Mail hub feed the org uses (Orgtree 4.14.0; the engine's `org_inbox.feeds`, feeds C1 interfaces section 5.1):
 *  an agent is subscribed to it, an agent read it, or the org posted to it. */
/** A feed thread: ONE agent bound to ONE feed; it reads, posts and subscribes there without holding the org mailbox. */
export interface HubFeedThread {
  /** the full mention, `@feed:<hub part>/<slug>` */
  feed: string
  hub: string
  hub_id?: string | null
  slug: string
  name?: string | null
  agent: string
  opened_by?: string | null
  opened_at?: string | null
  /** the feed's hub is connected now */
  connected: boolean
  subscribed: boolean
  /** the agent's own flags; null while it isn't subscribed */
  wake: boolean | null
  wake_on_reference: boolean | null
  references_only: boolean | null
  org_references_only?: boolean
}
export interface HubFeed {
  /** the `net` group's hub row id: the hub whose connection list the feed is a row of */
  hub: string
  /** that hub's own id, full (for Hubchat's link and for matching mentions) */
  hub_id?: string | null
  /** the feed's id, a readable slug, written `#slug` */
  slug: string
  /** the full mention, `@feed:<hub part>/<slug>` (K18) */
  ref: string
  /** the display name anyone who can post may set; null shows `#slug` */
  name?: string | null
  picture?: { revision: string; sha256?: string; width?: number; height?: number; bytes?: string | number } | null
  /** how many of the org's agents are subscribed, and how many of them wakefully */
  subscribed: number
  wakeful: number
  /** each subscribed agent's OWN stored choices (K55; C1 interface 8.6): `wake`, `wake_on_reference` (default on) and
   *  `references_only`. The effective references only is the agent's own OR the feed's `org_references_only`, worked
   *  out here (feedstab.tsx `feedModeWords`); the engine sends stored values only */
  agents: { name: string; wake: boolean; wake_on_reference?: boolean; references_only?: boolean }[]
  /** the org's references-only value for this feed, set by the user only (K55 org level 2): an upper limit for the
   *  org's agents and the default for one that subscribes without choosing */
  org_references_only?: boolean
  /** the org's account is subscribed on the hub (at least one agent is) */
  org_subscribed: boolean
  /** the newest post the org knows of */
  newest_at?: string | null
  /** an agent's last read or subscribe page, or the org's last post; never the desktop's own view */
  inspected_at?: string | null
  /** when the org first used the feed: the sort key while no agent has inspected it */
  first_used_at?: string | null
  /** removed by the hub's operator: the slug is gone for good */
  gone?: boolean
}

/** A thread audience request the viewer decides (hub-threads.md section 8). */
export interface HubThreadRequest {
  id: string | number
  peer: string
  thread: string
  /** the agent or project the link is asked for (its name) */
  node: string
  kind: 'agent' | 'project'
  role: 'primary' | 'weak'
  requested_by: string
  reason?: string | null
  at?: string
  /** who decides it: 'user', or the name of the agent whose grant settles it (the feed lists every pending one) */
  decider?: string | null
}
/** What a template brought (hub-threads.md section 10): a thread's name and its links, no contact. */
export interface HubThreadPreset {
  id: string | number
  /** `<name>#<id>`: what `apply_preset` takes as `preset`, so two presets of one name stay apart */
  ref?: string
  /** another preset has the same name */
  ambiguous?: boolean
  name: string
  binder: { name: string; kind: 'agent' | 'project' } | null
  /** every binder, the first first (several while the org that saved it allowed several holders; 4.9.1) */
  binders?: { name: string; kind: 'agent' | 'project' }[]
  /** its binder was left out of the template: one is chosen when the preset is applied */
  binder_missing?: boolean
  weak: { name: string }[]
}

// F-06: net.py status_block — hub config + live connectivity (never secrets)
export interface NetPeer {
  slug: string
  org_name?: string | null
  username?: string | null
  blurb?: string | null
  online: boolean
  /** mail hub 2.3.0: online, but busy (an org none of whose org-mailbox
   *  holders can start a turn; a person away from Hubchat for an hour). A
   *  hub before 2.3.0 sends none: the address is online as before. */
  busy?: boolean
  /** mail hub 2.3.0: Do not disturb (an org whose outside mail is set to
   *  it), a part of busy; offline wins over it. A hub before it sends
   *  none. */
  dnd?: boolean
  last_seen?: string | null
  /** Client kind string (Mail hub 2.8.0 `client_kinds`, 2.9.0 `client_kind_system`): canonical
   *  `person`, `agent`, `agent/org`, `system`, subtypes (`<base>/<X>`), legacy `chat`/`org`, or any custom kind string. */
  kind?: string
  /** Mail hub 2.8.0 (`client_kinds`): unix ms timestamp of the last kind update (LWW). */
  kind_at?: number | null
  /** mail hub 2.4.0 (all kinds since 2.8.0): the language the contact reads in (a BCP 47 tag), when chosen */
  language?: string | null
  /** mail hub 2.2: the identity's picture metadata (no bytes; a removal has
   *  no sha256) and the owner token pictures are bound to */
  picture?: { revision: string; sha256: string | null; width: number; height: number; bytes: number } | null
  picture_owner?: string
  /** this address is the organization `<slug>` on this PC */
  local_org?: string | null
  /** user spec 2026-08-05: which transports resolve this recipient —
   *  derived server-side from the same data the bare-name resolver uses */
  transports?: string[]
}
export interface NetHub {
  id: string
  address: string
  enabled: boolean
  name?: string | null         // discovered on connect, never typed
  /** the version the hub reports (mail hub v2); none from a v1 hub, which
   *  the app shows as unknown */
  version?: string | null
  connected: boolean
  /** the implicit local entry before the hub has EVER answered — passive
   *  surfaces (chip, dot, network section, compose roster) render nothing;
   *  the settings tab still shows it (it is config) */
  hidden?: boolean
  last_ok?: string | null
  error?: string | null
  queued: number
  // §10: how many queued entries have a recorded wire failure, + the
  // newest reason — "N stuck, last error: …" on the mailservers tab
  stuck?: number
  stuck_err?: string
  roster: NetPeer[]
  /** Mail hub 2.6.0: whom the org blocks on this hub, and who blocks the
   *  org there (the hub's last word; absent before the hub has answered) */
  blocks?: string[]
  blocked_by?: string[]
  /** Mail hub 2.6.0 lockdown: contacts in lockdown as this org sees them there:
   *  `open` (the org is on their list) or `closed` (it is not: only the lock shows) */
  locked?: Record<string, 'open' | 'closed'>
  /** what the hub says it can do (its `/healthz` features), when the engine passes it on; `threads` from Mail hub
   *  2.7.0. Absent: not known here, and nothing is concluded from it (canvas/hubthreads.ts `hubThreadsSupport`). */
  features?: string[]
  /** the hub's own id, full, as its `/healthz` reports it (Mail hub feeds, 4.14.0): feed mentions name a hub by it
   *  (`@feed:<first hex digits>/<slug>`) and Hubchat's feed link carries it. Absent until read, and on older engines. */
  hub_id?: string | null
  /** the short name the hub announces, which stands for it in feed mentions (`@feed:star-hub/<slug>`), and its earlier
   *  ones, which still work. Absent: it announces none, and mentions keep the id form. */
  hub_slug?: string | null
  hub_former_slugs?: string[] | null
  /** the hub never answered, so its short names are not known: a mention is written with digits of the id beside it */
  hub_names_unknown?: boolean
  /** the most posts a feed subscription may ask for on this hub, when it advertises it (Mail hub 2.11.0) */
  max_feed_history?: number | null
  /** Mail hub 2.10.0 access-token state (never carries raw tokens). */
  token_set?: boolean
  token_hint?: string | null
  token_managed?: boolean
  token_unreadable?: boolean
  token_error?: string | null
  token_error_detail?: string | null
}
/** The lockdown as the tree carries it (USER 2026-11-25 13:26Z m0388b64a9372; setting 14:10:49Z m405b44961ff5). */
export interface NetLockdownSummary {
  /** the user's setting: Org decides (default), forced on or forced off */
  setting: 'org' | 'on' | 'off'
  /** in force now */
  on: boolean
  /** enforced on all hubs, partial, pending, no hubs, or off */
  coverage: string
  set_aside: boolean
  /** set-aside letters nobody has read yet */
  set_aside_unread: number
}
/** GET /api/orgs/{slug}/net/lockdown: the full lockdown. */
export interface NetLockdown {
  setting: 'org' | 'on' | 'off'
  on: boolean
  org_on: boolean
  set_aside: boolean
  rev: number
  set_by?: string | null
  set_at?: string | null
  refused: number
  agents_may_change?: boolean
  allow: { hub: string; hub_name: string; address: string; added_by: string; at: string }[]
  hubs: { hub: string; hub_name: string; state: 'enforced' | 'pending' | 'failed' | 'unsupported'; rev: number | null; detail: string | null }[]
  coverage: string
}
/** GET /api/orgs/{slug}/net/lockdown/set-aside: envelopes only, newest first. */
export interface SetAsidePage {
  set_aside: { id: string; from: string; hub: string | null; at: string; chars: number; read_by: string | null; files: unknown }[]
  total: number
  unread: number
  top_senders: { from: string; letters: number }[]
  next_before: string | null
}
/** GET /api/orgs/{slug}/net/lockdown/set-aside/{id}: one letter, to the user only. */
export interface SetAsideLetter {
  id: string; from: string; hub: string | null; at: string; body: string
  files_not_downloaded: unknown; reply_to: unknown; note: string
}
/** GET /api/orgs/{slug}/net/blocks (Mail hub 2.6.0): the org's blocks, who set
 *  each (`@user` or an agent's name) and why; the contacts that block the org. */
export interface NetBlocks {
  blocked: { address: string; set_by: string; reason: string | null; at: string }[]
  blocked_by: string[]
}
export interface NetBlock {
  slug: string | null          // this org's network address
  hubs: NetHub[]
  picture_revision?: string | null
}
/** GET /api/orgs/{slug}/net/recent: the newest mail this org exchanged with
 *  each address its hubs list, either way (bare slug → ISO time); an address
 *  with none is left out. The Connections lists sort on it. */
export interface NetRecent { recent: Record<string, string>; /** the same for `@org:<slug>` (the orgs on this machine) */ orgs?: Record<string, string> }
/** GET /api/desktop/hub/connections: every address registered on this
 *  computer's hub, from its read-only operator view (presence included), and
 *  the newest mail an org here that uses the hub exchanged with each. */
export interface HubConnections {
  running: boolean
  connections: NetPeer[]
  recent: Record<string, string>
  /** why the hub's list could not be read */
  error?: string | null
}

// ledger.py tree(): last_status/prev_status are dict[str, Any] | None in
// schema.py; orgtree_status (api.py) writes {status, summary, at} today
export interface NodeStatus {
  status?: string
  summary?: string
  at?: string
  [k: string]: unknown
}

// ledger.py tree(): the frozen projection — keys always present (built via
// .get), values nullable; `error` joins error + spend_error (№41)
export interface TreeFrozen {
  at: string | null
  until: string | null
  until_ts: number | null
  /** THE SECOND COUNTDOWN (user ruling 2026-09-17 18:00). `until_ts` is the
   *  provider's stated reset and keeps counting down to zero exactly as it
   *  always has; this is the instant the wake may actually fire, which is
   *  later by the backend's clock-skew allowance. Once `until_ts` reaches
   *  zero the badge counts down to THIS instead of sitting at "reset due"
   *  while nothing happens.
   *
   *  ⚠ NEVER DERIVE IT HERE. It is not always `until_ts + 60`: a connection
   *  backoff carries no allowance at all, because its deadline is the
   *  backend's own timer rather than a provider's claim. `supervisor.
   *  wake_grace_for` owns that rule and `api._stamp_wake_countdown` publishes
   *  the result; re-expressing it in TypeScript is exactly how the shown time
   *  and the woken time drifted apart in the first place. `null` means there
   *  is no second phase — show one countdown, as before. */
  wake_ts?: number | null
  error: string | null
  /** multi-account: the REGISTRY ACCOUNT this freeze describes, when the
   *  node is bound — the wait belongs to that account's lane */
  account?: string | null
  /** multi-account: observed|inferred — an inferred (ride-along) park must
   *  render as inferred, never as a measured limit (user ruling 18:18Z) */
  provenance?: string | null
  /** the transient kind (2026-08-06): a network drop, not a usage limit —
   *  same resume machinery, different badge label */
  connection?: boolean | null
  /** D-122: present so the banner can tell a PURE connection freeze (always
   *  self-retries) from a record carrying both kinds (waits on the toggle) */
  limit?: boolean | null
  /** D-156: WHY, when the answer is not "capacity ran out". `"auth"` = the
   *  credential was rejected, so this is a usage-limit freeze in SHAPE only.
   *  The auto-resume timer refuses it; ▶ still resumes it, which is why
   *  `resumable` is true for it and the count includes it.
   *
   *  ⚠ So "usage limit hit — N agents frozen" over-claims whenever one of
   *  the N has `cause === "auth"`: the COUNT is right and the WORDS are not.
   *  `"rate_limit"` (a Codex request-rate 429, 2026-10-28) is a pure retry freeze
   *  (`connection: true`, `limit: false`) that retries in minutes.
   *  This field is what a label branch needs to say so. */
  cause?: string | null
  /** true when the freeze is an untrusted-account hold (cleared on rebind, not a usage-limit freeze) */
  untrusted?: boolean | null
}

// ledger.py tree(): one entry of the node's lineage stack (§8)
export interface LineageEntry {
  id: string
  generation: number
  state: NodeState
  bearer_state: BearerState
  tier: string
}

// ---------------------------------------------------------------- tree view
// ledger.py Org.tree() build() + api.py org_tree annotate()
// D-234: a model switch asked for while the node was mid-turn, waiting for
// the turn boundary — `switch_model`'s `pending_switch` record, verbatim
export interface PendingSwitch {
  tier: string
  from: string
  by: string
  at: string
  crossing: boolean
}

/** Account rebind requested during a live turn; applied at its boundary. */
export interface PendingAccount {
  account: string
  from: string
  by: string
  at: string
}

/** Engine-owned placement evidence from the latest admitted turn. */
export interface SessionPlacement {
  session: 'session0' | 'signed-in'
  reason: 'signed-out' | 'helper-unreachable' | 'preference' | 'background-work' | null
  at: string | null
}

export type AntigravityTransport = 'stream-json' | 'acp'

export interface TreeNode {
  session_placement?: SessionPlacement | null
  /** Why the agent's mail waits for the Windows sign-in (engine sentence); null when it does not. */
  sign_in_wait?: string | null
  /** The harness the agent's mail waits for, because it did not answer in time, and the engine's sentence on it. */
  harness_wait?: { harness: string; why: string } | null
  /** Per-agent Antigravity transport override (`extra.antigravity_transport`); null/absent inherits app setting. */
  antigravity_transport?: AntigravityTransport | null
  /** Active Antigravity transport of the live CLI process (`acp` or `stream-json`); null when stopped. */
  agy_transport?: AntigravityTransport | null
  /** Backend-owned reason when Antigravity ACP fell back to `stream-json`; null when not in fallback. */
  agy_transport_fallback_reason?: string | null
  dnd?: boolean
  dnd_next_turn?: boolean
  peer_mail?: boolean
  /** Foreground projection omits the lineage axis even for live agents. */
  lineage_loaded?: boolean
  lineage_revision?: string
  consultable_predecessor?: { id: string; generation: number } | null
  /** §4.8 — `false` means this is an ARCHIVED seat's SUMMARY: its
   *  supervisor-derived runtime fields were refilled from the payload's
   *  `archived_defaults` (api.ts `getTree` → `hydrateTree`), and its per-seat
   *  detail — full `charter`, `team_charter`, `scope`, `lineage`, the whole
   *  `turns` history, `last_denials`, `last_approvals` — is absent until
   *  `useNodeDetail` fetches it.
   *  ABSENT on every live seat and on anything an older engine sent, both of
   *  which are complete. A panel that dereferences one of those fields must go
   *  through `useNodeDetail`/`NodeDetailGate` first — and a CARD, which cannot
   *  await a fetch, must read one of the three summary markers below instead. */
  detail?: boolean
  /** §4.8 — the first line of the charter, which is all the tray tooltip uses.
   *  Only on a summary; the whole charter comes with the detail fetch.
   *  Read it through `charterLine`, never raw. */
  charter_line?: string | null
  /** §4.8 — `lineage.length` for a seat whose `lineage` was omitted. The card
   *  offers "Show lineage" and wears its stacked look off this count, neither
   *  of which can wait for a fetch. Read it through `lineageCount`. */
  lineage_count?: number
  /** §4.8 — `scope.tools.edit === false` for a seat whose `scope` was omitted:
   *  the dashed `ro-agent` border. Read it through `readOnlyAgent`. */
  read_only?: boolean
  /** §4.8 — the backend's hash of the fields it omitted. The detail cache is
   *  keyed on it, so an edit made in ANOTHER window moves it on the next tree
   *  payload and the cached detail is dropped. Absent on a live seat. */
  detail_rev?: string | null
  id: string
  /** 'project' for a project node (docs/rust-engine/PROJECT-NODES.md): it
   *  runs no turns, holds no credits and has no desk; absent on an agent */
  kind?: 'project'
  /** a project's theme colour and icon (USER 2026-10-28 m1c0bc6c121e9);
   *  null/absent = the folder icon in the default colour */
  theme_color?: string | null
  theme_icon?: string | null
  /** an uploaded icon's SHA-256 (its cache key); drawn instead of theme_icon */
  theme_icon_custom?: string | null
  title: string
  tier: string
  model_id: string
  /** the agent's pinned version isn't in the model list: what it runs instead */
  model_version_note?: string
  /** multi-account: the bound account id, a missing:<provider> park, or
   *  absent pre-cutover */
  account?: string | null
  account_tint_ordinal?: number
  account_label?: string
  state: NodeState
  seat: number
  grant: number
  free: number | null
  session_id?: string
  scope: NodeScope
  /** Stored choices for editing; scope above shows current effective rights. */
  configured_scope?: NodeScope
  ui_order: number
  /** Native sibling tie-breaks, also used before a move is confirmed. */
  created?: string
  ord?: number
  cost_usd: number
  cost_usd_unknown?: boolean
  occupancy: number | null
  /** the fill above is a post-compaction ESTIMATE (system prompt + summary):
   *  a compaction reports the drop immediately, but nothing measures the new
   *  session until the agent's next turn, which clears this */
  occupancy_est?: boolean
  /** Agent-scoped runtime input/context observation for the current turn. */
  context_live?: boolean
  /** a §8 split landed and this agent has not run since — its session holds
   *  only the summary, so the compact button is not offered (the endpoint
   *  refuses it) */
  compacted_unrun?: boolean
  context_window: number | null
  charter: string | null
  team_charter?: string | null
  mail_pending: number
  limit_locked: boolean
  /** api.py annotate(): will ▶ resume actually act on this node? Composed in
   *  the backend from `supervisor.resumable` — the ONE expression of that
   *  rule — so the resume banner counts what the button will really do
   *  instead of re-deriving it here. It used to re-derive it here, and
   *  counted retired agents that ▶ has never been willing to touch (user
   *  report 2026-08-26).
   *  ⚠ It means "will ▶ act on this", NOT "is this waiting on capacity". The
   *  two come apart on an auth freeze (D-156): the credential was rejected
   *  rather than the capacity spent, the auto-resume timer refuses it, but ▶
   *  still resumes it — replacing the credential and pressing ▶ is the fix.
   *  Such a node is `resumable` and counts. Ask capacity separately. */
  resumable: boolean
  /** ⭐ the other accounts this FROZEN agent could be continued on (user
   *  requirement 2026-09-14) — immutable managed account ids, already
   *  filtered by the backend for provider, model allowance, capacity marks
   *  and sign-in state, because `account_fallback` owns those rules and a
   *  second reading of them here would be a second answer.
   *  ⚠ A CANDIDATE LIST, NOT A PROMISE: it is composed from cache-only
   *  evidence, and `/continue-on` re-decides it against a forced provider
   *  read before it moves anything. Empty for every ordinary agent and for a
   *  node whose automatic fallback is on. */
  continue_accounts?: string[]
  last_status: NodeStatus | null
  prev_status: NodeStatus | null
  inflight_at: string | null
  /** D-234: the switch queued behind the running turn; null/absent once it
   *  applied, was cancelled, or the node was idle when asked */
  pending_switch?: PendingSwitch | null
  pending_account?: PendingAccount | null
  /** Actor effort evidence while a turn is running; deferred changes only. */
  effort_current?: string | null
  pending_effort?: string | null
  /** Accepted running-turn speed override; null/absent means unknown or idle. */
  fast_mode_current?: boolean | null
  last_denials: Denial[]
  /** codex lane (2026-09-05): last turn's APPROVED escalations, same row
   *  shape as last_denials; absent when the lane cannot report it */
  last_approvals?: Denial[]
  turns: TurnStat[]
  frozen: TreeFrozen | null
  halt?: { phase: 'halting' | 'halted'; requested_at: string; at?: string; by: string } | null
  halt_queued?: number
  audiences_held: string[]
  audiences_explicit?: string[]
  audiences_inherited?: { grantor: string; project: string }[]
  bearer_state: BearerState
  generation: number
  children: TreeNode[]
  lineage: LineageEntry[]
  // ---- api.py annotate() — live supervisor state layered on the projection
  busy: boolean
  /** When the running turn was admitted; null while idle. A tool call that
   *  started before it belongs to an earlier turn and is never timed live.
   *  Missing on an older backend. */
  turn_started_at?: string | null
  /** D-201: a parked CLI process is ready with this agent's current prompt.
   * False is a normal cold-cache condition, never a health/error signal. */
  proc_warm: boolean
  /** An OS CLI process currently exists for this live seat. Unlike
   * proc_warm, this is also true while that process is serving a turn. */
  proc_live: boolean
  /** The current live process is known not to be reusable for the next turn. */
  proc_relaunch: boolean
  /** Backend-owned explanation for proc_relaunch; never inferred by the UI. */
  proc_relaunch_reason: string | null
  /** Durable per-node manual stop state from warm.flag. */
  proc_paused: boolean
  /** Backend-owned idle/admission gate for the desk process toggle. */
  proc_control_enabled: boolean
  proc_control_action: 'start' | 'stop' | null
  proc_control_reason: string | null
  /** Runtime-observed callable MCP names for the current process generation.
   * null is unknown, never zero. */
  mcp_tool_count: number | null
  /** Authoritative count captured at the last successful completed turn. */
  last_turn_mcp_tool_count: number | null
  mcp_tool_count_provider: string
  mcp_tool_count_source: string | null
  mcp_tool_count_reason: string | null
  mcp_readiness_waiting?: boolean
  mcp_readiness_state?: string | null
  mcp_readiness_reason?: string | null
  /** Optional during the predictor rollout; absent until backend evidence exists. */
  cache_forecast?: CacheForecast | null
  /** effective cheap-compact setting for THIS node (org default merged
   *  with its own scope override) — resolved backend-side, because the
   *  org value alone would be wrong on any node that overrides it. */
  cheap_compact_on?: boolean
  /** the compactor's occupancy threshold (fraction, 0.05..0.95) for THIS
   *  node; null when the compactor is off, absent on a backend that does
   *  not report it. The mid-turn banner gates on it (user ruling
   *  2026-09-02 19:19Z). */
  cheap_compact_occ?: number | null
  waiting: boolean
  /** Set while this node's turn waits behind the machine-wide concurrent-turn
   *  limit (user ruling 2026-09-26): `since` is epoch seconds, `limit` the
   *  limit in force when it queued, `waiting` how many turns were queued
   *  then. null/absent otherwise. The desk shows a banner pointing at the
   *  setting. */
  queued_for_slot?: TurnSlotQueued | null
  /** Set while a language model server loads this turn's model before its CLI
   *  starts ("loading model on Ollama"; coordinator ruling 2026-10-10): a
   *  model read from a slow disk can take minutes. null/absent otherwise. */
  loading_model?: string | null
  responding: boolean
  phase: string | null
  /** WHICH account actually served this node's last turn, captured at spawn
   *  from the RESOLVED environment. "primary", a key row id, "api-key", or
   *  "key:unattributed". ⚠ Never a credential. Backend telemetry only since
   *  the 2026-08-25 machine-local routing redesign — the accounts panel's
   *  per-tier assignments are the user-facing surface, so nothing renders
   *  this field; it stays typed because the wire still carries it. */
  ran_as?: string | null
  /** the same fact, reader-shaped: "fallback 2 · <uuid>" when this turn is
   *  running off a fallback account, null otherwise (the primary login and
   *  the api-key lane say nothing here). Composed server-side — it owns the
   *  registry. User ruling
   *  2026-08-25; this is what the desk badge renders. */
  ran_as_label?: string | null
  /** WHICH ACCOUNT IS SERVING THE INFERENCE RUNNING RIGHT NOW — `ran_as`
   *  resolved to the account it names, and present ONLY when a reader could
   *  not otherwise tell: the node is busy, the account is established
   *  authoritatively, and that provider has more than one AVAILABLE account
   *  — counted as "not explicitly unauthenticated or disabled", so an
   *  `unobserved` account (nobody has looked) counts and a signed-out one
   *  does not.
   *  Null in every other case, so the renderer's whole rule is `if (!x)`.
   *
   *  ⚠ COMPOSED SERVER-SIDE, like `ran_as_label` and `codex_route.label`, and
   *  for the same reason: the backend owns the registry, so a renderer that
   *  counted available accounts itself would be a second definition of
   *  "available" to disagree with.
   *
   *  ⚠ NEVER A CREDENTIAL. Registry metadata only; no token, key, profile
   *  path or auth material reaches this field. */
  serving_account?: ServingAccount | null
  /** which POOL a luna is on (item 12) — see `CodexRouteInfo`. The desk's
   *  meta row and the card's badge row render `label` beside the "ran as"
   *  badge. Null for every tier that does not route. */
  codex_route?: CodexRouteInfo | null
  queued: number
  /** concurrently running subagents (Task/Agent calls in flight) — desk
   *  header shows it beside the working clock, only when > 0 */
  tasks?: number
  /** BACKGROUND subagents (api.py annotate: supervisor `bg_tasks`) — they
   *  outlive the turn's reply, which is why a node can sit busy for a long
   *  time with nothing else to show. FR-2's progress panel renders it. */
  bg_tasks?: number
  /** Observed native helper identities, excluding background shell jobs. */
  helper_count?: number
  /** The agent is writing a message call to the user right now (engine
   *  `net::typing::ToUser`; Claude Code only, other harnesses never set it).
   *  Transient: the user's chats show three dots for it (dm/DmPanel.tsx). */
  writing_to_user?: boolean
  elicitations?: AskInfo[]
  /** Backend-resolved current native harness, including custom-provider routes. */
  native_tool_harness?: string | null
  /** an OpenRouter or own-server agent: the harness its next turn runs on */
  next_harness?: string | null
  last_error: string | null
  /** G4: what the agent is doing this instant, derived server-side from the
   *  live tail. The client used to build this itself from websocket events. */
  activity: ActivityInfo
  /** F-04/F-05: the ask card this node's desk shows — open, or freshly
   *  nulled (ledger.node_ask; null once the linger window passes) */
  ask?: AskInfo | null
  /** Unseen @user mention from this agent's transcript (at most one per turn). */
  user_mention?: UserMentionInfo | null
  /** FR-03: presented documents (metadata; body via getDocument) */
  documents_count?: number
  documents?: { id: string; title: string; at: string; viewed_at?: string | null; format?: 'markdown' | 'html'; bytes?: number; node?: string; presented_by?: string; presenter_tier?: string | null; presenter_state?: 'live' | 'archived' | 'unrecoverable' | 'deleted' }[] | null
  /** FR-01: parked while the user drives this session from another device */
  remote_controlled?: { at?: string } | null
}

export interface UserMentionInfo {
  id: string
  turn_id?: number
  seq?: number
  event_id?: string
  blurb: string
  at: string
}

/** 'thinking' | 'writing' | 'tool' — a string rather than a union for the same
 *  reason every other wire enum here is: it arrives as JSON. */
export interface ActivityInfo { phase: string; tool?: string }

// ledger.py credit_requests / audience_requests are
// dict[str, Any] in schema.py — only `status` is provably read on requests
export interface CreditRequest {
  status?: string
  node?: string
  id?: string
  [k: string]: unknown
}

/** ledger.node_ask / tree.asks — one ask card (F-04 question or F-05 credit
 *  request), open or nulled. `status`: open|pending = live; answered/denied/
 *  dismissed/withdrawn/superseded = grey null; interrupted = orange null
 *  (historical — the wake-void was retired 2026-08-06; `reason` says why). */
export interface AskInfo {
  elicitation?: import('./canvas/elicitation').Elicitation
  id: string
  node: string
  kind?: string              // "question" | "credit" (credit rows may omit it in credit_requests)
  status: string
  at: string
  /** docket wire contract v3: distinct work-item ids over this ask's tabs
   *  (linkage is PER TAB — one open batch may ask about two items at once;
   *  see each `AskQuestion`/`AskTab`'s own `work_item`). Filter `tree.asks`/
   *  `node.ask` with `work_items.includes(id)`, not equality. Absent/empty
   *  on an ask with no docket linkage. Every open ask stays here uncapped,
   *  so this exact card/answerAsk/resolveBatch route is reused untouched —
   *  never a second answering channel. */
  work_items?: string[]
  resolved_at?: string
  reason?: string
  /** which computer the request was settled through (people.tsx); absent when unknown */
  answered_via?: unknown
  /** message-visibility invariant (user 2026-09-10): the id of the mail the
   *  answer/decision travelled as, stamped at resolution. The desk keeps the
   *  resolved panel pinned — as the answer's ONE representation — until this
   *  mail id renders in the transcript, and never also shows it as a pending
   *  bubble. Absent on open cards and on rows from older backends. */
  answer_mail?: string
  // question kind — options mirror AskUserQuestion ({label, description?});
  // header is the short chip label (ledger normalizes plain strings away)
  question?: string
  header?: string
  options?: { label: string; description?: string }[]
  multi?: boolean
  answer?: { selected?: string[]; text?: string }
  /** FR-04: the batch — 1-4 tabs; both ask forms normalize to this. The
   *  top-level question/options/header mirror tab 0 for older surfaces. */
  questions?: AskQuestion[]
  /** FR-14 (kind === 'batch'): the COMPOSED card — question tabs + the
   *  credits tab + one tab per scope item, resolved together at one submit.
   *  `revs` carries the per-store CAS stamps the submit must echo. */
  tabs?: AskTab[]
  revs?: { ask?: number; credits?: number; scope?: number }
  /** card revision — bumped on every amend; the answer echoes it (CAS: a
   *  stale submission is refused instead of attaching positionally to
   *  questions the user never saw) */
  rev?: number
  // credit kind (ledger credit_requests shape)
  old?: number
  new?: number
  granted?: number
  notice?: string
  /** scope kind (ledger scope_requests shape): the requested items, each
   *  stamped with its decision once the batch resolves */
  items?: { kind: string; path?: string; mode?: string; tool?: string
    server?: string; decision?: string }[]
  [k: string]: unknown
}

/** FR-04: one tab of a batched ask (ledger `_norm_question_batch`) */
export interface AskQuestion {
  question: string
  header?: string
  options?: { label: string; description?: string }[]
  multi?: boolean
  /** set once answered — the tab's answer (list for a multi tab) */
  answer?: string | string[]
  /** docket wire contract v3: this specific tab's docket linkage (per-tab,
   *  not per-card — one batch may cover two items) */
  work_item?: string
}

/** FR-14: one tab of the composed batch card (ledger node_ask) */
export interface AskTab {
  kind: 'question' | 'credits' | 'scope'
  // question tabs carry AskQuestion's fields
  question?: string
  header?: string
  options?: ({ label: string; description?: string } | string)[]
  multi?: boolean
  // the credits tab
  id?: string
  old?: number
  new?: number
  reason?: string
  // scope tabs: one item each, pre-labeled server-side
  item?: { kind: string; path?: string; mode?: string; tool?: string
    server?: string }
  label?: string
  /** docket wire contract v3: this tab's docket linkage (per-tab) */
  work_item?: string
}

/** FR-18: a watchdog — a free persistent pet (ledger `watchdogs`) */
export interface Watchdog {
  /** `project`: owned by a project node, firing its event (spec D1); absent/`agent` otherwise */
  owner_kind?: 'agent' | 'project'
  /** a project dog's creator: an agent's name, or `user` */
  created_by?: string
  /** a dog a superior created for its owner: the project reach it borrowed (watchdog on behalf W6) */
  reach_grant?: { project: string; via: 'setter' | 'audience' | 'setter_audience'; from: string | null }
  /** a project dog's delivery form (project-watchdogs F1): where its fires go; the engine always sends it for project dogs */
  project_delivery?: 'event' | 'broadcast' | 'queue'
  /** why a paused dog is paused */
  paused_why?: string
  template_warning?: string
  needs_credentials?: boolean
  /** Lightweight project relationship; read exact detail for retained events. */
  metadata_only?: boolean
  /** fair_queue: messages per assignment round and maximum unacked mail; default 1 */
  batch?: number
  /** slot: capacity units requested atomically in one lease; default 1 */
  slots?: number
  next_check_at?: string
  next_silence_at?: string
  id: string
  owner: string
  name: string
  kind: 'file' | 'command' | 'process' | 'stream' | 'activity' | 'event' | 'usage' | 'fair_queue' | 'slot' | 'project_listener' | 'listener_watch' | 'mqtt' | 'websocket' | 'app_listener'
  /** an `app_listener` (target = its app's ID): the declared event it listens
   *  for, and one saved panel's ID or all_panels for every copy */
  event_name?: string
  /** an `app_listener` on a topic (4.11.0) in place of event_name: an MQTT
   *  filter, or with match `regex` a regex on the whole name */
  topic?: string
  match?: 'mqtt' | 'regex'
  panel?: string
  all_panels?: boolean
  /** an `app_listener`: its app's and panel's current names, resolved by the
   *  engine on each read, or app_deleted/panel_deleted once they are gone */
  app_name?: string
  panel_name?: string
  app_deleted?: boolean
  panel_deleted?: boolean
  /** a `listener_watch`: armed project listeners that fire it */
  count?: number
  /** an `mqtt` or `websocket` dog: how it authenticates, never with what:
   *  `none`, `file: <path>` or `inline credentials (stored encrypted)` */
  credentials?: string
  /** an `mqtt` dog: the regex its payload text must match */
  payload_pattern?: string
  /** an `mqtt` dog: whether retained messages fire it too */
  retained?: boolean
  /** an `mqtt` or `websocket` dog: its connection as the engine last saw it */
  connection?: { state: 'connecting' | 'connected' | 'down' | 'refused'; since?: string; error?: string; retry_at?: string }
  /** an `mqtt` or `websocket` dog: messages it lost because they came faster than it could take them */
  dropped?: number
  /** a `websocket` dog: the messages it sends after every connect (its
   *  credentials' secret hellos are never shown) */
  hello?: unknown[]
  /** a `websocket` dog: the subprotocols it offers */
  protocols?: string[]
  /** Deprecated WebSocket compatibility projection; use connection_messages (default: notice). */
  notify_on_connect?: boolean
  connection_messages?: 'notice' | 'wake' | 'off'
  /** a `websocket` dog: a fixed message it sends every `every_s` seconds while connected */
  heartbeat?: { message: string; every_s: number }
  /** a `websocket` dog: messages written with `orgtree_watchdog action=send`, and when the last one was */
  sent?: number
  last_sent_at?: string
  /** a `websocket` dog: binary messages received (they never match a pattern) */
  binary?: number
  /** tool calls run as the owner when the dog fires; results ride its fire mail */
  fire_actions?: { tool: string; args?: Record<string, unknown> }[]
  accounts?: string[]
  windows?: string[]
  usage_events?: string[]
  threshold_percent?: number
  /** a usage dog in Fable pip mode: points relative to the pip on the weekly (all models) bar */
  fable_pip_offset?: number | null
  /** a `slot` claim (project slots): when it joined the line, its order */
  queued_at?: string
  /** a `fair_queue` listener: when its last job ended (acked or taken back),
   *  where its next wait starts */
  freed_at?: string
  /** a granted `slot` claim's public lease; only legacy snapshots carry a slot number */
  lease?: string
  slot?: number
  threshold?: string
  event_scope?: 'org' | 'subtree'
  last_output?: string
  health?: string
  fire_mode?: 'event' | 'silence'
  quiet_period_s?: number
  silence_since?: string
  target: string
  pattern?: string
  interval_s: number
  state: 'armed' | 'paused' | 'exited' | 'spent'
  at: string
  fired: number
  /**
   * D-200: a ONE-SHOT dog — it fires exactly once and removes itself as part
   * of that fire, so it never appears here again. Sparse on disk, but the
   * backend normalises it to a real boolean in BOTH projections the UI can
   * reach (`tree()` and `wd_list_row`), so it is never undefined — do not
   * infer one-shot-ness from anything else.
   */
  once: boolean
  /** Passive alert delivery; absent on old snapshots means the default wake. */
  notice?: boolean
  /**
   * D-200: a TOMBSTONE — this one-shot dog has already fired and is gone from
   * the org's arming state. It appears in `tree().watchdogs` for ~15s after
   * its fire and then never again.
   *
   * It exists so the fire can be DRAWN: the canvas animates a spark from
   * `dog:<id>` to its owner, and `launchSpark` silently draws nothing when
   * an endpoint has no position — positions come from this array, so a dog
   * that vanished the instant it fired would delete its own origin.
   *
   * Render it as departing, not as live: it is armed for nothing, its
   * `state` is `'spent'`, and pause/resume/remove on it are meaningless.
   * Always present (`false` on every live dog), never undefined.
   */
  spent: boolean
  /** a project_listener or listener_watch its project's event-listeners
   *  switch-off disabled: why (paused, unwired, re-armed by the next switch-on;
   *  docket project-event-listeners-an-enable-setting-off-by) */
  disabled?: string
  last_check?: string
  last_fired?: string
  events?: { at: string; gist: string }[]
  exit?: { code?: number | null; at?: string }
}

export type AudienceRequest = Record<string, unknown>

// ledger.py audit()
export interface AuditReport {
  live_nodes: number
  top_level_holds: number
  no_overdraft: boolean
  problems: string[]
}

// GET /api/orgs/{slug} — ledger.py tree() + api.py org_tree additions
/** the toast surface App threads everywhere: lines + an optional 12 s undo.
 *  Callers pass `r.warnings` straight through, so nullish is accepted — the
 *  implementation's `if (!lines || !lines.length) return` is the contract */
export type ToastUndo = (() => void) | { fn: () => void; label: string; available?: () => boolean }
export type ToastFn = (
  lines: string[] | null | undefined, undo?: ToastUndo | null,
) => void

export interface TreePayload {
  /** What the engine that runs this organization can do. `record_changes_v1`: normalized entity frames
   *  on the org socket. `attribution`: it records which computer a user action came through.
   *  `expect`: a save may say what it was based on and is refused once that changed (saveconflict.tsx). */
  capabilities?: { record_changes_v1?: boolean; attribution?: boolean; expect?: boolean }
  /** Client projection boundary. Omission from roots is unknown, not deletion.
   * Includes identities on the separate lineage axis as well as org rows. */
  foreground?: { catalog_revision: string; present: string[]; missing: string[];
    hidden_retired_roots?: number; retired_total?: number }
  /** §4.8 — what an archived seat's omitted runtime fields are worth, sent
   *  once per payload instead of 242 times inside it. `hydrateTree` refills
   *  from THIS rather than from a copy of the rule written in TypeScript.
   *  Absent from an older engine, which omitted nothing. */
  archived_defaults?: Partial<TreeNode>
  /** the per-org sync revision current when this payload's snapshot was
   *  acquired (2026-09-19 base+patch protocol — treesync.ts): ws patch
   *  frames with rev > this replay on top of the payload; absent from an
   *  older engine, in which case nothing replays */
  sync_rev?: number
  /** Conservative committed PG boundary carried alongside sync_rev. */
  org_rev?: number
  /** Durable user history header; absent on engines before the feature. */
  undo_history?: { rev: number; undo: import('./historyapi').HistoryTarget | null; redo: import('./historyapi').HistoryTarget | null }
  slug: string
  name: string
  workspace: string | null
  dirs: DirGrant[]
  max_top_grant: number
  default_top_grant: number
  compact_at: number
  default_tools: ToolGrant | null
  default_visibility: string
  /** default provider account ID for new hires (unbound/null = machine default) */
  default_account?: string | null
  /** the mode NEW hires are born with (D-101); existing nodes carry their own
   *  in `scope.permission_mode` and are changed one at a time in the ⚙ */
  permission_mode?: string
  /** org-wide effort fallback ("" = fall through to effort_default) — live
   *  inherit for unset nodes */
  default_effort: string
  /** Per-tier speed defaults for new hires, absent/false = OFF. */
  default_fast_mode?: Record<string,boolean>
  /** what "" resolves to, so no UI string hardcodes it (ledger DEFAULT_EFFORT) */
  effort_default?: string
  /** Quick chat's starting choices in this org, set by the template it was
   *  created from (null/absent = none); only the fields set are present */
  quick_chat?: QuickChatDefaults | null
  /** app-wide Luna pool-order default for agents without an individual setting */
  prefer_reserve_default: boolean
  credit_requests: CreditRequest[]
  tiers: Record<string, number>
  /** tier → model id, the org's own add-only table (2026-09-03): how an
   *  OpenRouter tier is named even after its favorite was deselected */
  models?: Record<string, string>
  audiences: AudienceGrant[]
  roots: TreeNode[]
  audit: AuditReport
  cost_usd_total: number
  cost_usd_unknown?: boolean
  /** slice of cost_usd_total served by API-key accounts — the cost chip's
   *  hover split. Attributed per turn from the serving account's mode
   *  (2026-09-12 redesign), replacing the V1 fallback-window slice. */
  api_cost_usd_total?: number
  /** F-04: every ask card the inbox interleaves (open + recent resolved);
   *  the header ask-icon glows iff asks_open > 0 */
  asks?: AskInfo[]
  asks_open?: number
  /** docket wire contract v3 (confirmed, mail ab255d128712): the toolbar
   *  badge count, riding the same poll as everything else here rather than
   *  a standalone timer — mirrors `asks_open`/`activeDocCount(tree.roots)`.
   *  ALWAYS present (zeros on an org with no docket activity), same numbers
   *  as `counts` on GET .../work-items. `attention` = items (not questions)
   *  with `effective_attention`, over ACTIVE AND ARCHIVED items (an
   *  archived done item with a pending question still counts). `active` =
   *  non-archived items whose status is not done/superseded/dropped, the
   *  muted fallback when attention is zero. */
  work_items_summary: {
    attention: number; active: number
    /** every manually flagged ticket as [slug, set_rev] — one identity per
     *  raise (ledger `work_attention_raises`), so a dismissed raise leaves the
     *  Work glow at once and a new raise is never hidden behind it */
    raises?: [string, number][]
  }
  user_inbox_count: number
  /** D-169: how many of those unread mails were tagged urgent by their
   *  sender. Added to `asks_open` it makes the ATTENTION count, which
   *  overrides the ordinary unread number and pulses — see `attentionPip`
   *  in canvas/shared.ts, which is the only place that rule is written.
   *  ⚠ A SUBSET of `user_inbox_count`, never a separate population: both
   *  count entries still sitting in the server's `user_inbox`. */
  urgent_unread?: number
  user_inbox_newest: string | null
  fable_lock: Record<string, unknown> | null
  /** the org-level emergency latch ({at, by}) or null (user redesign
   *  2026-09-13): while present EVERY agent is non-runnable regardless of its
   *  own `halt`. The canvas outline, the all-cards-red cascade, the halted
   *  chat banner and the release control all read THIS key — per-node `halt`
   *  never implies it. Absent from an older engine, which only interrupted. */
  killswitch?: { at: string; by: string } | null
  /** FR-18: the org's watchdogs (canvas satellites + detail panels) */
  watchdogs?: Watchdog[]
  /** Bounded operational project metadata; generic dogs are only previews. */
  watchdog_project_links?: Watchdog[]
  watchdog_counts?: Record<string, import('./canvas/watchdoggroup').WatchdogCount>
  /** the org's held project slots (canvas/slots.ts) */
  slot_leases?: import('./canvas/slots').SlotLease[]
  /** cache-protective compaction; provider/auth expiry is derived server-side */
  auto_cheap_compact?: { enabled?: boolean; occ?: number } | null
  reaction_wake?: ReactionWakeMode
  account_fallback_default?: boolean
  auto_resume: boolean
  /** cheap-compact a limit-frozen node right before its AUTO resume */
  auto_resume_compact?: boolean
  fable_limit_policy: string
  fable_filter_policy: string
  fable_filter_model?: string | null
  cascade_hire: boolean
  cascade_alloc: boolean
  audience_requests: AudienceRequest[]
  org_inbox: {
    /** ⚠ A PREVIEW — the newest few only (ledger.ORG_INBOX_PREVIEW). The
     *  canvas renders exactly one of these. The modal fetches the real list
     *  from `getOrgInbox`; the full log was 12% of the tree payload on every
     *  6 s poll for a panel that is usually closed. NEVER derive a count or
     *  an unread boundary from `entries.length` — that is what `total` is. */
    entries: OrgInboxEntry[]
    /** rows in the LOG, not in `entries` — the unread boundary counts on it */
    total?: number
    unread: number
    holders: string[]          // ledger.py extern_holders() -> list[str]
    /** which of `holders` are projects (each queues one job per outside message) */
    holder_projects?: string[]
    /** agents holding a WEAK link (`@extern-weak`, USER 2026-11-24 m020bbd1926c3): they send as the org; new
     *  outside mail still goes to `holders`. Missing on older engines: no weak-link UI at all. */
    weak?: string[]
    /** failover (USER 2026-11-25 m872c7d4f0973): the weak link acting as the holder now, while no holder can
     *  receive mail; null or missing otherwise (and on older engines) */
    acting?: string | null
    enabled?: boolean          // missing on older engines: enabled
    /** what is in force */
    mode?: 'normal' | 'dnd' | 'closed'
    /** the user's Outside communication value (USER 2026-11-25 14:10:26Z): `org` = Org decides (the default);
     *  missing on older engines (then `mode` is the user's value) */
    setting?: 'org' | 'normal' | 'dnd' | 'closed'
    /** the holders' own choice under Org decides */
    org_choice?: 'normal' | 'closed'
    /** the org mailbox lockdown (Mail hub 2.6.0 `lockdown`); missing on older engines */
    lockdown?: NetLockdownSummary
    /** hub threads (4.9.0): every thread that is open or has a link, at most 500. Missing on older engines: no
     *  thread UI at all, as with `weak`. The whole list, closed ones too, is `getOrgThreads`. */
    threads?: HubThread[]
    /** the pending thread audience requests this viewer decides */
    thread_requests?: HubThreadRequest[]
    /** thread presets a template brought, inert until applied to a contact */
    thread_presets?: HubThreadPreset[]
    /** Mail hub feeds (4.14.0): every feed the org uses, at most 500, newest activity first. Missing on older engines:
     *  no feed UI at all. The closed-off mailbox carries `[]`. */
    feeds?: HubFeed[]
    /** feed threads (docs/rust-engine/feed-threads.md section 7): one entry per feed and agent. Missing on an engine
     *  without them: no control that opens one. */
    feed_threads?: HubFeedThread[]
    /** the live agents that may hold a feed subscription now (the holder rule; never a project) */
    may_subscribe?: string[]
    multi_holder_enabled: boolean
    visible: boolean
  }
  net?: NetBlock | null        // F-06
  headless?: boolean           // §9.6
  /** A persisted restart/relaunch record projected by the backend. Standard
   *  profiles use it for machine-wide deployment; desktop-managed V2 uses the
   *  same shape for an installed-app relaunch and keeps legacy target fields
   *  only for persistence compatibility. null = nothing primed. */
  primed_restart?: PrimedRestart | null
}

/** FR-27: what supervisor.primed_restart() projects — see the header chip. */
export interface PrimedRestart {
  /** Missing on pre-transition records, which are treated as armed. */
  state?: 'armed' | 'executing'
  target: 'org' | 'mailhub' | 'both'
  by_org: string
  by_node: string
  /** ISO stamp of the arming */
  at: string
  at_ts: number
  /** the arming agent's one-line why, if it gave one */
  reason?: string
  /** ISO stamp of the armed -> executing transition. */
  triggered_at?: string
}

// ----------------------------------------------------------------- org list
// GET /api/orgs — store.list_orgs() rows + api.py orgs_list decoration.
// cost_usd_total is admin-only and skipped on a LedgerError row.
export interface OrgListEntry {
  slug: string
  name: string
  nodes: number
  live: number
  created: string | null
  cost_usd_total?: number
  working?: number             // F-09: agents with a running turn (admin list only)
  attention?: number           // open questions + unread urgent mail + attention-flagged tickets
  state?: string
  state_reason?: string | null
  unavailable_step?: string | null
  /** set when the organization runs on a remote engine: `slug` is then its alias here (remotes.ts) */
  remote?: import('../../../../packages/contracts/app-feed').RemoteMark
}

// --------------------------------------------------------------------- chat
// supervisor.py read_chat: tool chip (correlated by tool_use_id)
export interface ToolChip {
  event_id?: string
  result_event_id?: string
  name: string
  arg?: string                 // _tool_arg (supervisor.py:2611) -> str
  /** Row identity for an on-demand full-input read; never the input itself. */
  input_seq?: number
  /** Explicit root helper call; transcript is fetched only while expanded. */
  helper_transcript?: boolean
  /** Private helper snapshot input. Render locally; never read a parent row or recurse. */
  retained_input?: { input: unknown; note?: string }
  /** Failed shell output retained separately, fetched only when expanded. */
  output_seq?: number
  /** when the engine saw the call start, and when its result arrived (ISO); the
   *  chip shows the difference. Absent on older rows and on a call with no result. */
  started_at?: string
  ended_at?: string
  /** Observed stream generation duration; absent for unsupported/history calls. */
  writing_secs?: number
  /** Engine-supplied text-output count; missing is unknown, never zero. */
  output_tokens?: number
  /** The call's input (its arguments), estimated once at the end of its turn. */
  input_tokens?: number
  input_tokens_estimated?: boolean
  output_tokens_estimated?: boolean
  output_tokens_sampled?: boolean
  /** Live generation only; never an execution start or a fabricated duration. */
  writing_started_at?: string
  /** Bounded ephemeral input already observed while generating the call. */
  preview_input?: unknown
  /** Explicit file paths extracted from this tool input before it is retained off-row. */
  file_paths?: Array<{ path: string; link: boolean }>
  /** the agents, the watchdog and the docket tickets the call concerns (engine `tool_refs`); the
   *  transcript draws a link or card for each beside the call */
  refs?: Array<{ kind: 'agent' | 'watchdog' | 'ticket'; id: string;
    /** Successful docket mutation's real before/after states, not inferred from input. */
    status_change?: { from: string; to: string }
    /** Applied model at call time; null before-state means not recorded. */
    model_change?: { from: string | null; to: string } }>
  id?: string | null
  result?: string
  result_lines?: number
  truncated?: boolean
  error?: string
  images?: number
  file?: MailAttachment & { note?: string; delivery_id?: string }   // orgtree_send_file download card
  presentation?: { id: string; title: string; format?: 'markdown' | 'html' }
  /** `thread`: the hub thread a message to a `@net:` contact went out in (absent: the main conversation) */
  mail?: { id: string; to: string; thread?: string }
  /** a message to several recipients: one mail per recipient (`mail` is the first) */
  mails?: { id: string; to: string; thread?: string }[]
  /** a batch of queued jobs (orgtree_message `jobs`/`rows`): then `mails` lists every job, up to 1,000 */
  batch?: unknown
  /** a successful `orgtree_work` MUTATION names the item it acted on, so the
   *  chip can offer to open it. Absent on a failed call and on the read
   *  actions, neither of which has an item to open. */
  work?: { slug: string }
  /** Edit chips: the pre-computed structuredPatch (supervisor.py:2912-2915) */
  diff?: { plus: number; minus: number; lines: string[]; truncated?: boolean }
  /** Task/subagent sidecar totals (supervisor.py:2917-2920) — tur.get() may
   *  hand back null for any of them */
  task?: { tools?: number | null; ms?: number | null; tokens?: number | null }
  [k: string]: unknown
}

// supervisor.py read_chat message rows — several producers, optional beyond
// role/text (every producer writes `text`, supervisor.py:2743-2972); `tools`
// interleaves nulls (plumbing markers for user records)
/** A conversation row's token count (user 2026-10-27 m10e4ca6d8934 "token counts in
 *  messages of all kinds"): reported by the provider for exactly this row, estimated
 *  by the engine (with what it covers and its parts), or why it is not counted.
 *  Rows written before 4.5.0 have none. */
export interface RowTokens {
  count?: number
  estimated?: boolean
  sampled?: boolean
  reported?: string
  covers?: string
  /** A delivered message: each message's own count by mail id, as if sent alone with the
   *  framing that always comes with it (user 2026-10-27 m7c48d80b13f4, m90b8a18987ea)... */
  own?: OwnTokens[]
  /** ...and the conditional parts sent with them, itemized, and their sum (md965e01802ba). */
  extras?: { label: string; count: number }[]
  extra?: number
  not_counted?: string
}
export interface OwnTokens { id: string; count: number; estimated?: boolean; sampled?: boolean }

export interface ToolTokenCount {
  id: string
  output_tokens: number
  output_tokens_estimated: boolean
  output_tokens_sampled?: boolean
}

export interface ChatMessage {
  replies?: MailReplyWire[]
  /** Rust conversation revision; a delayed poll must not replace a newer stream commit. */
  convo_revision?: number
  /** Native Claude block order, including text before a tool in the same message. */
  content_blocks?: ({ kind: 'text'; start: number; end: number } | { kind: 'thinking'; start?: number; end?: number; sealed?: boolean; think_secs?: number }
    | { kind: 'tool'; id: string })[]
  assistant_id?: string
  assistant_ids?: string[]
  assistant_scope?: string
  assistant_revision?: number
  assistant_order?: number
  assistant_state?: 'partial' | 'complete'
  /** Retained unfinished text when its turn was interrupted or killed. */
  interrupted?: boolean
  assistant_pending?: boolean
  assistant_materialized?: boolean
  /** stream frames only (supervisor.wire_reply_frame): `text` is just what
   *  was added since `assistant_base_revision` */
  assistant_delta?: boolean
  assistant_base_revision?: number
  row_id?: string
  /** THE SHARED DURABLE IDENTITY (user ruling 2026-09-11). The CLI/journal
   *  record uuid this row was projected from (supervisor read_chat:
   *  `mrow['native_event_id'] = str(rec['uuid'])`) — the ONE id a live row
   *  and its transcript twin both carry, since the live emitter stamps the
   *  same uuid on its row. `event_id` cannot serve: a transcript row's is a
   *  byte offset into the CLI transcript, which the live side cannot compute.
   *  Absent on rows whose source record had no uuid (legacy journals, the
   *  synthetic steered rows), and the dedup guard simply skips those. */
  native_event_id?: string
  /** every record this row was projected from, primary first — present only
   *  when read_chat MERGED records into it (consecutive thinking-only records
   *  of one message). The merged record's body joins the survivor, so its id
   *  must too, or a live row paired with it could never be retired. */
  native_event_ids?: string[]
  reply_quote?: string
  thinking_reply_quote?: string
  event_id?: string
  reply_to?: EventReplyWire
  /** Validated by the profile-specific segment decoder before rendering. */
  segments?: unknown
  delivery?: unknown
  role: string
  text: string
  ts?: string | null
  /** null plumbing markers are swept SERVER-side before the payload leaves
   *  (supervisor.py read_chat: `[x for x in tools if x]`) — never null here */
  tools?: ToolChip[]
  cmd_out?: string
  summary?: string
  /** a provider compaction row: running from the harness's reported start
   *  (`compact_started_at`), then done/failed with `compact_ended_at`, or
   *  interrupted with none. Rows of older engines carry none of these. */
  compact_state?: 'running' | 'done' | 'failed' | 'interrupted'
  /** a state-history row (`kind: 'state'`): the state just entered, the
   *  one it ended and how long that one lasted; `ts` is the new state's
   *  start. Rows of older engines carry none of these. */
  state?: string
  prev_state?: string
  prev_secs?: number
  compact_started_at?: string
  compact_ended_at?: string
  /** pre-slice ordinal — the UI's stable row key (supervisor.py:2963) */
  seq?: number
  /** thinking blocks, joined + capped (supervisor.py:2938) */
  thinking_event_id?: string
  thinking?: string
  /** "thought for Xs" — gap-derived seconds (supervisor.py:2941-2943) */
  think_secs?: number
  /** Provider-reported count attributed to one completed thought response. */
  thinking_tokens?: number
  /** This row's token count; see RowTokens. */
  tokens?: RowTokens
  /** A provider compaction's reported context size before it ran. */
  pre_tokens?: number
  /** the block came signature-only: it thought, the plaintext was withheld */
  thinking_sealed?: boolean
  /** preserving-oracle exchange rows (supervisor.py:2969-2973) */
  oracle?: boolean
  /** interleaved from the durable steered log (supervisor.py:2951) */
  steered?: boolean
  /** D1: the evidence a steered row rests on — `recorded` (the CLI's own
   *  transcript holds the hook context), `accepted` (a provider accepted
   *  turn/steer), `handoff` (legacy hook fetch, receipt unconfirmed) — and
   *  the one sentence the server built from it. Rendered verbatim. */
  level?: 'recorded' | 'accepted' | 'handoff' | 'unknown'
  retried?: boolean
  confirmed_duplicate?: boolean
  receipt?: string
  /** the DISPLAY copy was capped (steered-log per-row cap); the delivery
   *  itself was whole — the desk renders a marker saying so */
  truncated?: boolean
  /** FR-17: a Codex `turn/plan/updated` snapshot (supervisor.py read_chat's
   *  `codex_plan_updated` branch) — the durable twin of a live 'plan' row,
   *  same substrate as a Claude TodoWrite tool chip (an ordinary transcript
   *  record), never a fabricated one. */
  codexPlan?: {
    steps: { step: string; status: string }[]
    explanation: string | null
    threadId: string
    turnId: string
  }
  [k: string]: unknown
}

// supervisor.py read_chat st["init"] (system init record excerpt,
// supervisor.py:1188-1194)
export interface ChatInit {
  model?: string | null
  permissionMode?: string | null
  cwd?: string | null
  /** len(ev["tools"]) — the tool COUNT, not a list (supervisor.py:1192) */
  tools?: number
  /** CLI stream-json passthrough (supervisor.py:1193) — shape is the CLI's */
  mcp_servers?: { name?: string; status?: string; [k: string]: unknown }[]
  [k: string]: unknown
}

// api.py node_chat: the durable pending-mail projection (parity №11)
export interface PendingMail {
  notice?: boolean
  event_id?: string
  reply_to?: MailReplyWire
  replies?: MailReplyWire[]
  ev?: unknown
  ev_raw?: unknown
  ev_error?: unknown
  delivery?: unknown
  id: string | null
  from: string
  kind?: string
  relationship?: string | null
  /** THIS composer's own pre-send name for the submission that created the
   *  row (schema.MailEntry client_op, echoed by node_chat and by mail
   *  segment rows). The optimistic ghost carries the same value from before
   *  the POST left, so the first payload showing this row retires that ghost
   *  by identity — no response round-trip, no text matching. Absent on rows
   *  from other senders, other tabs, and older servers. */
  client_op?: string
  body: string
  at: string
  delivering?: boolean
  /** which carrier is in flight: "turn" = drained into the turn's own text,
   *  so the transcript will take over as soon as the CLI echoes it (D-54).
   *  Absent = steered mid-task, which the transcript never carries. */
  via?: 'turn'
  /** the delivery RECEIPT (D-229, supervisor.delivering_mail): where the
   *  drained message is right now. `turn` — riding the running turn's own
   *  text; `steer` — in the steer store of a responding turn, delivered at
   *  its next tool boundary; `queued` — behind a busy turn, delivered at the
   *  next boundary or as the next turn; `stranded` — NO turn owns it and the
   *  node is idle, which the backend now prevents and the desk must never
   *  present as an ordinary "delivering…". Absent on a plain mailbox row. */
  stage?: 'turn' | 'steer' | 'requested' | 'queued' | 'stranded' | 'claimed' | 'acked'
  attachments?: MailAttachment[]
}

// GET /api/orgs/{slug}/nodes/{nid}/chat — read_chat + node_chat additions
/** one row of ChatPayload.live — the shape supervisor.live_row records */
export interface LiveRowPayload {
  event_id?: string
  reply_to?: EventReplyWire
  /** Validated by the profile-specific segment decoder before rendering. */
  segments?: unknown
  delivery?: unknown
  kind: string
  text?: string
  id?: string
  secs?: number
  sticky?: boolean
  /** render-inline-html-custom-responses: a `kind: "text"` row that is
   *  slash-command stdout (supervisor.py's two `local_command` live_row
   *  calls), NOT agent prose — the two share `kind` because that value
   *  also drives durability bookkeeping this must not disturb. The
   *  renderer's html-response grant must read this and stay closed. */
  cmd_output?: boolean
  at?: string
  /** per-node monotonic row id — the render key (see LiveRow.n) */
  n?: number
  /** the live copy was capped at emit time; the durable twin carries it whole */
  truncated?: boolean
  /** FR-2: a TodoWrite row's checklist (supervisor._todo_live_extra) */
  todos?: { content: string; status: string }[]
  /** FR-17: a Codex 'plan' row's checklist (supervisor._apply_plan) */
  plan?: { step: string; status: string }[]
  explanation?: string | null
  threadId?: string
  turnId?: string
}

export interface ChatTransient { retiring_at?: number; tool?: ToolChip; started_at?: string; tool_id?: string; stream_order?: number; reply_quote?: string; event_id: string; role: string; kind: string; text: string }

export interface ChatPayload {
  after?: string
  incremental?: boolean
  after_reset?: boolean
  message_updates?: ChatMessage[]
  assistant_identity?: number
  assistant_scope?: string
  order_epoch?: number
  conversation_id?: string
  /** Bounded source projection: seq is an identity, not a row count. */
  windowed?: boolean
  before?: string | null
  has_older?: boolean
  transient?: ChatTransient[]
  busy: boolean
  /** When the running turn was admitted (the node's `turn_started_at`);
   *  null while idle. Missing on an older backend. */
  turn_started_at?: string | null
  /** The current busy turn has produced at least one observable event.
   *  Missing on an older backend and therefore treated as false. */
  turn_activity?: boolean
  queued: number
  responding: boolean
  mcp_readiness_waiting?: boolean
  mcp_readiness_state?: string | null
  mcp_readiness_reason?: string | null
  last_error: string | null
  occupancy: number | null
  /** the transcript's own reading is an estimate: this session was compacted
   *  and no turn has measured what the summary left behind yet */
  occupancy_estimated?: boolean
  context_window?: number | null
  tool_tokens?: ToolTokenCount[]
  shell_output?: import('./shelloutput').ShellOutputFrame | null
  messages: ChatMessage[]
  /** THE DRAFT'S SUPERSESSION, AS STATE. An opaque token that changes whenever
   *  a turn's streamed text becomes durable (supervisor.draft_epoch). The desk
   *  records the token its draft began in and retires the draft when this
   *  DIFFERS — never by ordering it, never by comparing message text.
   *  Missing on an older backend, which simply leaves the frame path in
   *  charge, exactly as before. */
  draft_epoch?: string
  /** the server-owned live tail: rows this turn produced that the transcript
   *  has not caught up on yet, already swept against it server-side
   *  (supervisor._sweep_live). The client renders these; it does not build
   *  or retire them. */
  live?: LiveRowPayload[]
  init?: ChatInit | null
  mail_pending: number
  /** D-229: how many pending rows carry `stage: 'stranded'` — drained
   *  messages no turn owns. Zero on a healthy backend; absent on an older one.
   *  A DIAGNOSTIC roll-up: the desk renders the per-row `stage` (see
   *  PendingMail), and this number is what the backend suites and an operator
   *  reading the payload check. */
  mail_stranded?: number
  /** D-229: fresh user rows read_chat is HOLDING BACK this poll because their
   *  durable projection has not landed yet — rendering them raw would put the
   *  machine envelope on screen as the user's words. Held ONLY while the
   *  message's pending bubble still covers it, so the desk never shows the
   *  message zero times. Absent on an older backend; diagnostic like
   *  `mail_stranded`. */
  prompts_withheld?: number
  pending_mail: PendingMail[]
  /** FR-17: the currently-running Codex turn's real id, when one is running
   *  (supervisor.py read_chat) — null/absent otherwise, including right
   *  after a backend restart (state() resets). The progress panel prefers
   *  this identity comparison over a timestamp guess for "is this checklist
   *  from an earlier turn". */
  codex_turn_id?: string | null
}

// ------------------------------------------------------------------ inboxes
export type SentMailEntry = MailEntry & { to?: string }

// GET /api/orgs/{slug}/inbox and .../nodes/{nid}/inbox — same shape by user
// ruling (api.py user_inbox docstring)
export interface InboxPayload {
  /** Server count across every unread row excluded by the ALL-tags filter. */
  hidden_unread?: number
  oldest_unread_id?: string | null
  mail_revision?: string
  next_cursor?: string | null
  tag_choices?: string[]
  pending: MailEntry[]
  delivered: MailEntry[]
  sent: SentMailEntry[]
}

// ------------------------------------------------------------------- events
// ledger.py _log via api.py org_events / node_history — detail is open
export interface OrgEvent {
  at: string
  op: string
  actor: string
  detail?: Record<string, unknown>
  warnings?: string[]          // ledger.py _log (№1236-1241): list[str]
  [k: string]: unknown
}

// GET /api/orgs/{slug}/events
export interface EventsPayload {
  total: number
  events: OrgEvent[]
}

// GET /api/orgs/{slug}/nodes/{nid}/history — api.py node_history items
export interface HistoryItem {
  ev?: unknown
  ev_raw?: unknown
  ev_error?: unknown
  /** which computer a user action came through (people.tsx) */
  via?: unknown
  at: string
  kind: string
  actor: string
  detail: Record<string, string | number | string[]>
  warnings?: string[]          // absent on "notice" rows
}

export interface HistoryPayload {
  items: HistoryItem[]
}

// GET /api/fs — api.py fs_list (roots listing carries `home`)
export interface FsPayload {
  path: string
  parent: string | null
  dirs: { name: string; path: string }[]
  home?: string
}

// GET /api/charters
// `chars` is the body's TRUE length before `content` was capped at
// `preset_max`; `truncated` says the cap actually bit. Both exist so the hire
// form can SAY a preset was cut — it used to be cut silently.
// `charter_long` is NOT a limit: charters are uncapped (user ruling
// 2026-09-04). It is the length above which the form mentions that a charter
// rides in the agent's system prompt on every turn, so it costs tokens for
// the life of the agent. Do not reintroduce a cap from it.
export interface ChartersPayload {
  charters: {
    name: string; content: string; path: string
    chars?: number; truncated?: boolean
    // where the document lives: a user file in ~/.orgtree/charters, a
    // preset bundled with the installation (a user file shadows a bundled
    // one with the same filename), or a read-only template in one of the
    // app-wide external template folders (`dir`). External templates never
    // shadow and are never shadowed, so `name` can repeat — `path` is the
    // unique identity of a choice.
    file?: string; source?: 'user' | 'bundled' | 'external'
    dir?: string
  }[]
  preset_max?: number
  user_dir?: string
  charter_long?: number
  // each configured external folder's state, present when any is configured
  template_dirs?: CharterTemplateDirState[]
}

// One configured external charter template folder, as scanned read-only.
export interface CharterTemplateDirState {
  path: string
  status: 'ok' | 'missing' | 'not_directory' | 'link_refused' | 'invalid_path' | 'unreadable'
  error?: string
  count: number
  skipped_links?: string[]
  // `.md` entries that are not regular files (e.g. a folder named x.md)
  not_files?: string[]
  oversize?: string[]
  unreadable_files?: string[]
  listing_truncated?: boolean
  // only on GET/PUT /api/app-settings/charter-template-dirs: names and
  // paths, never bodies
  templates?: { name: string; file: string; path: string }[]
}

// GET/PUT /api/app-settings/charter-template-dirs
export interface CharterTemplateDirsPayload {
  dirs: string[]
  max_dirs?: number
  directories: CharterTemplateDirState[]
  // names found in more than one place (all are still offered as choices)
  duplicates: { name: string; locations: { source: string; path: string }[] }[]
}

// GET /api/mcp-servers
export interface McpServerInfo {
  name: string
  sources: string[]
  transport: string
}
export interface McpServersPayload {
  servers: string[]
  details?: McpServerInfo[]
}

// GET /api/host
export interface HostPayload {
  // the commit (and branch, when not main/detached) the running backend was
  // started from — frozen at process start, so it never goes stale from an
  // on-disk `git pull` alone
  build: { commit: string, branch?: string | null, started_at: string }
  cli_version: string
  /** Serving engine OS (`std::env::consts::OS`, e.g. 'windows', 'linux', 'macos'). */
  os?: string
}

/** GET /api/providers — the provider axis (FR-15 preview): which model
 *  vendors this install knows, each with its tier family and this machine's
 *  install/connect state for its CLI. `reason` is the UI's tooltip/why. */
export interface ProviderTier {
  fast_mode?: boolean
  fast_mode_versions?: Record<string, boolean>
  tier: string
  provider: string
  seat: number
  model: string
  letter: string
  /** Static model catalog display name, including the model version. */
  display_name?: string
  /** Catalog display names indexed by the selected model version. */
  display_versions?: Record<string, string>
  /** What a blank model version means on a seat that already exists, when that is not the latest (Fable: "5.1"). */
  /** the OpenRouter lane (2026-09-02): its tiers are minted at runtime from
   *  the user's favorites, so the payload carries what a static CSS class
   *  would otherwise hold — the canonical chip color — plus the catalog
   *  facts the hire surfaces show in tooltips. Absent on the CLI providers. */
  color?: string
  /** the rim of a DARK chip — the vendor accent the backend serves beside a
   *  dark colour (MiniMax orange-red, Z.AI cyan; brand palette 2026-09-03),
   *  so three dark vendors are not one dark chip. Null/absent on every light
   *  colour and on the xAI black, whose identity is the black itself. */
  accent?: string | null
  /** the display name without its `Vendor: ` prefix (`Claude Sonnet 5`) */
  name?: string
  /** local server/provider name for a language model server model. */
  server?: string
  /** the DISPLAY id — the model id without its vendor namespace
   *  (`claude-sonnet-5`), what every surface prints where it used to print
   *  the tier id; the backend keeps two favorites that would read the same
   *  at their full ids. Absent from an older backend: `modelLabel(model)`. */
  label?: string
  vendor?: string
  /** $ per MILLION tokens, in and out */
  prompt?: number
  completion?: number
  price_unknown?: string[]
  price_source?: string
  context?: number
  /** the OpenRouter catalog's tool DECLARATION for this tier's model:
   *  true/false as declared, null when the catalog entry declared nothing
   *  readable, absent from an older backend. Never an observation - see
   *  `toolsNote`, which is the one place this is turned into words. */
  tools?: boolean | null
  /** the catalog's IMAGE-INPUT declaration (`architecture.input_modalities`
   *  names image), same three states, same caveat: orgtree sends image
   *  blocks to every OpenRouter seat regardless — this only says what the
   *  catalog declared. `capabilityNote` is the one place it becomes words. */
  image?: boolean | null
  /** whether the catalog's `supported_parameters` names the `reasoning`
   *  REQUEST PARAMETER — list membership, not a claim about how the model
   *  thinks, which is why the note says "Reasoning parameter". */
  reasoning?: boolean | null
  /** a Muse tier only: whether the user's own login offers it, and which
   *  registered logins do (each by its own catalog) */
  own?: boolean
  logins?: string[]
}
/** GET /api/openrouter — the API-backed lane's credit standing. Every field
 *  is what `GET /api/v1/key` said, or null when it said nothing. */
export interface OpenRouterCredits {
  limit: number | null
  limit_remaining: number | null
  usage: number | null
  usage_daily: number | null
  usage_weekly: number | null
  usage_monthly: number | null
  is_free_tier: boolean | null
  checked_at: string | null
}
/** GET /api/openrouter — secret-free: `key_set` says a key is stored, never
 *  what it is; `connected` says openrouter.ai accepted one. Each key's own
 *  standing is its row in `keys` (no key is special, user 2026-10-14); the
 *  lane-wide `credits` stay null. */
export interface OpenRouterDoc {
  installed: boolean
  connected: boolean
  key_set: boolean
  kind: string | null
  label: string | null
  credits: OpenRouterCredits
  reason: string | null
  favorites: number
  favorites_max: number
  tiers: ProviderTier[]
  user_enabled: boolean
  /** which CLIs can drive OpenRouter agents here, and (`stored`) the one a
   *  newly added key gets — see `OpenRouterHarness`; each key's own is
   *  `OpenRouterKey.harness` */
  harness?: OpenRouterHarness
  /** every stored key in the key list's order, alike (several keys at once,
   *  ruling 2026-10-11; no key is special, user 2026-10-14) */
  keys?: OpenRouterKey[]
  /** whether any key is stored */
  any_key?: boolean
}
/** one stored OpenRouter key, secret-free. Its id (`openrouter-N`) is how the
 *  usage board, the org's account list and placement name it; `lane` is the
 *  same id. `name` is what to show: the user's `label`, else openrouter.ai's
 *  `key_label`, else "OpenRouter key N". `connected` is null before its first
 *  reading. */
export interface OpenRouterKey {
  id: string
  lane: string
  label: string | null
  name: string
  key_label: string | null
  enabled: boolean
  connected: boolean | null
  reason: string | null
  limits: UsageLimit[]
  observed_at: string | null
  /** the harness this key's agents launch on (an id from
   *  `OpenRouterHarness.harnesses`; user 2026-10-13: the harness is chosen
   *  per key). An older backend sends none. */
  harness?: string
  /** whether that harness is installed here (not: its agents refuse to
   *  launch, saying so; nothing switches silently) */
  harness_installed?: boolean
  /** live agents billing this key pinned to their harness (hired with an
   *  explicit one): a change of the key's harness skips them */
  pinned_seats?: number
}
/** GET /api/orgs/{slug}/nodes/{nid}/harness?tier=: the agent settings Model
 *  tab's Harness row (user 2026-10-29), DECIDED IN THE BACKEND
 *  (`harnesses::seat_row`). An OpenRouter or language model server seat
 *  follows its key's or server's harness, or keeps one of its own. The hire
 *  dialog's row has the same shape: GET /api/orgs/{slug}/hire-harness
 *  (`harnesses::hire_row`; no pin, no current harness, no move). */
export interface NodeHarness {
  tier: string
  /** the lane whose harness it chooses; null: that tier has no choice */
  lane: 'openrouter' | 'langserver' | null
  /** what Follow follows: the key's or server's harness, and whose */
  follow: { id: string; label: string; installed: boolean; source: 'key' | 'server'; name: string } | null
  /** its own harness, if it has one */
  pin: string | null
  /** what its session runs on now */
  current: string | null
  /** every harness it may choose, as the key dialog lists them */
  options: ({ id: string; label: string; installed: boolean; available: boolean; why: string } & HarnessProblem)[]
  /** the tab's model change takes it to another lane or server: its
   *  harness is chosen after that change is saved */
  moves?: boolean
}
/** GET /api/harnesses: the engine's one harness registry (harnesses.rs) */
/** Why a harness that was found on this computer cannot run agents now: it did not answer in time and is
 *  checked again (`slow`), or it cannot be used (`broken`). Absent on older engines. */
export interface HarnessProblem {
  problem?: 'slow' | 'broken' | null
  problem_text?: string | null
}
export interface HarnessesDoc {
  harnesses: HarnessInfo[]
}
export interface HarnessInfo extends HarnessProblem {
  id: string
  name: string
  what: string
  installed: boolean
  /** Cached CLI discovery; older engines may omit it. */
  version?: string | null
  /** chosen per OpenRouter key, language model server and hire (else it runs its
   *  own provider's agents only) */
  selectable: boolean
  providers: { id: string; label: string }[]
  install_url: string | null
  install: string
}
/** one candidate CLI and why it can or cannot run an OpenRouter agent.
 *  `state` is deliberately four-valued (`missing` · `unavailable` ·
 *  `unauthenticated` · `unsupported` · `available`): the four failures need
 *  four different next actions from the person reading them, and `why`
 *  carries the sentence that says which. */
export interface OpenRouterHarnessOption extends HarnessProblem {
  id: string
  label: string
  state: string
  available: boolean
  installed?: boolean
  why: string
  version?: string | null
  path?: string
}
/** the selector, DECIDED IN THE BACKEND. The renderer draws this and derives
 *  nothing from it: `enabled` false with `unavailable` false is the
 *  exactly-one-harness case (show `selected`, grey the control out), and
 *  `unavailable` true is the neither case (no choice is offered at all). */
export interface OpenRouterHarness {
  harnesses: OpenRouterHarnessOption[]
  /** what a newly added key gets (the first key's harness, else the old
   *  global setting); not necessarily `selected` */
  stored: string
  default: string
  enabled: boolean
  unavailable: boolean
  /** the harness actually usable right now, or null when none is */
  selected: string | null
  /** the sentence to show when the control is not a live choice */
  explain: string
}
/** the Language model server lane (App settings › Providers › Language model server):
 *  the user's own model servers, each driven by one installed harness.
 *  GET /api/langservers — secret-free: `key_set` says a key is stored. */
export interface LangServerDoc {
  servers: LangServer[]
  presets: LangServerPreset[]
  /** a new server's seat price (each server sets its own) */
  default_seat: number
  max_seat: number
  /** below this window an agent's own prompt leaves no room to work */
  min_context: number
  /** the window a model gets when neither the server nor the user names one */
  default_context: number
  user_enabled: boolean
}
export interface LangServerHarness extends HarnessProblem {
  id: 'claude-code' | 'codex-cli' | 'opencode'
  label: string
  available: boolean
  /** not installed: never offered (user 2026-10-13), only named on a
   *  server added with it */
  installed: boolean
  /** why it cannot drive this kind of server (empty when it can) */
  why: string
}
export interface LangServerPreset {
  id: 'ollama' | 'lmstudio' | 'llamacpp' | 'vllm' | 'opencodego' | 'custom'
  label: string
  /** the default address ('' for Custom…) */
  address: string
  /** the path the preset sets under the address (OpenCode Go: openai/v1); '' for the rest */
  base_path?: string
  /** the add form asks for an API key */
  key?: boolean
  claude: boolean
  codex: boolean
  note: string
  harnesses: LangServerHarness[]
}
export interface LangServerModel {
  /** the id the server knows the model by */
  id: string
  /** the hireable tier (`ls-<server>-<model>`) */
  tier: string
  label: string
  offered: boolean
  /** the window the user set (null: use the detected one) */
  context: number | null
  detected_context?: number | null
  /** the window agents on it are told */
  context_in_use: number
  too_small: boolean
}
export interface LangServer {
  id: string
  preset: LangServerPreset['id']
  label: string
  address: string
  harness: 'claude-code' | 'codex-cli' | 'opencode'
  api: 'anthropic' | 'responses' | 'chat_completions'
  base_path: string
  /** what the harness is pointed at */
  base_url: string
  max_agents: number
  /** credits each agent on this server's models holds */
  seat: number
  enabled: boolean
  key_set: boolean
  /** live unpinned seats on this server's models that follow its harness */
  following_seats?: number
  /** live seats on this server's models pinned to their own harness */
  pinned_seats?: number
  /** per harness id, how many live seats on this server are pinned to it */
  pinned_harnesses?: Record<string, number>
  models: Record<string, LangServerModel>
  /** Last successful stored-server probe, retained only for this engine run. */
  last_probe?: LangServerProbe & { at: string }
  created_at: string
}
/** one org's agents brought to a server's new seat price (PATCH reply) */
export interface LangServerRepriced {
  org: string
  repriced?: { node: string, from: number, to: number }[]
  /** why that org's agents kept their old seats (no room in their superiors' grants) */
  error?: string
}
/** POST /api/langservers/probe — what a server says about itself */
export interface LangServerProbe {
  reachable: boolean
  error?: string
  version?: string | null
  note?: string
  models: LangServerProbeModel[]
  /** how many models the server lists (a check of some models only lists those) */
  listed?: number | null
}
export interface LangServerProbeModel {
  id: string
  /** the window the model was trained for */
  max_context?: number | null
  /** the window it runs with now (loaded models only) */
  loaded_context?: number | null
  /** Ollama: the window its Modelfile sets (num_ctx) — what every request
   *  that names none gets, whatever OLLAMA_CONTEXT_LENGTH says */
  configured_context?: number | null
  size?: number | null
  parameters?: string | null
  quantization?: string | null
  tools?: boolean | null
  /** Ollama: the model family (qwen35moe, llama…) */
  family?: string | null
  /** Ollama: what the model can do (completion, tools, thinking, vision…) */
  capabilities?: string[] | null
}
/** one catalog row as the picker shows it (prices per MILLION tokens) */
export interface OpenRouterModel {
  id: string
  /** without its `Vendor: ` prefix */
  name: string
  /** the id without its vendor namespace (see `ProviderTier.label`) */
  label?: string
  vendor: string
  prompt: number
  completion: number
  cache_read: number
  price_unknown?: string[]
  price_source?: string
  context: number
  /** three-state, as the catalog declared it (see `ProviderTier.tools`);
   *  null is 'declared nothing readable', NOT 'declared no support' */
  tools: boolean | null
  /** image input and the reasoning request parameter, the same three
   *  states (see `ProviderTier.image` / `.reasoning`); optional because an
   *  older backend's rows do not carry them, and absent reads as unknown */
  image?: boolean | null
  reasoning?: boolean | null
  free: boolean
  /** release date, unix seconds; 0 when the catalog did not carry one */
  created: number
  letter: string
  color: string
  /** the rim of a dark card (see ProviderTier.accent); null on a light one */
  accent?: string | null
  /** already a favorite */
  selected?: boolean
}
/** the picker's ordering vocabulary; `relevance` is the id-over-name ranking */
export type OpenRouterSort = 'relevance' | 'input' | 'output' | 'recency'
export interface OpenRouterModelsPage {
  query: string
  offset: number
  limit: number
  total: number
  items: OpenRouterModel[]
  sort: OpenRouterSort
  order: 'asc' | 'desc'
  group_by_vendor: boolean
  /** an explicit sort has displaced relevance ranking for a non-empty query */
  relevance_displaced: boolean
  /** vendor of the row before this page, so a split group heading can say
   *  "continued"; null when grouping is off or this is the first page */
  prev_vendor?: string | null
}
export interface ProviderInfo {
  id: string
  label: string
  cli: string
  tiers: ProviderTier[]
  status: {
    installed: boolean
    version?: string | null
    path?: string | null
    /** how the CLI was found: 'env' | 'pin' | 'path' | '' */
    source?: string
    connected?: boolean
    email?: string | null
    /** 'chatgpt' (subscription login) or 'api-key' */
    kind?: string | null
    codex_home?: string
    /** the OpenRouter entry only: a key is stored (its "installed"), the
     *  key's label at openrouter.ai, the credit standing, favorites count */
    key_set?: boolean
    label?: string | null
    credits?: OpenRouterCredits
    favorites?: number
  }
  hire_enabled: boolean
  /** Engine-classified unavailability; never inferred from human error text. */
  hire_reason?: 'signed_out' | 'not_installed' | 'turned_off' | 'unavailable' | null
  /** Optional preview inventory preserves provider model switches while signed out. */
  preview_tiers?: string[]
  reason: string | null
  /** D-203 (`settings-menu`): the user's own on/off switch for this provider,
   *  machine-wide. OMITTED MEANS ON — an old backend must not read as every
   *  provider switched off. Deliberately separate from `status.installed`:
   *  the UI needs to tell "absent" from "turned off". See `HireState`. */
  user_enabled?: boolean
  /** "openai" only (item 12): the reserve POOL a `luna` hire spends first —
   *  granted / spent / when it resets / what a luna turn would be sent as
   *  now. Disclosure, not an offer gate: no tier hides on it. OMITTED on
   *  an old backend. */
  reserve?: ReserveInfo | null
  /** ⚠ DEPRECATED aliases of `reserve.granted` kept for older bundles; they
   *  no longer gate any tier (gpt-reserve is not hireable at all — see
   *  `LEGACY_CODEX_TIERS`). Do not add readers. */
  reserve_hire_enabled?: boolean
  reserve_reason?: string | null
  /** "openai" only: how far the resolved Codex CLI has drifted from what is
   *  available. Nothing in this repo ever refreshes the pin, and OpenAI gates
   *  rollout models on the CLI version — a stale pin once HID Astra and the
   *  old refusal message blamed the account for it (Astra is always offered
   *  since 2026-09-24; the pin still limits what a turn can run). OMITTED on an old
   *  backend and on every other provider. */
  cli_version?: CodexCliVersion
  /** "muse" only: the provider card's Muse facts and every Muse login as the
   *  hire and settings surfaces read it (`logins`, the user's own first).
   *  OMITTED on an old backend and on every other provider. */
  /** `session0`: the engine runs in Windows Session 0, where Muse's write
   *  seats run without its OS sandbox (user 2026-10-13 20:16Z) */
  muse?: { logins?: MuseLoginDoc[]; session0?: boolean } | null
}
/** One Muse model's levels on one login: its catalog row's `variants` in
 *  Muse's own names, lowest first, and its default. */
export interface MuseModelLevels {
  model: string
  efforts: string[]
  default_effort?: string | null
}
/** One Muse login as `/api/providers` › `muse.logins` describes it: `account`
 *  null is the user's own login. Per tier it offers by ITS OWN catalog as last
 *  read: the latest model's levels and each offered version's. A tier absent
 *  here is not offered on this login; `state` other than `ready` means its
 *  catalog is not known (`unknown`, with why) or it is signed out. */
export interface MuseLoginDoc {
  account: string | null
  kind: 'subscription' | 'apikey'
  state: 'ready' | 'signed_out' | 'unknown'
  reason?: string | null
  tiers: Record<string, { latest?: MuseModelLevels | null; versions?: Record<string, MuseModelLevels> }>
}
/** The reserve pool (item 12), as `/api/providers` describes it. Three-valued
 *  on purpose: `granted`/`exhausted` are `null` when the board could not say —
 *  unknown is not withdrawn, and unknown is not spent. */
export interface ReserveInfo {
  pool: 'reserve'
  model: string
  granted: boolean | null
  exhausted: boolean | null
  percent: number | null
  resets_at: string | null
  reason: string | null
  evidence: string
  board_age: number | null
  complete: boolean
  /** what a luna turn would be SENT as right now, by the same resolver the
   *  turn uses (cached evidence only) — a forecast, never a receipt */
  route: { route: 'reserve' | 'direct'; model: string; reason: string } | null
}
/** The account SERVING an agent's running inference (user requirement
 *  2026-09-13). Every field is registry metadata the accounts UI already
 *  shows; nothing here is a credential, a token or a profile path.
 *
 *  ⚠ THE BACKEND DECIDES WHETHER THIS EXISTS AT ALL, not the renderer. It is
 *  non-null for an authoritative active turn, or for an idle Codex node's
 *  effective configured account when multiple identities are registered. An
 *  `account-env-mismatch` active spawn reads as unknown, never as the id it
 *  carries. Codex plurality is based on registered identities; other provider
 *  than one AVAILABLE account — because with one account there is nothing to
 *  disambiguate. So a surface renders it or omits it; it never re-derives the
 *  rule, and the near-zoom node and the Desk header therefore cannot disagree
 *  about when the card appears. */
export interface ServingAccount {
  /** the canonical API selector — `provider/primary` for an ambient login,
   *  the managed id otherwise. The SAME composer `account_label` uses for the
   *  bound account, so comparing serving against bound compares like with
   *  like rather than two spellings. */
  id: string
  /** Exact safe token shown on the node and Desk card. */
  display?: string | null
  provider: string
  /** display metadata only, and explicitly not identity: the registry's own
   *  rule is that a mutable label never stands in for the account. Null when
   *  the row carries none. */
  label?: string | null
  /** the observed address on the row, when one has been observed. */
  email?: string | null
  /** `authenticated` | `unauthenticated` | `unobserved` — the third "gates
   *  nothing and renders as itself, never as ready". */
  auth: string
  /** `ready` | `limited` — whether this account currently holds an active
   *  limit mark. A hover detail, never a reason to hide the card: an account
   *  that has just gone limited is exactly when knowing who is serving
   *  matters most. */
  state: string
  /** True when this account was authoritatively identified as serving the
   * current turn; false for an idle Codex configured-account card. Older
   * payload fixtures omit this field and are treated as active by the renderer. */
  active?: boolean
}

/** A routed (luna) node's ACTUAL route — the turn in flight, or the last one
 *  (item 12; user spec 2026-09-04). `live` is the whole difference between
 *  "reserve" and "last: reserve": a token that cannot tell a running turn
 *  from yesterday's would be the stale-state failure the spec names, so the
 *  backend composes `label` from `live` and the desk/card render it verbatim.
 *  `model` is what was SENT; `reported_model` is what the provider echoed
 *  back — never merged, neither is a measurement of which weights answered.
 *  `null` on every tier that does not route and on an old backend. */
export interface CodexRouteInfo {
  route: 'reserve' | 'direct'
  pool: 'reserve' | 'plan'
  model: string
  requested: string
  reason: string
  selection: 'preflight' | 'retry'
  /** the pool the node's checkbox asks for FIRST — recorded apart from
   *  `route`/`pool`, which are what actually ran */
  prefer: 'reserve' | 'plan' | null
  outcome: string | null
  reported_model: string | null
  /** the server's own `model/rerouted` for this turn, when it sent one —
   *  the one case the pool that RAN differs from `pool` (the one selected).
   *  `served_pool` is the destination's pool, or null when the destination
   *  is a model no pool is known for; the backend's `label` already follows
   *  both, these are for the tooltip */
  rerouted?: { fromModel: string | null; toModel: string | null
    reason: string | null } | null
  served_pool?: 'reserve' | 'plan' | null
  live: boolean
  at: string | null
  /** IS THIS TURN ON THE RESERVE BUCKET (user ruling 2026-09-16: "dont show a
   *  card on a luna when it isnt running on reserve; only show a card when
   *  its on reserve"). THREE-VALUED, and the third value is the point:
   *  `true` = it ran or is running on reserve, `false` = it ran on the plan
   *  pool, `null` = NOT ESTABLISHED — an unattributable provider reroute, a
   *  tier that does not route, or an older backend that never sent the
   *  field. `null` IS NOT `false`: hiding on it is a deliberate refusal to
   *  claim a lane, not a negative reading. The backend composes it
   *  (`codex_route.on_reserve`) from the same record it composes `label`
   *  from; no surface re-derives it, and nothing derives it from the tier —
   *  deriving it from the tier is the bug this field was added to end. */
  on_reserve?: boolean | null
  label: string | null
}
/** ⚠ `update_available` is a TRISTATE: `null` means "cannot tell" (no CLI, no
 *  update check, an unparsable version, or a check too old to be evidence) and
 *  must NOT be rendered as "up to date". `path`/`source` matter because
 *  `codex_path()` resolves env > `<ORGTREE_DATA>/codex` pin > PATH and the pin
 *  lives under the data root — a differently-rooted process runs a different
 *  binary, so a version with no provenance misleads. */
export interface CodexCliVersion {
  path: string | null
  source: string
  version: string | null
  latest: string | null
  checked_at: string | null
  check_age: number | null
  update_available: boolean | null
  evidence: string
}
export interface CatalogColorSpec {
  hex: string
  backing?: string
  accent?: string
  light_backing?: string
  light_backing_scope?: 'hire' | 'token_and_hire'
}

export interface CatalogTierEntry {
  tier: string
  provider: 'claude' | 'openai' | 'google' | 'muse'
  seat: number
  letter: string
  display_family: string
  label?: string | null
  group?: string | null
  default_order: number
  model: string
  versions: string[]
  allow_version_pin: boolean
  color: CatalogColorSpec
  css_aliases?: string[]
  context?: number | null
  conditional: boolean
  setting_gated?: boolean
  legacy: 'none' | 'opt_in' | 'hard' | 'conditional'
  effective_legacy: 'none' | 'opt_in' | 'hard'
  exclude_from_autopsy?: boolean
}

export interface CatalogDiagnostic {
  path: string
  tier?: string | null
  message: string
}

export interface CatalogPayload {
  schema_version: number
  path?: string | null
  source: 'shipped' | 'overlay' | 'last_good' | 'shipped_fallback'
  valid: boolean
  errors: CatalogDiagnostic[]
  provider_groups?: Record<string, string[]>
  /** live agents on a tier the list doesn't hold, as Orgtree found them when it started */
  missing?: { tier: string; why: string; agents: { org: string; name: string }[] }[]
  tiers: CatalogTierEntry[]
}

export interface ProvidersPayload {
  providers: ProviderInfo[]
  /** Effective model-tier catalog loaded at engine startup (shipped defaults + optional
   *  data-directory model-catalog.json overlay) plus atomic validation diagnostics. */
  catalog?: CatalogPayload
  /** the engine's first sign-in check has not landed: a provider that is
   *  absent or signed out has not been checked yet */
  checking?: boolean
  /** ⚠ MACHINE-WIDE, PER PROVIDER — not per org (user decision 2026-09-12).
   *  Orgs inherit both. Keyed by provider id; only API-key-capable providers
   *  appear in `apikey_fallback`, and an older backend omits both maps
   *  entirely, which reads as "this build has no such lane" rather than off. */
  apikey_fallback?: Record<string, boolean>
  subscription_inference?: Record<string, boolean>
}

/** GET/PUT /api/app-settings/runtime — machine behavior, never org state. */
export interface RuntimeSettingsPayload {
  /** Separate Antigravity Claude 5.5 tiers; off by default. */
  antigravity_claude_enabled?: boolean
  /** Default Antigravity CLI transport (`acp` or `stream-json`); defaults to `acp`. */
  antigravity_transport?: AntigravityTransport
  enter_key_behavior?: import('./composerkeys').EnterKeyBehavior
  /** Opt-in inline wrapping of object mentions; absent is off. */
  wrap_object_mentions?: boolean
  quick_staff_behavior?: 'request' | 'under_assignee' | 'top_level'
  /** Default off: Request staffing offers no account choice until the user
   *  turns on "Include account selection when requesting staffing". Absent
   *  from an older engine, which also reads as off. */
  quick_staff_request_accounts?: boolean
  git_periodic_fetch_enabled: boolean
  warming_enabled: boolean
  /** Default on: real 20-minute checkups replace disposable cache reads. */
  working_checkups_enabled: boolean
  /** Default off: preserve no-wait startup until the operator opts in. */
  wait_for_mcp_tools_enabled: boolean
  /** Default on: when the user's mail to a project has no fair_queue
   *  listener, wake one agent under it to arm one. Absent from an older
   *  engine, which reads as on. */
  project_listener_wake_enabled?: boolean
  /** The built-in live engine feed (default on, port 47830). Absent from an older engine. */
  live_feed_enabled?: boolean
  live_feed_port?: number
  live_feed_status?: { state: 'off' | 'listening' | 'error'; url?: string; error?: string }
  /** Default on (app-wide, the USER's own actions only; agents always
   *  bubble): a hire / re-hire of yours raises ancestor grants when it needs
   *  more credits. Absent from an older engine, which reads as on. */
  credit_bubble_hire_enabled?: boolean
  /** The same for your allocations and model upgrades. */
  credit_bubble_alloc_enabled?: boolean
  /** Default off: take detected secrets out of every export (USER 2026-11-23). Absent from an
   *  older engine, which cannot export. */
  export_strip_secrets?: boolean
  /** How your own import or duplicate takes spare credits away when the saved grants do not
   *  fit. Default bottom-up. */
  import_shrink_strategy?: 'bottom-up' | 'top-down' | 'even'
  /** Default on: suggest redacted, user-approved GitHub feedback. */
  suggest_agent_feedback_enabled?: boolean
  /** Default off: nudge an idle agent about the unfinished items it owns. */
  idle_docket_reminders_enabled: boolean
  /** Default off: additionally remind agents about their own BLOCKED items,
   *  but only while every remaining ticket in the organization is blocked. */
  blocked_docket_reminders_enabled: boolean
  /** The live machine-wide limit on concurrent agent turns (default 16) and
   *  the fair queue behind it. Absent from an older engine. */
  max_concurrent_turns?: number
  /** Stored turn limits in seconds, 0 = off (defaults 86400 and 600). */
  turn_timeout_s?: number
  turn_idle_s?: number
  /** Verbose engine logging (every method call and return, request
   *  headers); live. Pinned when ORGTREE_LOG_VERBOSE set it for this run. */
  verbose_logging?: boolean
  verbose_logging_pinned?: boolean
  turn_slots?: { limit: number; held: number; waiting: number
    waiting_by_org: Record<string, number> }
}

export interface TurnSlotQueued { since: number; limit: number; waiting: number }

/** one bar of the host subscription's rate-limit standing (GET /api/usage —
 *  the same readout Claude Code shows under /usage). `model` is the display
 *  name on scoped limits ("Fable"); null on the account-wide ones. */
export interface UsageLimit {
  kind: string
  group: string
  percent: number | null
  severity: string | null
  resets_at: string | null
  is_active: boolean | null
  model: string | null
  /** Provider-supplied display label. Claude's established kinds omit it;
   *  Codex uses it for named quota buckets and their actual window lengths. */
  label?: string | null
}

export interface UsagePayload {
  available: boolean
  error?: string
  /** D-231 expansion: a REAL, structured "this login is no good" signal —
   *  never inferred from `error`'s wording, which can be reworded any time.
   *  Claude: a 401/403 from the usage API that survived throttle
   *  discrimination (see limits.py's `_is_credential_rejection`). Absent
   *  means "no", not "unknown" — omitted rather than false so an older
   *  backend cannot be mistaken for "definitely fine". */
  reauth_required?: boolean
  /** WHICH fact produced `reauth_required` — kept distinct on purpose
   *  (root's review ruling): `'measured_403'` is a server-rejected
   *  credential (Claude); `'not_connected'` is a LOCAL observation
   *  (Codex/Antigravity — their usage read never touches a raw HTTP
   *  endpoint, so there is no 403 to measure). Never flatten these into
   *  one undifferentiated "needs sign-in" fact. */
  reauth_evidence?: 'measured_403' | 'not_connected'
  limits?: UsageLimit[]
  plan?: string
  /** The signed-in profile's address (show-the-claude-account-email-in-
   *  usage) — the same identity metadata `/api/providers` already shows in
   *  App settings; Codex/Antigravity carry the equivalent on `label`. Empty
   *  or absent when unknown, never a stale value from a previous sign-in. */
  email?: string
  /** Time of the provider observation, not merely when the UI read it. */
  observed_at?: string | null
  /** Extra usage credits the provider REPORTS for this account (docket
   *  v3-usage-panel-show-extra-usage-credits-per-acco). Absent when there are
   *  none or the provider reports none — the panel then shows nothing extra,
   *  never a 0. Codex: `account/rateLimits/read` credits; Claude: the usage
   *  answer's `spend.balance`. */
  credits?: UsageCredits
}

/** An account's extra usage credits, exactly as its provider reported them.
 *  `unit` is `'credits'` (Codex's own unit) or an ISO currency code. */
export interface UsageCredits {
  /** null only when `unlimited` */
  balance: number | null
  unit: string
  unlimited: boolean
}

/** GET /api/accounts — machine-local account routing (user redesign
 *  2026-08-25). One panel truth: the PRIMARY row is whoever Claude Code is
 *  signed in as on this machine (not switchable from the UI — the CLI login
 *  is the only mover), `keys` are the registered fallback rows in priority
 *  order, and `assignments` says which row each model tier's prompts
 *  currently go to. NO token material in any payload: a pasted key crosses
 *  the wire once, inward, and every response speaks in opaque row ids. */
export interface AccountsPayload {
  version: number
  primary: { signed_in: boolean; email: string | null }
  /** priority order after primary. (No `duplicate` flag: greying a key that
   *  resolved to the login's own account was retired 2026-08-25 by the user —
   *  a setup-token key can never resolve its account, so the check could only
   *  ever fire for v1-migrated rows. See accounts.py's module docstring.) */
  keys: {
    id: string
    /** 1-based position among the key rows — the "fallback N" the usage
     *  modal and the desk's serving label both cite. Server-counted, so the
     *  three surfaces cannot disagree after a delete. */
    ordinal: number
    /** the account this key resolved to. IDENTITY, never credential — null
     *  while the profile lookup has not succeeded yet (it retries lazily). */
    account_uuid: string | null
    /** Observed when this backend registered the paste: a lower bound on
     *  survival, not a claim about when an external CLI minted the key. */
    registered_at?: string | null
    /** Optional operator-supplied external mint-session provenance. */
    mint_config_dir?: string | null
    /** The backend registration session's config directory, deliberately
     *  distinct from the external mint-session directory. */
    registered_from_config_dir?: string | null
    /** Last decisive isolated probe result; null means legacy or unknown. */
    liveness?: 'alive' | 'limited' | 'dead' | null
    /** Last probe attempt, including UNKNOWN attempts retained for cadence. */
    liveness_checked_at?: string | null
  }[]
  /** tier → where its prompts go. `account` is "primary", a key id, or null
   *  (no usable account at all). `available: false` means nothing has
   *  capacity: the chip sits dimmed on the row that refreshes soonest,
   *  `refresh_at` (ISO) saying when. */
  assignments: Record<string, {
    account: string | null
    available: boolean
    refresh_at: string | null
  }>
  /** POST /api/accounts/keys only: the row the pasted key landed on. */
  registered?: string
  /** DELETE /api/accounts/keys/{id} only. */
  removed?: boolean
}

/** one account's marks-derived standing (registry rows and the per-account
 *  usage endpoint both carry it): per-pool "limited until", each mark naming
 *  whether it was observed or inferred — never summed across accounts. */
export interface AccountStanding {
  auth: string
  state: string
  marks: Record<string, { until: number; provenance: string; window?: string }>
}

/** GET /api/accounts — one row of the symmetric account REGISTRY (multi-
 *  account D5; distinct from the legacy key readout at /api/accounts/readout).
 *  `ambient` says this row's usage is already the host board a provider lane
 *  of the usage modal shows (the primary Claude login, the ambient Codex
 *  home) — the modal renders every row where it is false, so each registered
 *  account's standing appears exactly once. */
export interface AccountRegistryRow {
  /** Compatibility API field: managed ID or provider/primary. The UI derives
   * identity from id/ambient and email, never from a mutable name or label. */
  name?: string
  id: string
  provider: string
  harness: string
  label: string
  credential: { kind: string; path?: string; token_ref?: string
                default_config?: boolean }
  identity: Record<string, string>
  auth: string
  tint_ordinal: number
  origin_org?: string
  registered_from?: string
  ambient?: boolean
  /** 'apikey' = a metered API-key account (absent = subscription) */
  mode?: string
  /** App-wide active switch; older registry payloads omit it. */
  enabled?: boolean
  standing: AccountStanding
  bound: { org: string; node: string; state: string }[]
}

export interface AccountRegistryPayload {
  accounts: AccountRegistryRow[]
  primary: string
  /** Who each provider's HOST login — the `provider/primary` selector shown
   *  as `default` — is signed in as. It rides BESIDE the rows because that
   *  login often has no registry row at all, and every account surface reads
   *  its address from here so none of them can disagree. Absent from an older
   *  backend, which reads as "nothing observed", never as an error. */
  host_identity?: Record<string, { email?: string | null } | undefined>
}

/** GET /api/accounts/{id}/usage — a REGISTRY account's own usage: the same
 *  bars/tiers shape as AccountUsage, plus the row's marks-derived standing. */
export type RegisteredAccountUsage = AccountUsage & {
  standing?: AccountStanding
}

/** GET /api/accounts/usage[/{account}] — one account's usage standing, the
 *  same normalized bars as UsagePayload plus which row it describes.
 *  `plan` is the subscription tier, read from THAT ROW'S OWN credentials
 *  file. It used to ride only the primary entry, because the sole reader was
 *  the host-store one — so a second signed-in Claude Code account rendered
 *  its bars with no tier beside them. Absent still means the provider
 *  reported none; it is never defaulted. */
/** one model tier's standing ON ONE ACCOUNT — `available` is "this account
 *  still has capacity for this tier", NOT "this tier runs here" (the panel's
 *  gutter chips answer that, and the two legitimately differ). `pool` names
 *  the tiers that share this one's capacity, itself included, and is null for
 *  a tier that stands alone — haiku/sonnet/opus are one subscription bucket,
 *  so a limit on any of them marks all three.
 *
 *  ⚠ `pool: null` does NOT mean "never marked alongside the others". Since
 *  D-152 fable RIDES ALONG with a subscription limit — it can show as waiting,
 *  at the same time as the bucket, while still reporting no pool of its own.
 *  Nothing renders `pool` today; read it as "shares the same capacity", never
 *  as "these are the only tiers that move together". */
export interface TierStanding {
  tier: string
  available: boolean
  refresh_at: string | null
  pool: string[] | null
}

/** GET /api/accounts/usage — an API-key account's accumulated local metering
 *  (registry `spend_of`). Zeros, never absent fields, when it never ran. */
export interface AccountSpend {
  usd_total: number
  turns: number
  /** epoch SECONDS (registry `add_spend` stamps `time.time()`), not ISO:
   *  when metering for this row began, and its last update. null while it
   *  has never served a turn. */
  since?: number | null
  updated_at?: number | null
}

export interface AccountUsage {
  account: string
  label: string
  /** Extra usage credits the provider REPORTS for this account (docket
   *  v3-usage-panel-show-extra-usage-credits-per-acco). Absent when there are
   *  none or the provider reports none — the panel then shows nothing extra,
   *  never a 0. Codex: `account/rateLimits/read` credits; Claude: the usage
   *  answer's `spend.balance`. */
  credits?: UsageCredits
  /** Observed login email. Older host payloads carried this in label. */
  email?: string | null
  /** Present for a non-Claude provider section in the combined usage modal. */
  provider?: string
  available: boolean
  /** a KEY row's answer in place of percentages, which it can never have
   *  (user ruling 2026-08-25): the internal routing state we hold for this
   *  account — which models it still has capacity for, and when the spent
   *  ones come back. Absent on the primary, which reports real usage. */
  tiers?: TierStanding[]
  /** ⚠ this account CANNOT report usage, ever — not an outage. A
   *  `claude setup-token` key is inference-only and the usage endpoint needs
   *  a scope it never carries (D-147), so the server answers from local state
   *  without a request. Rendered as a settled note rather than an error,
   *  because a blank meaning "impossible" and a blank meaning "unknown" must
   *  not look the same. */
  unsupported?: boolean
  /** ⚠ WHAT A PERSON READS, and nothing else (user ruling 2026-09-11 —
   *  "usage unavailable; start a turn on this account to see usage"). A raw
   *  `HTTP 403 error code: 1010` here told the user nothing they could act
   *  on and read as "your account is broken" when it was not. The technical
   *  line moved to `detail`. */
  error?: string
  /** The technical line behind `error`, for diagnosis — never the headline.
   *  Present when we have one; absent is normal, not an omission. */
  detail?: string
  /** D-231 expansion: see UsagePayload's own field — same trigger (the
   *  panel shows a sign-in button either way), but `reauth_evidence` keeps
   *  Codex/Antigravity's LOCAL "installed but not signed in" observation
   *  distinct from Claude's server-measured 401/403 — never relabel one as
   *  the other.
   *
   *  ⚠ `reauth_required` is set ONLY when something actually JUDGED the
   *  credential. A refresh that never reached the OAuth server — an edge/WAF
   *  block, a throttle, a moved endpoint, a dropped connection — leaves it
   *  absent however authoritative its status code looked. That distinction
   *  is the whole of the 2026-09-11 fix: subproxy's `403 error code: 1010`
   *  was a Cloudflare block on a scripting User-Agent, and showing a sign-in
   *  button for it sent the user at a ritual that could not help. */
  reauth_required?: boolean
  /** `'measured_refresh_rejected'`: the OAUTH TOKEN endpoint refused the
   *  refresh token itself (an `invalid_grant`, or a bare 401/403 carrying no
   *  edge marker). Distinct from `'measured_403'`, which is the USAGE API
   *  rejecting an access token, and from `'not_connected'`, a purely local
   *  observation that no credential is present to try. */
  reauth_evidence?: 'measured_403' | 'measured_refresh_rejected' | 'not_connected'
  /** ⚠ THIS ROW IS AN API-KEY ACCOUNT, and its answer is a SPEND TOTAL, not
   *  a limit. A metered key has no subscription windows to report, so the
   *  panel shows what it has cost instead of bars that could only ever read
   *  0%. Local metering IS the authoritative figure here (user decision
   *  2026-09-12): no provider billing call stands behind it, because an
   *  inference key cannot reach a billing endpoint (D-147). */
  mode?: 'apikey'
  /** the unit `spend` is denominated in — 'USD', the unit the harness
   *  reports. Present with `mode`. */
  currency?: string
  spend?: AccountSpend
  /** an API-key row the operator has switched off: excluded from fallback
   *  routing, still listed and still showing what it has already cost. */
  enabled?: boolean
  limits?: UsageLimit[]
  plan?: string
  /** The subscription tier of the account (e.g. 'Standard', 'Advanced'). */
  tier?: string
  /** Time of the provider observation, not merely when the UI read it. */
  observed_at?: string | null
}

/** GET /api/accounts/usage — every account, primary first then keys in
 *  priority order (user ruling 2026-08-25: the overall usage button shows
 *  them all). */
export interface UsageAllPayload {
  accounts: AccountUsage[]
}

/** GET /api/usage/peek — the same standing read from the server's cache
 *  ALONE, so the header button's near-the-wall glow can poll continuously
 *  without ever costing an upstream request. `available: false` means "do not
 *  glow": no readout yet, no subscription on this host, or one too old to be
 *  a claim about now (the modal still shows those bars, dated). */
export interface UsagePeek {
  available: boolean
  /** Defaults to Claude for the established endpoint. */
  provider?: string
  error?: string
  limits?: UsageLimit[]
  /** seconds since the cached readout was fetched */
  age?: number
}

// GET /api/defaults — _DEFAULTS_BASE merged with the stored overrides
export interface DefaultsPayload {
  max_top_grant: number
  default_top_grant: number
  compact_at: number
  fable_limit_policy: string
  fable_filter_policy: string
  fable_filter_model?: string | null
  auto_resume: boolean
  auto_resume_compact?: boolean
  default_tools?: ToolGrant
  default_visibility?: string
  default_effort?: string
  /** app-wide Luna default for agents without an individual preference */
  prefer_reserve?: boolean
  reaction_wake?: ReactionWakeMode
  [k: string]: unknown         // defaults.json is stored org-doc-shaped
}

// GET /api/orgs/{slug}/orgmd
// `chars` is the file's TRUE length; `read_truncated` says `content` is only
// the first `edit_max` of it — and a truncated read MUST NOT be saved back or
// it rewrites the file short. `prompt_max` is how much of org.md actually
// reaches an agent's system prompt: a file can be saved whole and still be
// DELIVERED short, which is the thing the operator was never told.
export interface OrgMdPayload {
  path: string | null
  content: string
  /** the file's revision: sent back on save, so a save over a newer org.md
   *  (Connect your phone added or removed its note) is refused */
  rev?: string
  chars?: number
  read_truncated?: boolean
  edit_max?: number
  prompt_max?: number
}

// GET /api/app-settings/instructions: the instructions for all orgs
export interface AppInstructionsPayload {
  /** the whole block, the Connect your phone note included: what the editor edits */
  content: string
  /** the whole block's revision: sent back on save */
  rev?: string
  chars?: number
  /** characters agents receive */
  prompt_chars?: number
  read_truncated?: boolean
  edit_max?: number
  prompt_max?: number
}

// GET /api/orgs/{slug}/audiences
export interface AudiencesPayload {
  audiences: AudienceGrant[]
  requests: AudienceRequest[]
}

// ---------------------------------------------------------------- requests
// api.py Op — the ledger op envelope (POST /api/orgs/{slug}/ops)
export interface ProjectPolicySettings {
  peer_mail: boolean
  mail_queue: 'ack' | 'round_robin'
  exclude_sender: boolean
  ack_timeout: boolean
  max_attempts: number
  ack_reminders: number
  turn_end_reminder: boolean
  slots: number
  event_listeners: boolean
}

export interface OpRequest {
  /** App Display choice on ordinary human creation; resolved among live siblings at admission. */
  user_position?: import('./hireposition').NewHirePosition
  /** create_project: policy applied atomically with creation. */
  settings?: Partial<ProjectPolicySettings>
  /** set_theme: a project's theme colour / icon; null clears either */
  theme_color?: string | null
  theme_icon?: string | null
  /** an uploaded icon's SHA-256 (its cache key); drawn instead of theme_icon */
  theme_icon_custom?: string | null
  peer_mail?: boolean
  op: string
  /** Batch halt/unhalt: validated together before parallel actor control. */
  nodes?: string[]
  actor?: string
  node?: string | null
  parent?: string | null
  tier?: string | null
  /** multi-account: the account chosen WITH a cross-provider switch_model
   *  (required when the node is bound; validated at the door) */
  account?: string | null
  /** the harness op: a seat's own harness (null: it follows its key or server) */
  harness?: string | null
  /** the antigravity_transport op: per-seat transport override ('stream-json' | 'acp' | null to inherit) */
  transport?: string | null
  grant?: number | null
  name?: string | null
  charter?: string | null
  add_dirs?: unknown[] | null  // [{path, mode}] or bare paths (api.py: list)
  tools?: Partial<ToolGrant> | null
  org_visibility?: string | null
  effort?: string | null
  /** hire — item 12: a luna's pool order, applied WITH the hire (omitted =
   *  reserve first, the default) */
  prefer_reserve?: boolean | null
  /** hire — FR-25 insert superior: the anchor node; the server splices the
   *  fresh hire in as its superior atomically (same save as the hire) */
  above?: string | null
  /** hire — the first message, delivered in the same transaction (Quick chat) */
  kickoff?: string | null
  kickoff_kind?: string | null
  delta?: number | null
  new_parent?: string | null
  dir?: string | null
  /** cheap_compact — refuse (409) instead of acting when the target is
   *  mid-turn. Sent by the bulk actions only (canvas/bulkcompact.tsx); the
   *  single action keeps its existing behaviour. */
  if_idle?: boolean
  /** create_project — what the project is (its charter, shown on its card);
   *  `parent` or `above` places it (docs/rust-engine/PROJECT-NODES.md) */
  description?: string | null
  /** set_slots — a project's slot count, 0 (none) to 9,999,999 */
  capacity?: number
  /** set_event_listeners — a project's event-listeners setting, on or off */
  enabled?: boolean
  /** dead_letters (id reads one; include_dropped), dead_letter_retry/_drop (id; drop needs reason) */
  id?: string
  reason?: string
  include_dropped?: boolean
  /** slot_release — the lease; `force` for the user's force release */
  lease?: string
  /** slot_history, mail_queue_history, listener_history — opaque keyset
   *  cursor for the next older page. */
  history_before?: string
  /** mail_take_back — the held job's id in the project's mailbox */
  mail?: string
  force?: boolean
  /** slot_unqueue — the agent removed from the line */
  agent?: string
  /** user_slot_hold — how many concurrency slots to hold (1 to the project's count) */
  slots?: number
  /** user_slot_cancel, user_registration_remove — the user's own dog (its id, without the "user/") */
  dog?: string
  /** user_listener_register — a one-shot (the next event only) */
  once?: boolean
  /** user_watch_register — the armed event listeners that fire the watch */
  count?: number
  /** user_queue_join — jobs held at once (1 to 20) */
  batch?: number
  /** user_job_ack — the job's mail in the user's inbox; `reply` the id of the reply mail they sent */
  copy?: string
  reply?: string
}

// api.py Scope (POST .../nodes/{nid}/scope)
export interface ScopeRequest {
  /** for each field this save changes, the value its edit started from (saveconflict.tsx) */
  expect?: Record<string, unknown>
  fast_mode?: boolean
  peer_mail?: boolean
  add_dirs?: DirGrant[] | null
  tools?: Partial<ToolGrant> | null
  /** tools turned on although the superior lacks them: the superiors get them too */
  raise_tools?: RaiseTools
  org_visibility?: string | null
  permission_mode?: string | null
  charter?: string | null
  team_charter?: string | null
  effort?: string | null
  model_version?: string | null
  /** item 12: reserve-first (true) or plan-first (false); omitted = unchanged */
  prefer_reserve?: boolean | null
  /** clear the individual value so this node follows the app-wide default */
  clear_prefer_reserve?: boolean
  account_fallback?: boolean | null
  clear_account_fallback?: boolean
  /** per-node cache-protection override; {} clears back to org inherit */
  auto_cheap_compact?: { enabled?: boolean; occ?: number } | null
}

// api.py Settings — shared by /api/defaults and /api/orgs/{slug}/settings
export interface SettingsRequest {
  /** for each setting this save changes, the value its edit started from (saveconflict.tsx) */
  expect?: Record<string, unknown>
  /** the org's DISPLAY name (Org settings > Basic > Name); the slug never changes */
  org_name?: string
  default_fast_mode?: Record<string,boolean>
  account_fallback_default?: boolean | null
  /** the account lanes this org may not use (Org settings › Accounts) */
  disabled_accounts?: string[] | null
  org_dirs?: DirGrant[] | null
  max_top_grant?: number | null
  default_top_grant?: number | null
  compact_at?: number | null   // percent, 50..95
  clear_fable_lock?: boolean
  fable_limit_policy?: string | null
  fable_filter_policy?: string | null
  fable_filter_model?: string | null
  default_tools?: Partial<ToolGrant> | null
  default_visibility?: string | null
  default_account?: string | null
  /** D-101 — the mode NEW hires are born with */
  permission_mode?: string | null
  default_effort?: string | null
  /** app-wide Luna default; not copied into individual org settings */
  prefer_reserve?: boolean | null
  auto_resume?: boolean | null
  /** cheap-compact a limit-frozen node right before its AUTO resume wakes it */
  auto_resume_compact?: boolean | null
  /** known-cold pre-turn compaction (org level; disabled by default) */
  auto_cheap_compact?: { enabled?: boolean; occ?: number } | null
  /** organization-level external inbox holder policy */
  org_inbox_enabled?: boolean | null
  org_inbox_mode?: 'org' | 'normal' | 'dnd' | 'closed' | null
  org_inbox_multi_holder?: boolean | null
  reaction_wake?: ReactionWakeMode | null
  // F-06
  net_hub_address?: string | null      // global defaults only
  net_autoconnect?: boolean | null     // per-org: keep/join the local hub
  net_hubs?: { id?: string; address: string; enabled?: boolean }[] | null
  headless?: boolean | null            // §9.6 (server enforces the couplings)
}

// F-06: GET /api/orgs/{slug}/net — loopback-admin reveal (the ONE place the
// secret is returned)
export interface OrgNetReveal {
  identity: { secret: string; fingerprint: string; slug: string;
              minted_at: string } | null
  hubs: { id: string; address: string; enabled: boolean;
          name?: string | null }[]
  autoconnect: boolean
}

// api.py HireDefaults (POST /api/orgs/{slug}/defaults)
export interface HireDefaultsRequest {
  /** for each default this save changes, the value its edit started from (saveconflict.tsx) */
  expect?: Record<string, unknown>
  default_tools?: Partial<ToolGrant> | null
  default_visibility?: string | null
  default_effort?: string | null
  default_account?: string | null
}

// api.py Reorder (POST .../nodes/{nid}/reorder)
export interface ReorderRequest {
  before?: string | null
  after?: string | null
}

// ---------------------------------------------------------------- responses
// Ledger op results are op-specific dicts (hire → {node, ...}, dissolve →
// {freed, nodes}, …) — only `warnings` is a cross-op convention
export interface OpResult {
  history_entry?: import('./historyapi').HistoryEntryRef
  duplicate?: boolean
  warnings?: string[]
  effort_adjusted?: { from: string; to: string }
  limit_warning?: import('./canvas/staffingoptions').LimitWarning | null
  /** Facts about a save that SUCCEEDED, carrying no action — the other half of
   *  the report from `warnings`, and NOT a thing to pop at the user. Today it
   *  carries the long-charter note (ledger.note_charter_length). Only emitted
   *  when non-empty. `modals.tsx savePopups` is the choke point that reads
   *  `warnings` and deliberately not this: see the ruling on CHARTER_LONG. */
  advisories?: string[]
  /** D-106: agents whose permissions this grant raised on its way down the
   *  chain (ledger.set_scope). The ledger is the authority — the panel's
   *  pre-save preview is a courtesy, this is what actually happened. */
  cascaded?: string[]
  [k: string]: unknown
}

// POST .../settings
export interface SettingsResult {
  dirs: DirGrant[]
  warnings: string[]
}

// POST .../nodes/{nid}/message — several branches (api.py node_message):
// mail accept, /compact start, immediate command, or send_message's result
export interface SendMessageResult extends Partial<TypedReplyReceipt> {
  dnd_held?: boolean
  accepted?: boolean
  /** a mail to a project: the project's audience to the user, granted after
   *  delivery (api.ts AudienceGrantResult; null when none applied) */
  audience_grant?: { granted: boolean; error?: string } | null
  deferred?: boolean | string
  queued?: number
  frozen?: boolean
  halted?: boolean
  halting?: boolean
  compacting?: boolean
  command?: boolean
  immediate?: boolean
  /** delivered mid-task via the steering hook (supervisor.py:1643) */
  steering?: boolean
  /** supervisor.delivery_note — one sentence saying what actually happened to
   *  this send. For an unavailable target (halted, retired) it says the mail
   *  is durably queued and which single event would produce a reader; a
   *  target that is no node at all never reaches here (post_mail refuses). */
  delivery?: string
  /** the recipient's lifecycle state when the mail was stored: 'live' |
   *  'archived'. What makes a deferral explainable without re-reading it. */
  recipient_state?: string
  warnings?: string[]
  /** passive notice (user ticket: notice-send toggle) — true only when the send actually landed as a notice */
  notice?: boolean
  [k: string]: unknown
}

// -------------------------------------------------------------- work docket
// LOCKED wire contract v3 (luna-reserve, backend owner — mail 1f11803a2ea0,
// doc luna-reserve/evidence/docket-wire-contract-v3.md). Field names/shapes
// below mirror that document verbatim; do not rename without telling them.

/** Who did something to a work item: a node at a generation. The user is the
 *  literal string "user" wherever an actor is accepted.
 *
 *  The last two fields are WRITTEN only onto a HOLDER reference — `owner` and
 *  `reviewer`, the two that say who has the item NOW and so have to keep
 *  resolving to a live agent (backend `ledger._work_holder`). The authored
 *  actor fields — `created_by`, `last_updater`, the `by` of a `WorkItem`
 *  history row (typed `unknown[]` here) and a delivery stage's `claimed_by` —
 *  name who acted THEN and never carry either.
 *
 *  A history row's `from`/`to` are the exception: an assign or reviewer row
 *  records the holder references themselves, so those slots are SNAPSHOTS of
 *  this shape and may carry `born`, and `from` may carry `deleted` when that
 *  holder had already been invalidated before the handover. They are history,
 *  not live pointers — never resolve one against the current agent list.
 *
 *  Both fields are also absent on every reference written before 2026-09-12,
 *  so treat absence as "not known", never as false.
 *
 *  Nothing in the UI needs to read either one: `owner_current` and
 *  `owner_state` on the item already carry the conclusion the backend draws
 *  from them. They are declared because this file mirrors what the writers
 *  write. */
export interface WorkActor {
  node: string
  generation: number
  /** the holder's own mint id (`NodeDoc.seat_id`) — one uuid per agent, fixed
   *  at hire, which is what makes the reference name an AGENT rather than a
   *  name a later hire could be given. */
  born?: string
  /** set by a node `delete` on the holder references it strands: the agent
   *  this named is gone, so whoever wears the name now never held the item.
   *  Present only when true. */
  deleted?: boolean
}

/** One asker's OPEN question(s) attached to this item — the item's own view
 *  of the same data `tree.asks`/`node.ask` carries (one entry per asker,
 *  open only; closed asks drop out automatically). Render the "who is
 *  asking" list and `effective_attention` from THIS; answer by finding the
 *  matching real AskInfo in `tree.asks` by `ask_id` and rendering the
 *  existing AskCard — never a second answering channel. */
export interface WorkItemQuestion {
  ask_id: string
  node: string
  rev: number
  at: string
  tabs: {
    index: number
    question: string
    header?: string
    options?: { label: string; description?: string }[]
    multi?: boolean
  }[]
}

/** An agent-set manual attention flag plus its required reason. `set_rev`
 *  bumps every time this is (re)set — a dismiss must echo it, so a delayed
 *  click can't clear a newer reason it never actually saw. */
export interface WorkManualAttention {
  reason: string
  at: string
  by: WorkActor
  set_rev: number
}

/** One recorded user dismissal of a manual attention flag (kept, newest
 *  last) — history, not live state; `manual_attention` is null after one. */
export interface WorkDismissal {
  at: string
  by: 'user' | '@user'
  set_rev: number
  reason: string
}

/** A durable unit of work in the org document. Only the fields the docket UI
 *  actually renders or mutates are typed strictly; delivery/evidence/
 *  acceptance/dependencies/history ride along unread (spec: "preserve useful
 *  backend delivery/evidence metadata without adding crowded UI"). */
/** one file attached TO a work item — `name` is the stored, de-duplicated
 *  filename (what you see listed is exactly what is stored) */
export interface WorkItemAttachment {
  id: string
  at: string
  by: WorkActor | string
  name: string
  bytes: number
  /** storage-internal relative path; the UI addresses bytes by `id` */
  path?: string
}

/** W08 — HOW a check reached its conclusion. The distinction is a reviewer's,
 *  not a formality: an approval reading "tests pass" when the reviewer read
 *  somebody else's log overstates its own scope. */
export type WorkExecution = 'independent' | 'owner_report' | 'source_inspection'

/** W09 — explicit acceptance evidence state. `met` and an explicit successful
 * `known_negative` satisfy a condition; the other classes remain visible
 * qualifications. */
export type WorkAcceptanceClass =
  'met' | 'not_exercised' | 'environment_limited' | 'known_negative'

export interface WorkAcceptanceCheck {
  at: string
  by: WorkActor | string
  evidence_ref?: string
  note?: string
  classification?: WorkAcceptanceClass
  artifact?: string
  runner?: string
  execution?: WorkExecution
  execution_means?: string
  result?: WorkResult
  classification_means?: string
  gate?: string
  blocked_count?: number
  composition?: string
}

/** W08 — WHAT CAME BACK. Five values, because collapsing any two of them is
 *  how a suite reports green while a negative control never fired.
 *  `expected_negative` is a PASS (it failed as designed); `crashed` reached no
 *  verdict at all; `not_executed` never ran and must never read as a pass. */
export type WorkResult =
  'passed' | 'expected_negative' | 'failed' | 'crashed' | 'not_executed'

/** W08 — the state of the tree a receipt was measured in. `unresolved` is a
 *  tree mid-rebase (or one git could not read): it is neither the recorded
 *  commit nor a clean edit of it, so any number taken from it describes a
 *  mixture of two commits. */
export interface WorkTreeState {
  checkout: string
  commit: string | null
  base: string | null
  state: 'clean' | 'dirty' | 'unresolved'
  dirty_paths: string[]
  dirty_count: number
  /** '' or the git operation half-applied there (rebase, merge, cherry-pick…) */
  in_progress: string
  fingerprint: string
  observed_at: string
  detail: string
}

/** W08 — one immutable record of an observation. Never refreshed: the read
 *  path compares it against the tree NOW and discloses the difference, which
 *  is what keeps a passing log from before an edit from reading as evidence
 *  for after it. */
export interface WorkReceipt {
  schema: string
  candidate: string
  base: string | null
  tree: WorkTreeState
  execution: WorkExecution
  result: WorkResult
  green: boolean
  command: string[]
  runner: Record<string, unknown>
  logs: { text: string; encoding: string; had_bom: boolean
    replacements: number; bytes: number; sha256: string; path?: string
    unreadable?: string }[]
  replay: { candidate: string; checkout_flag: string; portable: boolean
    steps: string[]; detail: string }
  note: string
  observed_at: string
  fingerprint: string
  /** present on a `rangediff` receipt: all four endpoints of the comparison,
   *  because "the rebase was clean" is unfalsifiable without them */
  range_diff?: { old_base: string; old_tip: string; new_base: string
    new_tip: string; identical: boolean | null; detail: string
    output: string; observed_at: string }
}

/** W08 — an immutable evidence file on the item. The bytes are addressed by
 *  record id and their sha256 is recorded, so a download can be checked
 *  against what was registered. `named` scope is readable only by the
 *  recorder, its explicit grantees and the user. */
export interface WorkItemArtifact {
  id: string
  seq: number
  at: string
  by: WorkActor | string
  name: string
  bytes: number
  sha256: string
  scope: 'item' | 'named'
  note?: string
  visible: true
  /** agents holding a live (unrevoked) grant — server-derived */
  grants_live: string[]
  grants?: { at: string; by: WorkActor | string; to: string
    revoked_at: string | null; note?: string }[]
  path?: string
}

/** W08 — a defect with a citable id and an append-only record of what was
 *  decided about it, so a later review round can read the ruling instead of
 *  re-arguing ground an earlier round settled. */
export interface WorkFinding {
  id: string
  seq: number
  at: string
  by: WorkActor | string
  title: string
  detail?: string
  severity?: string
  evidence_ref?: string
  disposition: 'open' | 'fixed' | 'rejected' | 'deferred' | 'duplicate'
  /** every decision in order — earlier ones are never overwritten */
  decisions: { at: string; by: WorkActor | string; disposition: string
    note?: string }[]
}

/** IS THE DESCRIPTION THE WHOLE STORY? (ledger `_work_objective_notice`)
 *
 *  The docket's standing rule is that `objective` is the item's authoritative
 *  standalone scope. An item at the old scope-record cap broke that rule in
 *  SILENCE: every description change and every ruling was refused, so the
 *  description stopped containing anything decided afterwards — and it still
 *  rendered as an ordinary, complete description. A refusal at the moment of
 *  writing helps nobody here, because the reader who is misled never attempts
 *  a write; they just read.
 *
 *  So this is served beside `objective` and rendered beside it. Null — the
 *  normal case, and what gives the other two meaning — is "the description IS
 *  the complete scope, and the whole record is in front of you".
 *
 *  Optional on the wire: an older backend does not send it. */
export interface WorkObjectiveNotice {
  /** `incomplete` = content was LOST: this item stood at the cap under a
   *  build that refused scope writes, so what was ruled then was never
   *  recorded on it and no later write recovers it.
   *  `rolled_over` = nothing was lost: the description is current and
   *  authoritative, and part of the record of how it got there moved to the
   *  uncapped `scope_archive`. The two are NOT interchangeable — one is a
   *  warning about the specification, the other is a pointer to history. */
  kind: 'incomplete' | 'rolled_over'
  /** one sentence, already written for a reader of the description */
  headline: string
  /** what was lost or where the rest is, in prose */
  detail: string
  /** when the freeze was recorded; null while the item is still in it, and
   *  null on `rolled_over` */
  at: string | null
  /** rows in the live window, and rows moved out of it */
  rows: number
  archived: number
}

/** THE POST-COMPLETION ADDENDUM (ledger `work_addendum`).
 *
 *  A ticket completed at approval lands afterwards, so the two lists the user
 *  reads froze one step before the truth. Correcting them used to mean
 *  reopening the item, which clears its acceptance record — a false record, or
 *  a damaged one. An addendum corrects the lists and leaves the outcome alone;
 *  this is the stamp that says it happened, so the corrected summary is never
 *  mistaken for the one that was accepted. */
export interface WorkPostCompletion {
  /** how many addenda this item has had; always ≥ 1 when the field is present */
  count: number
  /** the latest one */
  at: string
  by: WorkActor | 'user'
  /** the status the item was — and still is — when it was amended */
  status: string
  /** why the finished summary changed. Required by the backend, never empty. */
  note: string
  /** the completion this came after, so the ordering reads without history */
  accepted_at?: string | null
  first_at?: string
}

export interface WorkItem {
  /** THE ONLY IDENTIFIER (user 2026-09-05: "uniquely and solely identifiable
   *  by their readable slugs, no more ids of any sort"). Derived from the
   *  title, unique across active+archive, fixed at creation — it does NOT
   *  follow a later title edit, so a name already written down keeps working.
   *  Every reference uses it: React keys, selection, `dependencies`,
   *  `superseded_by`, and the routes. The retired opaque `w########` key is
   *  gone from the wire; a document still holding one is converted by
   *  POST /api/orgs/{slug}/migrate-work-identity, and until it is, the list
   *  and item routes answer 409 rather than serve two kinds of name. */
  slug: string
  rev: number
  kind: 'code' | 'non-code'
  title: string
  objective: string
  /** whether the description above can be trusted as the complete scope, and
   *  what to read if it cannot. Rendered INSIDE the DESCRIPTION section, above
   *  the body — a warning anywhere else is a warning the reader of the
   *  description does not meet. */
  objective_notice?: WorkObjectiveNotice | null
  /** backlogged | open | in_progress | blocked | review | approved |
   *  deploy_ready | done | superseded | dropped. `backlogged` = not yet approached or
   *  approved: served in its own group behind its own toggle and never
   *  counted as active. `blocked` = cannot move until an answer or event
   *  outside the item happens: it counts as active, stays on the desk, and
   *  is never nudged by the idle reminder (user 2026-09-07). There is no
   *  `waiting` state any more (user 2026-09-07): a row recorded as waiting is
   *  SERVED as blocked, with `legacy_status` saying so. `approved` = a
   *  reviewer approved an exact commit (`candidate_verdict.candidate` holds
   *  the sha) and it is NOT LANDED: active, still owned by the implementer,
   *  and the outstanding action is the push. It is the only status no agent
   *  can assert — a reviewer's `approve_stage` verdict is the sole way in —
   *  and it exists because `approve` used to complete the item outright,
   *  which made the docket read Done for code `git` said was not in the
   *  product. `deploy_ready`
   *  (2026-09-08) = implementation is complete and awaiting deployment or
   *  publication — not blocked (nothing outside the item is stuck) and not
   *  done (not live yet): it counts as active and IS nudged, unlike blocked.
   *  `dropped` = the terminal NON-SUCCESS outcome (cancelled, or failed
   *  unrecoverably): it is closed, it archives AT ONCE (user 2026-09-07),
   *  and it is never Done. */
  status: string
  /** the word a row was STORED under when `status` is a read-time mapping of
   *  a removed state (today only "waiting" → blocked); null/absent otherwise.
   *  Optional on the wire: an older backend does not send it. */
  legacy_status?: string | null
  /** the state's own information, required on ENTRY to that state and cleared
   *  on the way out, so at most one of them is ever set. For a legacy waiting
   *  row `blocked_reason` is served from the recorded waiting reason.
   *  `waiting_reason` and `dropped_reason` are optional on the wire because
   *  an older backend does not send them. */
  blocked_reason: string | null
  waiting_reason?: string | null
  dropped_reason?: string | null
  /** DERIVED on every read: (physically archived OR done/waiting && docket_at
   *  older than 3600s, strictly, OR dropped — at once) AND NOT
   *  effective_attention (Astra correction
   *  2026-09-05) — an item with a pending question or manual flag is NEVER
   *  in the archived group, even one that would otherwise qualify, so the
   *  UI needs no special "attention item hidden behind Show archived" case:
   *  trust this field directly for active/archived grouping and styling.
   *  `archived_at` may still be non-null on such a row from an earlier
   *  archival; ignore it whenever `archived` reads false. */
  archived: boolean
  archived_at: string | null
  owner: WorkActor | null
  owner_current: boolean
  owner_state: 'live' | 'retired' | 'missing' | 'generation moved' | null
  /** Derived release/action recipient. This never changes implementation
   * ownership or the destination of user replies. */
  next_action?: { node: string; role: 'owner' | 'deployer' | 'reviewer' |
    'unassigned_review' | 'stale_reviewer' } | null
  /** the agent named to CHECK this work while it sits at `review` — read,
   *  evidence and the one review decision, never ownership. Null on every item
   *  that has not entered review since the field shipped; nothing back-fills
   *  it, because a reviewer nobody chose is not a reviewer. */
  reviewer: WorkActor | null
  participants: string[]
  /** Server-derived destinations; tree roots omit some archived predecessors. */
  reply_recipients?: { node: string; role: 'owner' | 'participant' | 'attention_raiser';
    state: 'live' | 'retired' | 'missing' }[]
  created_by: WorkActor | 'user' | '@user'
  at: string
  updated_at: string
  /** nonblank entries only; both this and working_on_next empty is a
   *  server-rejected status update. Arrays of individual items, never a
   *  markdown string to be parsed. */
  done_so_far: string[]
  working_on_next: string[]
  /** WAS THIS FINISHED ITEM'S SUMMARY CORRECTED AFTER IT WAS FINISHED?
   *  (ledger `work_addendum`.) Null on every ordinary item — the two lists
   *  above are the ones its completion left. Present when a landing, or any
   *  other fact that arrived after the outcome, was recorded onto a closed
   *  item: the status, the acceptance record, the checks and the evidence are
   *  untouched by that path, and this is the only thing that changed besides
   *  the lists. Rendered beside them, because it is a statement about them.
   *  Optional on the wire: an older backend does not send it. */
  post_completion?: WorkPostCompletion | null
  /** time of the LATEST DOCKET UPDATE — the row's age and the archive rule
   *  both read THIS, not `updated_at` (any mutation moves that). Null
   *  before the item's first status update. */
  docket_at: string | null
  /** when the STATUS VALUE last changed — the third clock, and the only one
   *  that answers "what has actually moved?". A progress note, a retitle or
   *  an attention flag advances the other two without a state changing.
   *  Served for every item: the server derives it for items written before
   *  the field existed, from retained history, falling back to creation.
   *  Optional only because an older BACKEND may not send it at all. */
  status_at?: string | null
  /** Author of the latest status update; replies use owner/participants. */
  last_updater: WorkActor | null
  manual_attention: WorkManualAttention | null
  dismissals: WorkDismissal[]
  questions: WorkItemQuestion[]
  /** manual_attention != null OR questions.length > 0 */
  effective_attention: boolean
  attention_sources: ('manual' | 'question')[]
  /** ⚠ `checked` AND `check_history` TOGETHER ARE THE RECORD (W10). The
   *  newest observation is byte-identical to `checked`, so the backend serves
   *  it once — `check_history` holds the EARLIER rows, `check_history_count`
   *  counts every observation including the current one, and
   *  `check_history_newest_same_as` names the field that kept it. Use the
   *  count, never `check_history.length`, to say how many checks there were. */
  acceptance: { text: string; checked: null | WorkAcceptanceCheck
    check_history?: WorkAcceptanceCheck[]
    check_history_count?: number
    check_history_newest_same_as?: string }[]
  /** ⚠ AN UNREADABLE DEPENDENCY IS ANONYMOUS. It used to arrive as
   *  `{id, visible:false}` — safe, because an opaque id carried no title.
   *  The name is DERIVED from the title, so it is withheld entirely from a
   *  viewer who may not read the item: they learn a dependency exists and
   *  nothing else. `superseded_by` is null for the same reason. */
  dependencies: ({ slug: string; visible: true; title: string; status: string }
    | { visible: false })[]
  /** SUB-ITEMS: the parent's name, or null at the top level. Null is also
   *  what a viewer who may not READ the parent sees — `parent_visible` is the
   *  difference, and it is false in that case rather than null, so the row can
   *  say a parent exists without naming it. A child is an independent item:
   *  its own owner, status and authority. */
  parent: string | null
  parent_visible?: boolean | null
  evidence: { at: string; by: string; kind: string; ref?: string; note?: string
    /** W08: HOW this row was reached. Absent on every row written before the
     *  field existed and on every row whose author did not say — and absent
     *  means UNSTATED, never "independently executed". */
    execution?: WorkExecution
    execution_means?: string
    /** W08: provenance captured BY THE BACKEND (never by the caller). Present
     *  only on rows recorded through the `receipt`/`rangediff` actions. */
    receipt?: WorkReceipt }[]
  /** W08 artifacts: immutable evidence files. A `named` artifact the viewer
   *  holds no grant on arrives as `{visible: false}` — the row stays (so the
   *  absence of evidence is never implied) and the filename is withheld (a
   *  filename says what was measured). */
  artifacts?: (WorkItemArtifact | { visible: false; scope: string })[]
  findings?: WorkFinding[]
  findings_summary?: { total: number; by_disposition: Record<string, number>
    open: string[] }
  /** files/images attached TO the item itself (user feature 2026-09-10) —
   *  distinct from reply attachments, which are mail. The bytes are served
   *  by GET /work-items/{wid}/attachments/{id}. Optional on the wire: an
   *  older backend does not send the field. */
  attachments?: WorkItemAttachment[]
  delivery: Record<string, unknown> | null
  accepted: { at: string; by: string; note?: string } | null
  /** Nonterminal exact-candidate review, distinct from accepted completion. */
  candidate_verdict?: {
    candidate: string
    decision: 'approve' | 'changes'
    evidence: { kind: string; ref: string; note?: string }[]
    note?: string | null
    next_actor: WorkActor | 'user'
    by: WorkActor | 'user'
    at: string
  } | null
  candidate_verdicts?: unknown[]
  /** Packet supplied atomically with the review transition. */
  review_packet?: {
    candidate?: string | null
    evidence: { kind: string; ref: string; note?: string }[]
    note?: string | null
    next_actor?: WorkActor | 'user'
    by?: WorkActor | 'user'
    at?: string
  } | null
  review_packets?: unknown[]
  superseded_by: string | null
  superseded_by_visible?: boolean | null
  history: unknown[]
  [k: string]: unknown
}

// GET /api/orgs/{slug}/work-items[?archived=1][&backlogged=1]
export interface WorkItemsPayload {
  /** Exact actionable owner count on a paged agent docket. */
  assigned_count?: number
  format?: string
  /** Desktop list transport: heavy authored records are fetched on open. */
  revision?: string
  references?: Pick<WorkItem, 'slug' | 'title' | 'parent' | 'archived' | 'status' | 'rev' | 'view_revision'>[]
  /** Manual flags across every group, including a closed backlog toggle. */
  attention?: WorkItem[]
  items: WorkItem[]
  /** present only when asked for; each is APPENDED below `items`, never
   *  merged into it — revealing a group must not re-sort the main list */
  archived?: WorkItem[]
  backlogged?: WorkItem[]
  /** `active` excludes backlogged AND closed items; `attention` does not, so
   *  a flagged backlog row still lights the badge (and the backend keeps such
   *  a row in `items`, so the badge always opens onto a visible row) */
  counts: {
    attention: number; active: number; archived: number; backlogged: number
  }
  now: string
}

// GET /api/orgs/{slug}/work-items/{id}
export interface WorkItemPayload { item: WorkItem }

// POST /api/orgs/{slug}/work-items/{id}/dismiss-attention — 409 (thrown by
// req()) on a null flag or a stale set_rev; success returns the updated item
export interface DismissAttentionResult { item: WorkItem }

// POST /api/orgs/{slug}/work-items/{id}/reply — failures are explicit HTTP
// errors (422 nothing to reply to, 404 recipient gone), never a reroute;
// req() throws those as Error(detail)
export interface WorkItemReplyResult extends Partial<TypedReplyReceipt> {
  accepted: true
  role?: 'owner' | 'participant' | 'attention_raiser'
  to: string
  /** the recipient is archived — mail waits for rehire; say so in the UI */
  deferred: boolean
  delivery?: unknown
  /** allow-attachments-in-contextual-reply-composers: D-171 — a caller-
   *  supplied attachment path that never resolved to a real staged file,
   *  same rule as SendMessageResult.warnings. */
  warnings?: string[]
  /** notice-toggle parity: true only when the reply ACTUALLY landed as a
   *  passive notice, never when the request merely asked for one — the same
   *  rule SendMessageResult.notice carries. */
  notice?: boolean
}

export interface UploadResult {
  path: string
  bytes: number
}

/** One account lane an org could be given, and whether it may use it
 *  (`GET /api/orgs/{slug}/accounts-allowed`). `id` is the usage board's
 *  name: a registry id, `<provider>/primary`, `openrouter`, `langserver:<id>`. */
export interface OrgAccountLane {
  id: string
  provider: string
  label: string
  allowed: boolean
  /** App-wide availability; distinct from this org's saved access preference.
   * Older engines omit it. An org cannot enable an app-disabled lane. */
  enabled?: boolean
  disabled_reason?: string | null
}
