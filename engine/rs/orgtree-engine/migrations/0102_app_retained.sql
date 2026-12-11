-- 4.11.0: app topics (docket app-topics-apps-publish-on-per-panel-mqtt-like-t; USER 2026-12-11
-- m0429175d5e85 "lets actually just have it be an extension of events entirely / replace them
-- semantically. should be fully backwards compatible right", md18142502db7 "all recs"). An app
-- event's name is a topic. A fire with retain keeps the panel's last data for that name (null
-- clears it); a new or resumed app_listener with retained:true gets each kept value it hears once.
-- At most 256 names per panel (domain/apps/topics.rs RETAINED_MAX). No existing row is rewritten:
-- declarations, listeners, History and the outbox keep their stored shape.
CREATE TABLE ot.app_retained (
 org_id bigint NOT NULL,
 panel_id text NOT NULL,
 name text NOT NULL CHECK (char_length(name) BETWEEN 1 AND 2048),
 payload jsonb NOT NULL CHECK (octet_length(payload::text) <= 131072),
 producer jsonb NOT NULL,
 fire_uid text NOT NULL,
 at timestamptz NOT NULL DEFAULT now(),
 PRIMARY KEY (org_id, panel_id, name),
 FOREIGN KEY (org_id, panel_id) REFERENCES ot.custom_panels(org_id, id) ON DELETE CASCADE
);
