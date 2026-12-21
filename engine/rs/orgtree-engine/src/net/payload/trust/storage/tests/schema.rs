//! Disposable fixture only. Never included in the migration registry.
//! Unconstrained numeric preserves input scale until CHECK. A scale-zero
//! typmod would silently round before the constraint could reject a fraction.
pub(super) const CANDIDATE: &str = r#"
CREATE TABLE ot.receiver_org (
    org_id bigint PRIMARY KEY CHECK (org_id > 0)
        REFERENCES ot.orgs(id) ON UPDATE RESTRICT ON DELETE RESTRICT,
    org_uuid uuid UNIQUE NOT NULL CHECK (org_uuid <> '00000000-0000-0000-0000-000000000000'),
    org_revision numeric NOT NULL CHECK (
        (scale(org_revision) = 0 AND org_revision >= 0 AND org_revision <= 18446744073709551615) IS TRUE),
    last_mutation_id uuid NOT NULL CHECK (last_mutation_id <> '00000000-0000-0000-0000-000000000000')
);

CREATE TABLE ot.receiver_anchor (
    org_id bigint NOT NULL CHECK (org_id > 0)
        REFERENCES ot.receiver_org(org_id) ON UPDATE RESTRICT ON DELETE RESTRICT,
    hub_uuid uuid NOT NULL CHECK (hub_uuid <> '00000000-0000-0000-0000-000000000000'),
    anchor_revision numeric NOT NULL CHECK (
        (scale(anchor_revision) = 0 AND anchor_revision >= 0 AND anchor_revision <= 18446744073709551615) IS TRUE),
    reason text CHECK (reason IN ('continuity','revoked')),
    PRIMARY KEY (org_id,hub_uuid)
);

CREATE TABLE ot.receiver_key (
    org_id bigint NOT NULL CHECK (org_id > 0),
    hub_uuid uuid NOT NULL CHECK (hub_uuid <> '00000000-0000-0000-0000-000000000000'),
    key_version numeric NOT NULL CHECK (
        (scale(key_version) = 0 AND key_version >= 1 AND key_version <= 18446744073709551615) IS TRUE),
    public_key bytea NOT NULL CHECK (octet_length(public_key) = 32),
    PRIMARY KEY (org_id,hub_uuid,key_version),
    FOREIGN KEY (org_id,hub_uuid) REFERENCES ot.receiver_anchor(org_id,hub_uuid)
        ON UPDATE RESTRICT ON DELETE RESTRICT
);

CREATE FUNCTION ot.reject_receiver_key_change() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    RAISE EXCEPTION 'immutable receiver key' USING ERRCODE='P0001';
END;
$$;
CREATE TRIGGER receiver_key_immutable BEFORE UPDATE OR DELETE ON ot.receiver_key
    FOR EACH ROW EXECUTE FUNCTION ot.reject_receiver_key_change();
CREATE TRIGGER receiver_key_no_truncate BEFORE TRUNCATE ON ot.receiver_key
    FOR EACH STATEMENT EXECUTE FUNCTION ot.reject_receiver_key_change();

CREATE TABLE ot.receiver_target (
    org_id bigint NOT NULL CHECK (org_id > 0),
    slot_id text NOT NULL CHECK (slot_id ~ '[^[:space:]]'),
    hub_uuid uuid NOT NULL CHECK (hub_uuid <> '00000000-0000-0000-0000-000000000000'),
    slot_incarnation uuid NOT NULL CHECK (slot_incarnation <> '00000000-0000-0000-0000-000000000000'),
    registration_id uuid NOT NULL CHECK (registration_id <> '00000000-0000-0000-0000-000000000000'),
    installation_id uuid NOT NULL CHECK (installation_id <> '00000000-0000-0000-0000-000000000000'),
    credential_generation uuid NOT NULL CHECK (credential_generation <> '00000000-0000-0000-0000-000000000000'),
    canonical_origin text NOT NULL CHECK (canonical_origin ~ '^https://[^/@?#[:space:]]+$'),
    owner text NOT NULL CHECK (owner COLLATE "C" ~ '^[0-9a-f]{64}$'),
    registered_at text NOT NULL CHECK (registered_at ~ '[^[:space:]]'),
    root_id text NOT NULL CHECK (root_id ~ '[^[:space:]]'),
    status text NOT NULL,
    network_slug text CHECK (network_slug ~ '[^[:space:]]'),
    member_id text CHECK (member_id ~ '[^[:space:]]'),
    server_account_incarnation uuid CHECK (
        server_account_incarnation::text COLLATE "C" ~ '^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$'),
    compared_at timestamptz CHECK (isfinite(compared_at)),
    CHECK ((status='confirmed' AND network_slug IS NOT NULL AND member_id IS NOT NULL
                AND server_account_incarnation IS NOT NULL AND compared_at IS NOT NULL)
        OR (status='disabled_only' AND network_slug IS NULL AND member_id IS NULL
                AND server_account_incarnation IS NULL AND compared_at IS NULL)),
    PRIMARY KEY (org_id,slot_id),
    FOREIGN KEY (org_id,hub_uuid) REFERENCES ot.receiver_anchor(org_id,hub_uuid)
        ON UPDATE RESTRICT ON DELETE RESTRICT
);
CREATE INDEX receiver_target_alias ON ot.receiver_target(org_id,hub_uuid,slot_id);
"#;
