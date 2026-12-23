-- Messages somebody took back, as one hub said over its verified connection. That counts for every hub
-- (USER 2026-12-23 m45c0c25e3600): a copy that comes later is dropped. Kept without a time limit, since a hub
-- can come back at any time. `recipient` is the owner id this organization had then, `hub` who said it.
CREATE TABLE ot.net_unsent (
    org_id bigint NOT NULL REFERENCES ot.orgs(id) ON DELETE CASCADE,
    net_id text NOT NULL,
    recipient text NOT NULL,
    hub text NOT NULL,
    heard_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (org_id, net_id, recipient)
);
-- it replaces this list, which was of one connection only
UPDATE ot.orgs SET net = net - 'cancel_seen_verified' WHERE net ? 'cancel_seen_verified';
-- An unread message taken back on one hub waited for the others. It goes now, as in `orginbox::withdraw`.
INSERT INTO ot.net_unsent (org_id, net_id, recipient, hub)
SELECT m.org_id, m.net_id, m.to_owner, min(h.hub)
  FROM ot.net_received m JOIN ot.net_received_holders h USING (org_id, net_id)
 WHERE m.read_at IS NULL AND h.cancelled
 GROUP BY m.org_id, m.net_id, m.to_owner;
UPDATE ot.net_received_holders h SET cancelled = true
  FROM ot.net_unsent u WHERE u.org_id = h.org_id AND u.net_id = h.net_id AND NOT h.cancelled;
DELETE FROM ot.net_incoming n
 USING ot.net_unsent u WHERE u.org_id = n.org_id AND u.net_id = n.net_id AND n.state <> 'complete';
DELETE FROM ot.mail m
 USING ot.net_unsent u WHERE u.org_id = m.org_id AND u.net_id = m.net_id AND m.net_hub IS NOT NULL AND m.state = 'pending';
DELETE FROM ot.org_inbox i
 USING ot.net_unsent u
 WHERE u.org_id = i.org_id AND u.net_id = i.net_id AND i.dir = 'in' AND NOT i.read
   AND NOT EXISTS (SELECT 1 FROM ot.mail m WHERE m.org_id = i.org_id AND m.net_id = i.net_id AND m.net_hub IS NOT NULL);
