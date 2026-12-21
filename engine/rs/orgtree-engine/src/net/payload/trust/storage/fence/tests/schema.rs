//! D2b-1 additive fixture DDL only. Loaded strictly by `--case fence_pg`
//! AFTER D1 `CANDIDATE` and unchanged D2a `denial::tests::ddl()`.
//! Zero `ALTER TABLE`, zero new columns/constraints/triggers on any `ot.denial_*`
//! table. Enforces durable pre-seal usage, committed quarantine preserving
//! `Pending` linkage, unauthorized state-change refusal, and deferred 1:1
//! `Pending` pairing.
pub(super) const DDL: &str = r#"
CREATE TABLE ot.fence_key_usage (
 installation uuid NOT NULL REFERENCES ot.denial_store ON UPDATE RESTRICT ON DELETE RESTRICT,
 key_epoch uuid NOT NULL CHECK(ot.denial_v4(key_epoch)),
 seal_count numeric NOT NULL DEFAULT 0 CHECK(ot.denial_counter(seal_count)),
 max_seals numeric NOT NULL CHECK(ot.denial_counter(max_seals) AND max_seals>0 AND seal_count<=max_seals),
 PRIMARY KEY(installation,key_epoch)
);

CREATE TABLE ot.fence_origin (
 installation uuid NOT NULL REFERENCES ot.denial_store ON UPDATE RESTRICT ON DELETE RESTRICT,
 origin text COLLATE "C" NOT NULL CHECK(octet_length(origin) BETWEEN 1 AND 300),
 fence_revision numeric NOT NULL DEFAULT 0 CHECK(ot.denial_counter(fence_revision)),
 finalized_kind text NOT NULL CHECK(finalized_kind IN ('absent','active','tombstone')),
 finalized_generation uuid CHECK(ot.denial_v4(finalized_generation)),
 finalized_entry_digest bytea CHECK(octet_length(finalized_entry_digest)=32),
 pending_op uuid CHECK(ot.denial_v4(pending_op)),
 pending_old_generation uuid CHECK(ot.denial_v4(pending_old_generation)),
 pending_new_generation uuid CHECK(ot.denial_v4(pending_new_generation)),
 pending_kind text CHECK(pending_kind IN ('active','tombstone')),
 pending_entry_digest bytea CHECK(octet_length(pending_entry_digest)=32),
 captured_hold_revision numeric CHECK(ot.denial_counter(captured_hold_revision)),
 captured_hold_generation uuid CHECK(ot.denial_v4(captured_hold_generation)),
 captured_hold_mutation uuid CHECK(ot.denial_v4(captured_hold_mutation)),
 PRIMARY KEY(installation,origin),
 UNIQUE(installation,origin,pending_op),
 CHECK((finalized_kind='absent' AND finalized_generation IS NULL AND finalized_entry_digest IS NULL)
    OR (finalized_kind IN ('active','tombstone') AND finalized_generation IS NOT NULL AND finalized_entry_digest IS NOT NULL)),
 CHECK((pending_op IS NULL AND pending_old_generation IS NULL AND pending_new_generation IS NULL
        AND pending_kind IS NULL AND pending_entry_digest IS NULL
        AND captured_hold_revision IS NULL AND captured_hold_generation IS NULL AND captured_hold_mutation IS NULL)
    OR (pending_op IS NOT NULL AND pending_new_generation IS NOT NULL
        AND pending_kind IS NOT NULL AND pending_entry_digest IS NOT NULL
        AND pending_old_generation IS NOT DISTINCT FROM finalized_generation
        AND (finalized_generation IS NULL OR pending_new_generation<>finalized_generation)
        AND ((finalized_kind='absent')=(captured_hold_revision IS NULL))
        AND ((captured_hold_generation IS NULL)=(captured_hold_mutation IS NULL))
        AND (captured_hold_generation IS NULL OR (finalized_kind='active' AND captured_hold_generation=finalized_generation))))
);
CREATE UNIQUE INDEX fence_origin_one_pending ON ot.fence_origin(installation) WHERE pending_op IS NOT NULL;

