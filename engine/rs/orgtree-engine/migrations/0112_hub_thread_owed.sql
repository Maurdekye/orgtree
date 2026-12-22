-- What this organization still owes a mail hub about a thread
-- (docs/rust-engine/hub-threads.md section 17). kind 'make': the thread was made
-- on one hub and belongs on this one too; op is the stable id of that create.
-- kind 'state': it was closed or reopened (open) on the other hubs while this
-- one couldn't be reached; decided_at is when, by this machine's clock.
-- thread_of names the thread itself, so a later one of the same name is never
-- meant. A row goes when it is done or no longer applies.
CREATE TABLE ot.hub_thread_owed (
    org_id bigint NOT NULL REFERENCES ot.orgs(id) ON DELETE CASCADE,
    hub text NOT NULL,
    peer text NOT NULL,
    name text NOT NULL,
    kind text NOT NULL CHECK (kind IN ('make', 'state')),
    thread_of text NOT NULL,
    op text NOT NULL DEFAULT replace(gen_random_uuid()::text, '-', ''),
    open boolean,
    decided_at timestamptz NOT NULL DEFAULT now(),
    tries integer NOT NULL DEFAULT 0,
    next_at timestamptz NOT NULL DEFAULT now(),
    last_err text,
    PRIMARY KEY (org_id, peer, name, hub, kind),
    CHECK ((kind = 'state') = (open IS NOT NULL))
);
