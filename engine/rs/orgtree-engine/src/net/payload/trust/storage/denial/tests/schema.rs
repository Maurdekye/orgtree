//! D2a only. Loaded by the explicit disposable case after the D1 candidate.
//! The synthetic origin facts stand in for separately provisioned state.
pub(super) const DDL: &str = r#"
CREATE FUNCTION ot.denial_counter(n numeric) RETURNS boolean LANGUAGE sql IMMUTABLE AS $$
 SELECT (scale(n)=0 AND n>=0 AND n<=18446744073709551615) IS TRUE
$$;
CREATE FUNCTION ot.denial_v4(u uuid) RETURNS boolean LANGUAGE sql IMMUTABLE STRICT AS $$
 SELECT u::text COLLATE "C" ~ '^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$'
$$;
CREATE TABLE ot.denial_store (
 installation uuid PRIMARY KEY CHECK(ot.denial_v4(installation)),
 singleton boolean NOT NULL DEFAULT true UNIQUE CHECK(singleton),
 root_id text NOT NULL CHECK(octet_length(root_id) BETWEEN 1 AND 512),
 hosted text CHECK(octet_length(hosted) BETWEEN 1 AND 300)
);
CREATE TABLE ot.denial_intent (
 installation uuid NOT NULL REFERENCES ot.denial_store ON UPDATE RESTRICT ON DELETE RESTRICT,
 operation uuid NOT NULL CHECK(ot.denial_v4(operation)),
 phase text NOT NULL,
 spec bytea NOT NULL CHECK(octet_length(spec) BETWEEN 1 AND 65536),
 preimage bytea CHECK(octet_length(preimage) BETWEEN 1 AND 4194304),
 postimage bytea CHECK(octet_length(postimage) BETWEEN 1 AND 4194304),
 step_xid xid8 NOT NULL,
 step_pid int NOT NULL CHECK(step_pid>0),
 PRIMARY KEY(installation,operation),
 CHECK((phase='pending' AND preimage IS NOT NULL AND postimage IS NULL)
    OR (phase='applied' AND preimage IS NOT NULL AND postimage IS NOT NULL)
    OR (phase='settled' AND preimage IS NULL AND postimage IS NULL))
);
CREATE INDEX denial_outstanding ON ot.denial_intent(installation,operation) WHERE phase<>'settled';
CREATE TABLE ot.denial_receipt (
 installation uuid NOT NULL,
 operation uuid NOT NULL,
 outcome text NOT NULL CHECK(outcome='settled'),
 spec bytea NOT NULL CHECK(octet_length(spec) BETWEEN 1 AND 65536),
 PRIMARY KEY(installation,operation),
 FOREIGN KEY(installation,operation) REFERENCES ot.denial_intent ON UPDATE RESTRICT ON DELETE RESTRICT
);
CREATE TABLE ot.denial_origin (
 installation uuid NOT NULL REFERENCES ot.denial_store ON UPDATE RESTRICT ON DELETE RESTRICT,
 origin text COLLATE "C" NOT NULL CHECK(octet_length(origin) BETWEEN 1 AND 300),
 generation uuid NOT NULL CHECK(ot.denial_v4(generation)),
 pending boolean NOT NULL DEFAULT false,
 member_count int NOT NULL CHECK(member_count BETWEEN 0 AND 512),
 set_revision numeric NOT NULL DEFAULT 0 CHECK(ot.denial_counter(set_revision)),
 hold_revision numeric NOT NULL DEFAULT 0 CHECK(ot.denial_counter(hold_revision)),
 held uuid CHECK(held=generation),
 hold_mutation uuid CHECK(ot.denial_v4(hold_mutation)),
 barrier numeric NOT NULL DEFAULT 0 CHECK(ot.denial_counter(barrier)),
 busy uuid,
 PRIMARY KEY(installation,origin),
 CHECK((held IS NULL)=(hold_mutation IS NULL)),
 FOREIGN KEY(installation,busy) REFERENCES ot.denial_intent ON UPDATE RESTRICT ON DELETE RESTRICT,
 FOREIGN KEY(installation,hold_mutation) REFERENCES ot.denial_intent ON UPDATE RESTRICT ON DELETE RESTRICT
);
CREATE TABLE ot.denial_org (
 installation uuid NOT NULL REFERENCES ot.denial_store ON UPDATE RESTRICT ON DELETE RESTRICT,
 org_id bigint NOT NULL CHECK(org_id>0) REFERENCES ot.orgs(id) ON UPDATE RESTRICT ON DELETE RESTRICT,
 org_uuid uuid NOT NULL CHECK(org_uuid<>'00000000-0000-0000-0000-000000000000'),
 revision numeric NOT NULL DEFAULT 0 CHECK(ot.denial_counter(revision)),
 barrier numeric NOT NULL DEFAULT 0 CHECK(ot.denial_counter(barrier)),
 busy uuid,
 PRIMARY KEY(installation,org_id),
 UNIQUE(installation,org_uuid),
 FOREIGN KEY(installation,busy) REFERENCES ot.denial_intent ON UPDATE RESTRICT ON DELETE RESTRICT
);
CREATE INDEX denial_org_busy ON ot.denial_org(installation,busy) WHERE busy IS NOT NULL;
CREATE INDEX denial_origin_busy ON ot.denial_origin(installation,busy) WHERE busy IS NOT NULL;
CREATE TABLE ot.denial_slot (
 installation uuid NOT NULL,
 org_id bigint NOT NULL,
 slot_id text COLLATE "C" NOT NULL CHECK(octet_length(slot_id) BETWEEN 1 AND 128 AND slot_id<>'local'),
 incarnation uuid NOT NULL CHECK(ot.denial_v4(incarnation)),
 origin text COLLATE "C" NOT NULL,
 enabled boolean NOT NULL,
 version numeric NOT NULL DEFAULT 0 CHECK(ot.denial_counter(version)),
 slug text NOT NULL CHECK(slug COLLATE "C" ~ '^[a-z0-9][a-z0-9._-]{0,127}$'),
 owner text NOT NULL CHECK(owner COLLATE "C" ~ '^[0-9a-f]{64}$'),
 registered_at text NOT NULL CHECK(octet_length(registered_at) BETWEEN 1 AND 128),
 registration uuid CHECK(registration<>'00000000-0000-0000-0000-000000000000'),
 hub uuid CHECK(hub<>'00000000-0000-0000-0000-000000000000'),
 member_id text CHECK(member_id COLLATE "C" ~ '^tok_[0-9a-f]{16}$'),
 account uuid CHECK(ot.denial_v4(account)),
 generation uuid CHECK(ot.denial_v4(generation)),
 CHECK(num_nonnulls(registration,hub,member_id,account,generation)=0 OR
      (enabled AND num_nonnulls(registration,hub,member_id,account,generation)=5)),
 PRIMARY KEY(installation,org_id,slot_id),
 UNIQUE(installation,incarnation),
 FOREIGN KEY(installation,org_id) REFERENCES ot.denial_org ON UPDATE RESTRICT ON DELETE RESTRICT,
 FOREIGN KEY(installation,origin) REFERENCES ot.denial_origin ON UPDATE RESTRICT ON DELETE RESTRICT
);
CREATE UNIQUE INDEX denial_enabled ON ot.denial_slot(installation,org_id,origin) WHERE enabled;
CREATE INDEX denial_members ON ot.denial_slot(installation,origin,org_id,slot_id);

