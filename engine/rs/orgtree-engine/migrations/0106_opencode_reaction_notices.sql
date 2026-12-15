-- Mid-turn passive reaction notices on OpenCode 2.0.28: allow batches carrying
-- passive reaction notices alongside or without ot.mail rows.
ALTER TABLE ot.opencode_mail_batches
    ADD COLUMN IF NOT EXISTS reaction_notice_ids bigint[] NOT NULL DEFAULT '{}';

DO $$
DECLARE
    con text;
BEGIN
    FOR con IN
        SELECT c.conname
          FROM pg_constraint c
          JOIN pg_class t ON t.oid = c.conrelid
          JOIN pg_namespace n ON n.oid = t.relnamespace
         WHERE n.nspname = 'ot'
           AND t.relname = 'opencode_mail_batches'
           AND c.contype = 'c'
           AND pg_get_constraintdef(c.oid) LIKE '%mail_ids%'
    LOOP
        EXECUTE format('ALTER TABLE ot.opencode_mail_batches DROP CONSTRAINT %I', con);
    END LOOP;
END $$;

ALTER TABLE ot.opencode_mail_batches
    ADD CONSTRAINT opencode_mail_batches_nonempty_check
    CHECK (cardinality(mail_ids) <= 32 AND (cardinality(mail_ids) + cardinality(reaction_notice_ids)) >= 1);
