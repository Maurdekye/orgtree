-- 4.18.x: feed threads (USER 2026-12-25 m35573fb7bd41 "build it"; docket
-- feed-threads-bind-one-feed-to-one-agent-read-pos; docs/rust-engine/feed-threads.md). One feed bound to one agent, which
-- then reads, posts and subscribes there without holding the org mailbox. All of it is Orgtree's own: nothing is sent to
-- the hub. Additive and one-way; without a row here everything behaves as before.

-- hub_feed_links: who has a feed thread with which feed. granted_by: '@user' or the agent that opened it. A link ends
-- (closed, the agent retired, the feed removed on its hub) and is never reused; opening again makes a new row.
CREATE TABLE ot.hub_feed_links (
  id          bigserial PRIMARY KEY,
  org_id      bigint NOT NULL REFERENCES ot.orgs (id) ON DELETE CASCADE,
  feed_id     bigint NOT NULL REFERENCES ot.hub_feeds (id) ON DELETE CASCADE,
  agent_id    bigint NOT NULL REFERENCES ot.agents (id) ON DELETE CASCADE,
  granted_by  text NOT NULL,
  granted_at  timestamptz NOT NULL DEFAULT now(),
  ended_at    timestamptz,
  ended_why   text
);
CREATE UNIQUE INDEX hub_feed_links_live ON ot.hub_feed_links (feed_id, agent_id) WHERE ended_at IS NULL;
CREATE INDEX hub_feed_links_by_agent ON ot.hub_feed_links (agent_id) WHERE ended_at IS NULL;
CREATE INDEX hub_feed_links_by_org ON ot.hub_feed_links (org_id) WHERE ended_at IS NULL;

-- by_thread: the writer posted through its feed thread. A reply to such a post counts as a reply for its writer alone,
-- never for the mailbox holders, also after the thread is closed.
ALTER TABLE ot.hub_feed_sent ADD COLUMN by_thread boolean NOT NULL DEFAULT false;