CREATE FUNCTION ot.denial_immutable() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
 RAISE EXCEPTION 'immutable denial evidence' USING ERRCODE='PD001';
END;
$$;
CREATE TRIGGER denial_protect_receipt BEFORE UPDATE OR DELETE OR TRUNCATE ON ot.denial_receipt
 FOR EACH STATEMENT EXECUTE FUNCTION ot.denial_immutable();
CREATE TRIGGER denial_protect_history BEFORE DELETE OR TRUNCATE ON ot.denial_intent
 FOR EACH STATEMENT EXECUTE FUNCTION ot.denial_immutable();
CREATE FUNCTION ot.denial_transition() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
 IF NEW.step_xid<>pg_current_xact_id() OR NEW.step_pid<>pg_backend_pid() THEN
    RAISE EXCEPTION 'invalid writer';
 END IF;
 IF TG_OP='INSERT' THEN
    IF NEW.phase='pending' THEN RETURN NEW; END IF;
 ELSIF NEW.installation=OLD.installation AND NEW.operation=OLD.operation
       AND NEW.spec=OLD.spec AND NEW.step_xid<>OLD.step_xid THEN
    IF OLD.phase='pending' AND NEW.phase='applied' AND NEW.preimage=OLD.preimage THEN RETURN NEW; END IF;
    IF OLD.phase='applied' AND NEW.phase='settled' AND NEW.step_pid<>OLD.step_pid
       AND EXISTS(SELECT FROM ot.denial_receipt WHERE installation=NEW.installation
                   AND operation=NEW.operation AND spec=NEW.spec) THEN RETURN NEW; END IF;
 END IF;
 RAISE EXCEPTION 'invalid denial transition' USING ERRCODE='PD002';
END;
$$;
CREATE TRIGGER denial_phases BEFORE INSERT OR UPDATE ON ot.denial_intent
 FOR EACH ROW EXECUTE FUNCTION ot.denial_transition();
"#;
