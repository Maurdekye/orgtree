-- 4.14.0: hub feeds (Mail hub 2.11.0 feature `feeds`; docket feeds-c1-orgtree-engine-hub-client-for-feeds-sto;
-- design feeds-design.md rev 14 sections 6.2, 6.3, 6.5, decided by the user; the C1 interface fixed by the
-- lead 2026-12-17, _teams/2029/orgtree/c1-interface-draft.md section 4). A feed is one open board on one
-- mail hub, named by its slug. The hub knows only that the org's address is subscribed or not; who in the
-- org is subscribed, wakefully or passively, from where, what each agent read and which agent wrote each of
-- the org's posts is Orgtree's alone and never leaves the org. Additive and one-way.

-- hub_feeds: the feeds this org knows, per hub (`hub` is the org's hub-connection id, `hub_id` the hub's own
-- id from its /healthz). head: the newest post sequence the org has seen; newest_at: the newest visible post's
-- time; inspected_at: the last read or post by one of the org's agents; first_used_at: when the org first
-- used it. scope_gen rises when the hub says the org's view of the feed changed (a `refresh` hint): cursors
-- made before it are refused. gone_at: the hub removed the feed (410, `gone`); its slug is never reused there.
CREATE TABLE ot.hub_feeds (
  id            bigserial PRIMARY KEY,
  org_id        bigint NOT NULL REFERENCES ot.orgs (id) ON DELETE CASCADE,
  hub           text NOT NULL,
  hub_id        text,
  slug          text NOT NULL,
  name          text,
  name_by       text,
  name_at       timestamptz,
  picture_meta  jsonb,
  head          bigint,
  newest_at     timestamptz,
  inspected_at  timestamptz,
  first_used_at timestamptz NOT NULL DEFAULT now(),
  scope_gen     bigint NOT NULL DEFAULT 0,
  gone_at       timestamptz,
  last_at       timestamptz GENERATED ALWAYS AS (greatest(first_used_at, newest_at, inspected_at)) STORED,
  UNIQUE (org_id, hub, slug)
);
-- last_at: the newest of the three times, the desktop's order (most recent activity first, at most 500 rows),
-- read through this index rather than sorting every row the org ever inspected
CREATE INDEX hub_feeds_recent ON ot.hub_feeds (org_id, last_at DESC, id);

-- hub_feed_org_subs: the org's ONE hub subscription to a feed, held while at least one of its agents is
-- subscribed (taken with limit 0, ended by the last agent leaving). start: the hub's Feed.state.start (H of
-- the org's subscription); rev: the hub's state revision (delivery `rev`, state `if_rev`); delivery_cursor:
-- where the delivery drain goes on ('' = from the subscription boundary); key: the retry key of the subscribe
-- or state call in flight, kept so a lost answer is retried with the same key. due_at: feed news named the
-- feed (noted before the news cursor moved); a drain is due until one that began after it completes.
CREATE TABLE ot.hub_feed_org_subs (
  feed_id         bigint PRIMARY KEY REFERENCES ot.hub_feeds (id) ON DELETE CASCADE,
  org_id          bigint NOT NULL REFERENCES ot.orgs (id) ON DELETE CASCADE,
  state           text NOT NULL CHECK (state IN ('joining', 'on', 'leaving')),
  start           bigint,
  rev             text,
  delivery_cursor text NOT NULL DEFAULT '',
  key             text,
  reset_pending   boolean NOT NULL DEFAULT false,
  due_at          timestamptz,
  changed_at      timestamptz NOT NULL DEFAULT now()
);

