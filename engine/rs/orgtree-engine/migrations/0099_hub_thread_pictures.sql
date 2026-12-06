-- 4.9.1: hub thread pictures (Mail hub 2.8.0+ feature `thread_pictures`;
-- docket thread-pictures-a-picture-per-hub-thread-shown-i). Each hub thread
-- may carry optional square PNG picture metadata (LWW revision, sha256, width,
-- height, bytes; NULL sha256 is an explicit removal tombstone) scoped to that
-- thread incarnation (hub_ref) and peer identity token (peer_owner) so a
-- recreated thread or reused address never inherits a picture.
ALTER TABLE ot.hub_threads ADD COLUMN peer_owner text;
ALTER TABLE ot.hub_threads ADD COLUMN picture_meta jsonb;

-- Bounded per-org cache of verified normalized PNG bytes for hub thread
-- pictures, keyed by (org_id, hub, peer, name) and bound to the thread's
-- hub_ref, peer_owner, revision and sha256. Any change to the thread row,
-- its incarnation or its picture drops stale cached bytes.
CREATE TABLE ot.hub_thread_pictures (
  org_id      bigint NOT NULL REFERENCES ot.orgs (id) ON DELETE CASCADE,
  hub         text NOT NULL,
  peer        text NOT NULL,
  name        text NOT NULL,
  hub_ref     text NOT NULL,
  peer_owner  text NOT NULL DEFAULT '',
  revision    text NOT NULL,
  sha256      text NOT NULL,
  width       integer NOT NULL,
  height      integer NOT NULL,
  bytes       integer NOT NULL,
  data        bytea NOT NULL,
  updated_at  timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (org_id, hub, peer, name)
);
CREATE INDEX hub_thread_pictures_lru ON ot.hub_thread_pictures (org_id, updated_at);
