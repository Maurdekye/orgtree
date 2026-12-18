-- 4.14.x: the feed subscription flags (K55 in the feeds clarifications, design rev 17, decided by the user on
-- 2026-12-18; docket feeds-flags-engine-the-reference-test-delivery-s; interface _teams/2029/orgtree/
-- c1-interface-draft.md section 8.1, approved by the lead). A new file because 0107 is applied on alpha installs.
-- All of it is Orgtree's own: nothing is sent to the hub. Additive and one-way; every existing row keeps today's
-- behaviour (wake_on_reference on, references_only off, nothing held).

-- the agent's own choices for one feed, beside `wake`: whether a reference wakes a passive subscription, and
-- whether posts wait for a reference (references_only changes when posts arrive, not which)
ALTER TABLE ot.hub_feed_agent_subs
  ADD COLUMN wake_on_reference boolean NOT NULL DEFAULT true,
  ADD COLUMN references_only   boolean NOT NULL DEFAULT false;

-- the org's value for the feed, set only by the user: an upper limit for its agents and their default. On the
-- org's permanent row for the feed, not on ot.hub_feed_org_subs, whose row goes when the org leaves.
ALTER TABLE ot.hub_feeds
  ADD COLUMN org_references_only boolean NOT NULL DEFAULT false;

-- why a delivery row is a reference (post rows only): it names the org's @net:<address> outside code, or it
-- replies to the org's post (that post's hub id); and whether it is held, waiting for a reference
ALTER TABLE ot.hub_feed_deliveries
  ADD COLUMN ref_mention  boolean NOT NULL DEFAULT false,
  ADD COLUMN ref_reply_to text,
  ADD COLUMN held         boolean NOT NULL DEFAULT false;

-- finding the agents and feeds with something to deliver never scans held rows no reference has reached
CREATE INDEX hub_feed_deliveries_due ON ot.hub_feed_deliveries (org_id, agent_id, feed_id, id)
  WHERE state = 'pending' AND NOT held;
