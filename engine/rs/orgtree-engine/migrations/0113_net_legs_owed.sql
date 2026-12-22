-- The hub was down when the message was sent, and only it reached one of the
-- contact's devices: its copy goes out when it is back (docs/agents/mail-and-hub.md,
-- "Sending through several hubs").
ALTER TABLE ot.net_sent_legs ADD COLUMN owed boolean NOT NULL DEFAULT false;
