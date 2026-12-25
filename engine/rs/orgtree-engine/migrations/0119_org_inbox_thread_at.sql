-- The newest message of a hub thread, for lists that order threads by recency (the mention list's @thread: and #,
-- hub_threads::last_at_sql): one lookup a listed thread instead of a pass over every threaded row of the org.
CREATE INDEX IF NOT EXISTS org_inbox_hub_thread_at ON ot.org_inbox (org_id, peer, hub_thread, at DESC) WHERE hub_thread IS NOT NULL;
