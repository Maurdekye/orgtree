-- Hub threads, Orgtree 4.9.1: several binders per thread while the org allows
-- several org-mailbox holders (USER 2026-12-05 mbfc246671045, m626fc33b89af;
-- docs/rust-engine/hub-threads.md). 0095 made at most one live primary link
-- per thread a unique index; that rule now depends on the org's setting and
-- is kept by the engine under the org's row lock (hub_thread_ops::insert_link).
-- The lookup by thread stays indexed.
DROP INDEX IF EXISTS ot.hub_thread_links_binder;
CREATE INDEX IF NOT EXISTS hub_thread_links_binders ON ot.hub_thread_links (org_id, peer, name)
  WHERE role = 'primary' AND ended_at IS NULL;
-- A template preset keeps every binder: the first in binder_id, the others here.
ALTER TABLE ot.hub_thread_presets ADD COLUMN IF NOT EXISTS more_binder_ids bigint[] NOT NULL DEFAULT '{}';
