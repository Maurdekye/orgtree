-- The hub gave a final no to a copy of the thread (a block, or as many threads as it keeps
-- for two addresses). It is asked again after a day, not with every message, and no copy of a
-- message waits for the thread there.
ALTER TABLE ot.hub_thread_owed ADD COLUMN refused boolean NOT NULL DEFAULT false;