-- hub_feed_agent_subs: each agent's own subscription. wake: new posts wake it (the default) or arrive as quiet
-- notices; start: H taken fresh from the hub's resolve when the agent subscribed, even while the org already
-- was. A subscription ends (unsubscribed, the agent retired, the right gone) and is never reused.
CREATE TABLE ot.hub_feed_agent_subs (
  id          bigserial PRIMARY KEY,
  org_id      bigint NOT NULL REFERENCES ot.orgs (id) ON DELETE CASCADE,
  feed_id     bigint NOT NULL REFERENCES ot.hub_feeds (id) ON DELETE CASCADE,
  agent_id    bigint NOT NULL REFERENCES ot.agents (id) ON DELETE CASCADE,
  wake        boolean NOT NULL DEFAULT true,
  start       bigint NOT NULL,
  since       timestamptz NOT NULL DEFAULT now(),
  ended_at    timestamptz,
  ended_why   text
);
CREATE UNIQUE INDEX hub_feed_agent_subs_live ON ot.hub_feed_agent_subs (feed_id, agent_id) WHERE ended_at IS NULL;
CREATE INDEX hub_feed_agent_subs_by_agent ON ot.hub_feed_agent_subs (agent_id) WHERE ended_at IS NULL;

-- hub_feed_marks: what each agent has read, exactly: maximal, non-overlapping inclusive runs of post
-- sequences. A hole is never bridged. Kept when the agent unsubscribes.
CREATE TABLE ot.hub_feed_marks (
  feed_id  bigint NOT NULL REFERENCES ot.hub_feeds (id) ON DELETE CASCADE,
  agent_id bigint NOT NULL REFERENCES ot.agents (id) ON DELETE CASCADE,
  lo       bigint NOT NULL,
  hi       bigint NOT NULL CHECK (hi >= lo),
  PRIMARY KEY (feed_id, agent_id, lo)
);

-- hub_feed_posts: the org's store of a feed's posts, as the hub shows them to the org's address (its blocks and
-- lockdown applied there). body: the whole text, or the 20,000-character preview when body_bytes is set (the
-- whole text is fetched on demand). ours: sent from the org's own address on that hub. hidden: no longer
-- visible to the org (a missing sequence in a page the hub answered); removed_at: withdrawn (a tombstone).
CREATE TABLE ot.hub_feed_posts (
  id          bigserial PRIMARY KEY,
  feed_id     bigint NOT NULL REFERENCES ot.hub_feeds (id) ON DELETE CASCADE,
  seq         bigint NOT NULL,
  post_id     text NOT NULL,
  from_addr   text NOT NULL,
  author_ref  text,
  at          timestamptz NOT NULL,
  body        text NOT NULL DEFAULT '',
  body_bytes  bigint,
  reply_to    text,
  files       jsonb NOT NULL DEFAULT '[]',
  reactions   jsonb NOT NULL DEFAULT '[]',
  ours        boolean NOT NULL,
  removed_at  timestamptz,
  hidden      boolean NOT NULL DEFAULT false,
  seen_at     timestamptz NOT NULL DEFAULT now(),
  UNIQUE (feed_id, post_id),
  UNIQUE (feed_id, seq)
);
CREATE INDEX hub_feed_posts_reply ON ot.hub_feed_posts (feed_id, reply_to) WHERE reply_to IS NOT NULL;

-- hub_feed_coverage: the sequence ranges the store holds completely (every visible post in [lo, hi] has a row;
-- a missing sequence is removed or hidden), with the hub's read cursor that continues below lo (hub read
-- cursors do not expire while the feed and the org's view stay valid), and below_more, the hub's count of visible
-- posts under lo when it was read (0: nothing older). A range of an older scope_gen is stale.
CREATE TABLE ot.hub_feed_coverage (
  feed_id      bigint NOT NULL REFERENCES ot.hub_feeds (id) ON DELETE CASCADE,
  lo           bigint NOT NULL,
  hi           bigint NOT NULL CHECK (hi >= lo),
  below_cursor text,
  below_more   bigint,
  scope_gen    bigint NOT NULL,
  PRIMARY KEY (feed_id, lo)
);