CREATE TABLE ot.fence_store (
 installation uuid PRIMARY KEY REFERENCES ot.denial_store ON UPDATE RESTRICT ON DELETE RESTRICT,
 key_epoch uuid NOT NULL CHECK(ot.denial_v4(key_epoch)),
 file_revision numeric NOT NULL DEFAULT 0 CHECK(ot.denial_counter(file_revision)),
 finalized_digest bytea CHECK(octet_length(finalized_digest)=32),
 quarantined boolean NOT NULL DEFAULT false,
 last_seal_count numeric NOT NULL DEFAULT 0 CHECK(ot.denial_counter(last_seal_count)),
 pending_op uuid CHECK(ot.denial_v4(pending_op)),
 pending_origin text COLLATE "C" CHECK(octet_length(pending_origin) BETWEEN 1 AND 300),
 pending_old_digest bytea CHECK(octet_length(pending_old_digest)=32),
 pending_new_digest bytea CHECK(octet_length(pending_new_digest)=32),
 pending_seal_count numeric CHECK(ot.denial_counter(pending_seal_count) AND pending_seal_count>0),
 FOREIGN KEY(installation,key_epoch) REFERENCES ot.fence_key_usage(installation,key_epoch)
  ON UPDATE RESTRICT ON DELETE RESTRICT,
 FOREIGN KEY(installation,pending_origin,pending_op) REFERENCES ot.fence_origin(installation,origin,pending_op)
  ON UPDATE RESTRICT ON DELETE RESTRICT,
 CHECK((file_revision=0)=(finalized_digest IS NULL)),
 CHECK((pending_op IS NULL AND pending_origin IS NULL AND pending_old_digest IS NULL
        AND pending_new_digest IS NULL AND pending_seal_count IS NULL)
    OR (pending_op IS NOT NULL AND pending_origin IS NOT NULL AND pending_new_digest IS NOT NULL
        AND pending_seal_count IS NOT NULL AND pending_seal_count>last_seal_count
        AND pending_old_digest IS NOT DISTINCT FROM finalized_digest
        AND (finalized_digest IS NULL OR pending_new_digest<>finalized_digest)))
);

CREATE FUNCTION ot.fence_immutable() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
 RAISE EXCEPTION 'immutable fence evidence' USING ERRCODE='PF001';
END;
$$;
CREATE TRIGGER fence_protect_usage BEFORE DELETE OR TRUNCATE ON ot.fence_key_usage
 FOR EACH STATEMENT EXECUTE FUNCTION ot.fence_immutable();
CREATE TRIGGER fence_protect_origin BEFORE DELETE OR TRUNCATE ON ot.fence_origin
 FOR EACH STATEMENT EXECUTE FUNCTION ot.fence_immutable();
CREATE TRIGGER fence_protect_store BEFORE DELETE OR TRUNCATE ON ot.fence_store
 FOR EACH STATEMENT EXECUTE FUNCTION ot.fence_immutable();

CREATE FUNCTION ot.fence_key_usage_guard() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
 IF EXISTS(SELECT 1 FROM ot.fence_store s WHERE s.installation=NEW.installation AND s.quarantined) THEN
  RAISE EXCEPTION 'quarantined fence store' USING ERRCODE='PF002';
 END IF;
 IF TG_OP='INSERT' THEN
  IF NEW.seal_count=0 THEN RETURN NEW; END IF;
  RAISE EXCEPTION 'initial fence seal_count must be zero' USING ERRCODE='PF002';
 END IF;
 IF NEW.installation=OLD.installation AND NEW.key_epoch=OLD.key_epoch
    AND NEW.max_seals=OLD.max_seals AND NEW.seal_count=OLD.seal_count+1
    AND NEW.seal_count<=NEW.max_seals THEN
  RETURN NEW;
 END IF;
 RAISE EXCEPTION 'invalid fence key usage transition' USING ERRCODE='PF002';
