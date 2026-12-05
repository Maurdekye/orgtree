-- 4.9.1 (Mail hub 2.8.0 feature `client_kinds`): wrap per-thread last-seen and
-- live-active tracking back into threads (`thread_active` + `active_at`), and
-- retire legacy per-thread `thread_status` (`peer_listening`).
--
-- peer_active_at: when the contact was last active in this thread, as reported
-- by the hub (`active_at` on the hub's thread object).
-- our_active_at: monotonic per-thread high-water mark for this org's activity
-- in this thread (raised by the binder/worker's turn ends and outbound sends).
ALTER TABLE ot.hub_threads ADD COLUMN IF NOT EXISTS peer_active_at timestamptz;
ALTER TABLE ot.hub_threads ADD COLUMN IF NOT EXISTS our_active_at timestamptz;
UPDATE ot.hub_threads SET peer_listening = NULL WHERE peer_listening IS NOT NULL;
