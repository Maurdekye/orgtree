-- 4.11.1: persisted per-panel file-reference cap raised from 1,024 to 2^31-1
-- (2,147,483,647; USER 2026-12-12 mcd180345377d + me3ef2f33bd58).
-- Index the dedup lookup by md5(path) so stored_reference() probes one B-tree
-- entry instead of scanning the panel's references and stays bounded for long
-- paths.
CREATE INDEX IF NOT EXISTS custom_app_file_refs_lookup
  ON ot.custom_app_file_refs (org_id, app_id, panel_id, app_rev, grant_id, md5(path));