-- hub_feed_sent: every post the org sends, with the agent that wrote it (design 6.5: recorded and shown inside
-- the org, NEVER sent outside). agent_name stays when the agent is gone: a removed post keeps its line and its
-- agent. op: the send's retry key, once per org; selection: the posts a return_unread send returned, kept so a
-- retry returns the same ones.
CREATE TABLE ot.hub_feed_sent (
  id          bigserial PRIMARY KEY,
  org_id      bigint NOT NULL REFERENCES ot.orgs (id) ON DELETE CASCADE,
  feed_id     bigint REFERENCES ot.hub_feeds (id) ON DELETE SET NULL,
  hub         text NOT NULL,
  slug        text NOT NULL,
  agent_id    bigint REFERENCES ot.agents (id) ON DELETE SET NULL,
  agent_name  text NOT NULL,
  op          text NOT NULL,
  state       text NOT NULL CHECK (state IN ('pending', 'sent', 'failed')),
  post_id     text,
  seq         bigint,
  at          timestamptz,
  error       text,
  selection   jsonb,
  digest      text,
  request     jsonb,
  created_at  timestamptz NOT NULL DEFAULT now(),
  UNIQUE (org_id, op)
);
CREATE INDEX hub_feed_sent_post ON ot.hub_feed_sent (feed_id, post_id) WHERE post_id IS NOT NULL;
-- digest: the post's content (feed, text, reply, files), so an unanswered post is sent again under its first hub
-- key by the same call again (K43), never posted twice; request: that first call's create, name and return_unread,
-- which the retry sends as they were
CREATE INDEX hub_feed_sent_pending ON ot.hub_feed_sent (org_id, agent_id, digest) WHERE state = 'pending';

-- hub_feed_deliveries: the delivery outbox, written in the same transaction as the post and the delivery
-- cursor that brought it, one row per post and recipient. why: 'post' (the agent is subscribed) or 'reply' (a
-- reply to a weak link's own post while the org is subscribed); wake: false for passive subscriptions and for
-- every post of the org's own. The digest code takes the rows (state 'taken').
CREATE TABLE ot.hub_feed_deliveries (
  id          bigserial PRIMARY KEY,
  org_id      bigint NOT NULL REFERENCES ot.orgs (id) ON DELETE CASCADE,
  agent_id    bigint NOT NULL REFERENCES ot.agents (id) ON DELETE CASCADE,
  feed_id     bigint NOT NULL REFERENCES ot.hub_feeds (id) ON DELETE CASCADE,
  post_row    bigint NOT NULL REFERENCES ot.hub_feed_posts (id) ON DELETE CASCADE,
  why         text NOT NULL CHECK (why IN ('post', 'reply')),
  wake        boolean NOT NULL,
  state       text NOT NULL DEFAULT 'pending' CHECK (state IN ('pending', 'taken')),
  created_at  timestamptz NOT NULL DEFAULT now(),
  UNIQUE (agent_id, post_row)
);
CREATE INDEX hub_feed_deliveries_pending ON ot.hub_feed_deliveries (org_id, agent_id, feed_id, id) WHERE state = 'pending';

-- hub_feed_news: the org's opt-in feed news cursor on each hub's poll ('' = from the start).
CREATE TABLE ot.hub_feed_news (
  org_id        bigint NOT NULL REFERENCES ot.orgs (id) ON DELETE CASCADE,
  hub           text NOT NULL,
  cursor        text NOT NULL DEFAULT '',
  reset_pending boolean NOT NULL DEFAULT false,
  PRIMARY KEY (org_id, hub)
);

-- hub_feed_files: a feed file fetched once for the org (the first agent that asked for it), untrusted like any
-- outside file; rights are checked on every opening of the copy.
CREATE TABLE ot.hub_feed_files (
  feed_id     bigint NOT NULL REFERENCES ot.hub_feeds (id) ON DELETE CASCADE,
  post_id     text NOT NULL,
  file_id     text NOT NULL,
  path        text NOT NULL,
  bytes       bigint NOT NULL,
  sha256      text NOT NULL,
  fetched_at  timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (feed_id, post_id, file_id)
);

-- `@feed:<hub>/<slug>` mentions join the @ menu's recency (kind 'feed', key '<hub>/<slug>'), as 0080 added
-- outside addresses: only the table's kind check widens.
ALTER TABLE ot.mention_recency DROP CONSTRAINT mention_recency_kind_check;
ALTER TABLE ot.mention_recency ADD CONSTRAINT mention_recency_kind_check
  CHECK (kind IN ('node','item','doc','app','panel','net','org','feed'));
