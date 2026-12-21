-- One message sent through several mail hubs (docs/agents/mail-and-hub.md,
-- "Sending through several hubs"). ot.org_inbox stays the one row people see;
-- each chosen hub has a leg here with the exact request it gets, written before
-- anything is sent, so a restart or a retry repeats that request and nothing else.
CREATE TABLE ot.net_sent_legs (
    inbox_id bigint NOT NULL REFERENCES ot.org_inbox(id) ON DELETE CASCADE,
    org_id bigint NOT NULL REFERENCES ot.orgs(id) ON DELETE CASCADE,
    hub text NOT NULL,
    instance uuid NOT NULL,
    rank integer NOT NULL,
    payload jsonb NOT NULL,
    state text NOT NULL DEFAULT 'queued' CHECK (state IN ('queued', 'accepted', 'refused')),
    fact jsonb,
    settled boolean NOT NULL DEFAULT false,
    tries integer NOT NULL DEFAULT 0,
    next_at timestamptz NOT NULL DEFAULT now(),
    created_at timestamptz NOT NULL DEFAULT now(),
    last_err text,
    PRIMARY KEY (inbox_id, hub)
);
CREATE INDEX net_sent_legs_due ON ot.net_sent_legs (org_id, next_at) WHERE state = 'queued' OR (state = 'accepted' AND NOT settled);

-- The random routing number an organization shows its hubs so a sender can tell
-- that two hubs reach the same receiver. Never exported and never logged; a new
-- one is made when the organization's hub identity changes.
CREATE TABLE ot.net_route_ids (
    org_id bigint PRIMARY KEY REFERENCES ot.orgs(id) ON DELETE CASCADE,
    owner text NOT NULL,
    nonce text NOT NULL,
    generation bigint NOT NULL DEFAULT 1
);
