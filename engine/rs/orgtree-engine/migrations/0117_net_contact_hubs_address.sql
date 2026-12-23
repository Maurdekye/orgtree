-- The contact's address beside the owner id: right after a start no hub has said yet who is who, and a
-- message to that address must already know where the contact had a device
-- (docs/agents/mail-and-hub.md, "Sending through several hubs"). NULL: not known, until the hub is heard.
ALTER TABLE ot.net_contact_hubs ADD COLUMN address text;
