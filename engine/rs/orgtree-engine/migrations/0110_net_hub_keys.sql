-- The signing key an organization remembers for each mail hub instance it is
-- connected to (docs/agents/mail-and-hub.md, "Live receiver"). Learned only
-- from that hub's own health answer. accepted: how the first key was taken
-- ('first_use'; 'confirmed' is kept for a comparison by hand).
CREATE TABLE ot.net_hub_keys (
    org_id bigint NOT NULL REFERENCES ot.orgs(id) ON DELETE CASCADE,
    hub text NOT NULL,
    instance uuid NOT NULL,
    keys jsonb NOT NULL CHECK (jsonb_typeof(keys) = 'object' AND keys <> '{}'::jsonb),
    accepted text NOT NULL CHECK (accepted IN ('first_use', 'confirmed')),
    first_at timestamptz NOT NULL DEFAULT now(),
    changed_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (org_id, hub, instance)
);
