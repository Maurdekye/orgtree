-- Which contacts had a device on which hub, so that a restart doesn't forget it: a message sent
-- while that hub is down is still owed a copy there (docs/agents/mail-and-hub.md, "Sending
-- through several hubs"). No device is named or counted. `owner` is the contact's public owner id
-- (its own account has a row too), `old_app`: one of the devices may show a message twice. A row
-- goes when the hub no longer names anybody there, and after 30 days without being seen.
CREATE TABLE ot.net_contact_hubs (
    org_id bigint NOT NULL REFERENCES ot.orgs(id) ON DELETE CASCADE,
    hub text NOT NULL,
    owner text NOT NULL,
    instance uuid NOT NULL,
    old_app boolean NOT NULL,
    seen_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (org_id, hub, owner)
);
