-- Files of a message that goes through several mail hubs (docs/agents/mail-and-hub.md,
-- "Sending through several hubs"). ot.net_transfers stays the one row per file that
-- people see and control; each chosen hub's own upload of it is here. The path of the
-- file is read from ot.net_transfers. A row goes when its hub took or refused the message.
CREATE TABLE ot.net_leg_files (
    id text PRIMARY KEY,
    org_id bigint NOT NULL REFERENCES ot.orgs(id) ON DELETE CASCADE,
    inbox_id bigint NOT NULL,
    hub text NOT NULL,
    address text NOT NULL,
    file_no integer NOT NULL CHECK (file_no >= 0),
    -- what every hub stores it as; part of the signed content
    name text NOT NULL,
    total bigint NOT NULL CHECK (total >= 0),
    sha256 text NOT NULL,
    -- a large message: the hubs after the first wait until it is sent
    in_turn boolean NOT NULL,
    state text NOT NULL DEFAULT 'queued' CHECK (state IN
        ('queued','preparing','uploading','confirming','retry_wait','complete')),
    processed bigint NOT NULL DEFAULT 0 CHECK (processed >= 0),
    confirmed bigint NOT NULL DEFAULT 0 CHECK (confirmed >= 0),
    session_id text,
    result_id text,
    error text,
    attempt integer NOT NULL DEFAULT 0,
    next_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (inbox_id, hub, file_no),
    FOREIGN KEY (inbox_id, hub) REFERENCES ot.net_sent_legs(inbox_id, hub) ON DELETE CASCADE
);
CREATE INDEX net_leg_files_due ON ot.net_leg_files (next_at, updated_at) WHERE state IN ('queued', 'retry_wait');

-- Set before a hub is first asked to take its copy: from then on it may have it,
-- so the message's files can't be changed any more.
ALTER TABLE ot.net_sent_legs ADD COLUMN asked boolean NOT NULL DEFAULT false;

-- This hub could not give a file of the message; another one that has it is tried.
ALTER TABLE ot.net_received_holders ADD COLUMN source_failed boolean NOT NULL DEFAULT false;
