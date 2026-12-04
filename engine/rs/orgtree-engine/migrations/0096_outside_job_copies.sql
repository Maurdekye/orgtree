-- Hub threads, after the 4.9.0 alpha (0095 is frozen as that alpha shipped
-- it). A worker's copy of a project job made of outside mail, by the turn it
-- was delivered in: "is this worker handling the org mailbox's mail, or a
-- thread's, in its running turn" is read from here, never from a window of
-- its newest mail. It replaces 0095's mail_thread_job_copies, which covered
-- only the copies that lie in a hub thread; every query that used that index
-- is served by this one.
CREATE INDEX mail_outside_job_copies ON ot.mail (recipient_agent_id, turn_id)
  WHERE extra ? 'outside_job';
DROP INDEX IF EXISTS ot.mail_thread_job_copies;
