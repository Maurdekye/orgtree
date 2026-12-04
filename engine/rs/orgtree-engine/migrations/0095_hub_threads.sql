-- 4.9.0: hub threads (Mail hub 2.7.0 feature `threads`; docket
-- implement-threads-mail-hub-2-7-0-hubchat-1-6-0-o, user 2026-12-03 15:57Z,
-- plan approved 19:41Z m3bdf028e3871 with Amendments 1 and 2). A thread is a
-- named side conversation between this org and one hub contact; mail that
-- names none is the main conversation. docs/rust-engine/hub-threads.md.
--
-- hub_threads: what each hub says of the threads this org has there (thread
-- news). peer is '@net:<address>' as in org_inbox.peer; hub_ref is the hub's
-- id of the thread (a name used again later is another thread); peer_* is
-- what the other side reports for it there (NULL: nothing); stale marks a
-- row from before that hub's thread news started over, until the hub names
-- it again.
CREATE TABLE ot.hub_threads (
  id              bigserial PRIMARY KEY,
  org_id          bigint NOT NULL REFERENCES ot.orgs (id) ON DELETE CASCADE,
  hub             text NOT NULL,
  peer            text NOT NULL,
  name            text NOT NULL,
  hub_ref         text NOT NULL,
  open            boolean NOT NULL,
  rev             bigint NOT NULL DEFAULT 0,
  created_by      text,
  created_at      timestamptz,
  state_by        text,
  state_at        timestamptz,
  peer_listening  boolean,
  peer_active_now boolean,
  stale           boolean NOT NULL DEFAULT false,
  UNIQUE (org_id, hub, peer, name)
);
CREATE INDEX hub_threads_by_peer ON ot.hub_threads (org_id, peer, name);

-- hub_thread_links: who handles a thread inside the org. role 'primary' is
-- the binder, an agent or a project, at most one live row per thread; 'weak'
-- is an agent that may write in the thread and gets the replies to its own
-- messages there. Keyed by the node's id, so a rename or a move keeps the
-- link, and by (peer, name), so it covers the thread on every hub that holds
-- it. pending: create-and-bind is noted and the hub has not made the thread
-- yet; create_op is the operation id that create goes to the hub under and
-- create_hub the hub it was sent to (NULL: nothing was sent yet), so an
-- unclear answer is settled by asking that hub about that operation;
-- create_by is the agent that asked for it (NULL: the user), by id, so a
-- rename between the create and its settling changes nothing. A link ends
-- (ended_at, ended_why) and is never reused.
CREATE TABLE ot.hub_thread_links (
  id          bigserial PRIMARY KEY,
  org_id      bigint NOT NULL REFERENCES ot.orgs (id) ON DELETE CASCADE,
  peer        text NOT NULL,
  name        text NOT NULL,
  node_id     bigint NOT NULL REFERENCES ot.agents (id) ON DELETE CASCADE,
  role        text NOT NULL CHECK (role IN ('primary', 'weak')),
  granted_by  text NOT NULL,
  granted_at  timestamptz NOT NULL DEFAULT now(),
  pending     boolean NOT NULL DEFAULT false,
  create_op   text,
  create_hub  text,
  create_by   bigint,
  ended_at    timestamptz,
  ended_why   text
);
CREATE UNIQUE INDEX hub_thread_links_binder ON ot.hub_thread_links (org_id, peer, name) WHERE role = 'primary' AND ended_at IS NULL;
CREATE UNIQUE INDEX hub_thread_links_node ON ot.hub_thread_links (org_id, peer, name, node_id) WHERE ended_at IS NULL;
CREATE INDEX hub_thread_links_by_node ON ot.hub_thread_links (node_id) WHERE ended_at IS NULL;

-- hub_thread_requests: an agent asks for a thread, as binder or weak link
-- (the grantee may be a project, asked for by its manager). decider_id is
-- the agent that decides (NULL: the user). Settled by a matching grant
-- ('granted') or a refusal ('denied'); one open request per key.
CREATE TABLE ot.hub_thread_requests (
  id            bigserial PRIMARY KEY,
  org_id        bigint NOT NULL REFERENCES ot.orgs (id) ON DELETE CASCADE,
  peer          text NOT NULL,
  name          text NOT NULL,
  grantee_id    bigint NOT NULL REFERENCES ot.agents (id) ON DELETE CASCADE,
  role          text NOT NULL CHECK (role IN ('primary', 'weak')),
  requested_by  bigint NOT NULL REFERENCES ot.agents (id) ON DELETE CASCADE,
  reason        text NOT NULL DEFAULT '',
  decider_id    bigint REFERENCES ot.agents (id) ON DELETE SET NULL,
  requested_at  timestamptz NOT NULL DEFAULT now(),
  settled_at    timestamptz,
  outcome       text CHECK (outcome IN ('granted', 'denied')),
  settled_by    text
);
CREATE UNIQUE INDEX hub_thread_requests_open ON ot.hub_thread_requests (org_id, peer, name, grantee_id, role) WHERE settled_at IS NULL;

-- hub_thread_presets: what a template brought. A thread's name and the nodes
-- it links, never a contact. binder_id NULL with binder_missing: its binder
-- was left out of the template. Inert until applied to a contact.
CREATE TABLE ot.hub_thread_presets (
  id             bigserial PRIMARY KEY,
  org_id         bigint NOT NULL REFERENCES ot.orgs (id) ON DELETE CASCADE,
  name           text NOT NULL,
  binder_id      bigint REFERENCES ot.agents (id) ON DELETE SET NULL,
  binder_missing boolean NOT NULL DEFAULT false,
  weak_ids       bigint[] NOT NULL DEFAULT '{}',
  created_at     timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX hub_thread_presets_by_org ON ot.hub_thread_presets (org_id, name);

-- The thread a received or sent org-mailbox row is in (NULL: the main
-- conversation); the weak thread link a sent row went out over; a received
-- row held while its thread's create-and-bind is pending; for a sent row,
-- thread_refs is the thread it was written for: {"<hub>": "<the hub's id of
-- the thread>"} for every hub that held it when the row was queued. It is
-- sent only to one of those, as that thread.
ALTER TABLE ot.org_inbox ADD COLUMN hub_thread text;
ALTER TABLE ot.org_inbox ADD COLUMN thread_refs jsonb;
ALTER TABLE ot.org_inbox ADD COLUMN via_thread_weak bigint;
ALTER TABLE ot.org_inbox ADD COLUMN thread_held boolean NOT NULL DEFAULT false;
CREATE INDEX org_inbox_hub_thread ON ot.org_inbox (org_id, peer, hub_thread) WHERE hub_thread IS NOT NULL;
CREATE INDEX org_inbox_thread_held ON ot.org_inbox (org_id) WHERE thread_held;

-- A worker's copy of a project job made of outside mail, by the turn it was
-- delivered in: "is this worker handling the org mailbox's mail, or a
-- thread's, in its running turn" is read from here, never from a window of
-- its newest mail.
CREATE INDEX mail_outside_job_copies ON ot.mail (recipient_agent_id, turn_id)
  WHERE extra ? 'outside_job';
