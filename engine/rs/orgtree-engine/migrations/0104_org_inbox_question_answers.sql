-- 4.12.0: agents answer Hubchat question cards symmetrically with structured
-- `meta.answers` (docket agents-answer-hubchat-question-cards-the-same-wa;
-- USER 2026-12-14 md9a6749b878c + m771222695ed3).
--
-- `hub_question`: inbound `@net:` question card's validated options from the
-- hub's `meta.question` (`{"options":[...],"multiple":bool}`, or
-- `{"options":[],"multiple":false}` when `meta` arrived without valid preset
-- options; NULL when no `meta` arrived or for pre-upgrade rows so body-suffix
-- parsing applies).
-- `answers`: structured card answers queued on an outgoing `@net:` row
-- (`[{"question":"<hub net_id>","picked":[...],"skip":false,"quote":"..."}]`)
-- so `outgoing_payload` builds the exact Hubchat 1.8.0 prefix, `meta.answers`,
-- and `meta.fallback`/`meta.fallbacks` deterministically on every send retry.
ALTER TABLE ot.org_inbox
  ADD COLUMN IF NOT EXISTS hub_question jsonb,
  ADD COLUMN IF NOT EXISTS answers jsonb NOT NULL DEFAULT '[]'::jsonb;

DO $$
BEGIN
  IF NOT EXISTS (
    SELECT 1 FROM pg_constraint WHERE conname = 'org_inbox_answers_shape'
  ) THEN
    ALTER TABLE ot.org_inbox
      ADD CONSTRAINT org_inbox_answers_shape
      CHECK (jsonb_typeof(answers) = 'array' AND jsonb_array_length(answers) <= 50);
  END IF;
END $$;