END;
$$;
CREATE TRIGGER fence_usage_transitions BEFORE INSERT OR UPDATE ON ot.fence_key_usage
 FOR EACH ROW EXECUTE FUNCTION ot.fence_key_usage_guard();

CREATE FUNCTION ot.fence_store_guard() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
 IF TG_OP='INSERT' THEN
  IF NEW.file_revision=0 AND NEW.finalized_digest IS NULL AND NOT NEW.quarantined
     AND NEW.last_seal_count=0 AND NEW.pending_op IS NULL THEN
   RETURN NEW;
  END IF;
  RAISE EXCEPTION 'invalid initial fence_store state' USING ERRCODE='PF002';
 END IF;
 IF OLD.quarantined THEN
  RAISE EXCEPTION 'quarantined fence store is immutable' USING ERRCODE='PF002';
 END IF;
 IF NEW.installation<>OLD.installation OR NEW.key_epoch<>OLD.key_epoch THEN
  RAISE EXCEPTION 'immutable fence_store identity' USING ERRCODE='PF002';
 END IF;
 IF NEW.quarantined THEN
  IF NEW.file_revision=OLD.file_revision
     AND NEW.finalized_digest IS NOT DISTINCT FROM OLD.finalized_digest
     AND NEW.last_seal_count=OLD.last_seal_count
     AND NEW.pending_op IS NOT DISTINCT FROM OLD.pending_op
     AND NEW.pending_origin IS NOT DISTINCT FROM OLD.pending_origin
     AND NEW.pending_old_digest IS NOT DISTINCT FROM OLD.pending_old_digest
     AND NEW.pending_new_digest IS NOT DISTINCT FROM OLD.pending_new_digest
     AND NEW.pending_seal_count IS NOT DISTINCT FROM OLD.pending_seal_count THEN
   RETURN NEW;
  END IF;
  RAISE EXCEPTION 'quarantine must preserve fence_store pending linkage' USING ERRCODE='PF002';
 END IF;
 IF OLD.pending_op IS NULL AND NEW.pending_op IS NOT NULL THEN
  IF NEW.file_revision=OLD.file_revision
     AND NEW.finalized_digest IS NOT DISTINCT FROM OLD.finalized_digest
     AND NEW.last_seal_count=OLD.last_seal_count
     AND NEW.pending_seal_count>OLD.last_seal_count
     AND EXISTS(SELECT 1 FROM ot.fence_key_usage u
                WHERE u.installation=NEW.installation AND u.key_epoch=NEW.key_epoch
                  AND NEW.pending_seal_count<=u.seal_count AND u.seal_count<=u.max_seals) THEN
   RETURN NEW;
  END IF;
  RAISE EXCEPTION 'invalid fence_store set-pending transition' USING ERRCODE='PF002';
 END IF;
 IF OLD.pending_op IS NOT NULL AND NEW.pending_op IS NULL THEN
  IF NEW.file_revision=OLD.file_revision+1
     AND NEW.finalized_digest=OLD.pending_new_digest
     AND NEW.last_seal_count=OLD.pending_seal_count THEN
   RETURN NEW;
  END IF;
  IF NEW.file_revision=OLD.file_revision
     AND NEW.finalized_digest IS NOT DISTINCT FROM OLD.finalized_digest
     AND NEW.last_seal_count=OLD.pending_seal_count THEN
   RETURN NEW;
  END IF;
 END IF;
 RAISE EXCEPTION 'invalid fence_store transition' USING ERRCODE='PF002';
END;
$$;
CREATE TRIGGER fence_store_transitions BEFORE INSERT OR UPDATE ON ot.fence_store
 FOR EACH ROW EXECUTE FUNCTION ot.fence_store_guard();

CREATE FUNCTION ot.fence_origin_guard() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
 IF EXISTS(SELECT 1 FROM ot.fence_store s WHERE s.installation=NEW.installation AND s.quarantined) THEN
  RAISE EXCEPTION 'quarantined fence store' USING ERRCODE='PF002';
 END IF;
 IF TG_OP='INSERT' THEN
  IF NEW.fence_revision=0 AND NEW.finalized_kind='absent'
     AND NEW.finalized_generation IS NULL AND NEW.finalized_entry_digest IS NULL THEN
   RETURN NEW;
  END IF;
  RAISE EXCEPTION 'invalid initial fence_origin state' USING ERRCODE='PF002';
 END IF;
 IF NEW.installation<>OLD.installation OR NEW.origin<>OLD.origin THEN
  RAISE EXCEPTION 'immutable fence_origin identity' USING ERRCODE='PF002';
 END IF;
 IF OLD.finalized_kind<>'absent' AND NEW.finalized_kind='absent' THEN
  RAISE EXCEPTION 'cannot revert finalized fence_origin to absent' USING ERRCODE='PF002';
 END IF;
 IF OLD.pending_op IS NULL AND NEW.pending_op IS NOT NULL THEN
  IF NEW.fence_revision=OLD.fence_revision
     AND NEW.finalized_kind=OLD.finalized_kind
     AND NEW.finalized_generation IS NOT DISTINCT FROM OLD.finalized_generation
     AND NEW.finalized_entry_digest IS NOT DISTINCT FROM OLD.finalized_entry_digest THEN
   RETURN NEW;
  END IF;
 END IF;
 IF OLD.pending_op IS NOT NULL AND NEW.pending_op IS NULL THEN
  IF NEW.fence_revision=OLD.fence_revision+1
     AND NEW.finalized_kind=OLD.pending_kind
     AND NEW.finalized_generation=OLD.pending_new_generation
     AND NEW.finalized_entry_digest=OLD.pending_entry_digest THEN
   RETURN NEW;
  END IF;
  IF NEW.fence_revision=OLD.fence_revision
     AND NEW.finalized_kind=OLD.finalized_kind
     AND NEW.finalized_generation IS NOT DISTINCT FROM OLD.finalized_generation
     AND NEW.finalized_entry_digest IS NOT DISTINCT FROM OLD.finalized_entry_digest THEN
   RETURN NEW;
  END IF;
 END IF;
 RAISE EXCEPTION 'invalid fence_origin transition' USING ERRCODE='PF002';
END;
$$;
CREATE TRIGGER fence_origin_transitions BEFORE INSERT OR UPDATE ON ot.fence_origin
 FOR EACH ROW EXECUTE FUNCTION ot.fence_origin_guard();

CREATE FUNCTION ot.fence_pending_pair() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE
 s_op uuid;
 s_origin text;
 o_count int;
 o_op uuid;
 o_origin text;
BEGIN
 SELECT pending_op,pending_origin INTO s_op,s_origin
  FROM ot.fence_store WHERE installation=NEW.installation;
 IF NOT FOUND THEN
  RAISE EXCEPTION 'missing fence store' USING ERRCODE='PF003';
 END IF;
 SELECT count(*),min(origin),(array_agg(pending_op))[1]
  INTO o_count,o_origin,o_op
  FROM ot.fence_origin
  WHERE installation=NEW.installation AND pending_op IS NOT NULL;
 IF s_op IS NULL THEN
  IF o_count<>0 THEN
   RAISE EXCEPTION 'orphan pending fence origin' USING ERRCODE='PF003';
  END IF;
 ELSE
  IF o_count<>1 OR o_op IS DISTINCT FROM s_op OR o_origin IS DISTINCT FROM s_origin THEN
   RAISE EXCEPTION 'mismatched pending fence pair' USING ERRCODE='PF003';
  END IF;
 END IF;
 RETURN NULL;
END;
$$;
CREATE CONSTRAINT TRIGGER fence_store_pair AFTER INSERT OR UPDATE ON ot.fence_store
 DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION ot.fence_pending_pair();
CREATE CONSTRAINT TRIGGER fence_origin_pair AFTER INSERT OR UPDATE ON ot.fence_origin
 DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION ot.fence_pending_pair();
"#;
