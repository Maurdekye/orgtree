-- 4.10.2: logical thread conversation identity (`thread_of`) on `ot.hub_threads` and `ot.org_inbox`
-- (docket threads-switching-a-thread-s-pinned-hub-moves-th; USER 2026-12-08 m17608edc0def & m63d763b1b164).
-- Hub rows that belong to the same live logical thread across hubs share one `thread_of` token, while a
-- replacement thread created after full dissolution mints a new token. Messages record `thread_of` so
-- replies to pre-cutover messages on an old hub remain valid after the old hub drops the thread while
-- another hub still holds it, without ever reviving dissolved threads.
ALTER TABLE ot.hub_threads ADD COLUMN thread_of text NOT NULL DEFAULT '';
ALTER TABLE ot.org_inbox ADD COLUMN thread_of text;

-- Backfill existing live threads: every hub row sharing (org_id, peer, name) receives one deterministic
-- token; future threads mint a fresh UUID in `domain/hub_threads.rs`.
WITH live_groups AS (
  SELECT org_id, peer, name, md5(org_id::text || '/' || peer || '/' || name || '/' || min(hub_ref)) AS tok
    FROM ot.hub_threads
   WHERE hub_ref <> ''
   GROUP BY org_id, peer, name
)
UPDATE ot.hub_threads t
   SET thread_of = g.tok
  FROM live_groups g
 WHERE t.org_id = g.org_id AND t.peer = g.peer AND t.name = g.name AND t.thread_of = '';

-- Backfill existing org_inbox rows that currently match a live hub thread row by `thread_refs`.
UPDATE ot.org_inbox i
   SET thread_of = (
     SELECT ht.thread_of
       FROM ot.hub_threads ht
      WHERE ht.org_id = i.org_id AND ht.peer = i.peer AND ht.name = i.hub_thread
        AND ht.hub_ref <> '' AND ht.thread_of <> ''
        AND i.thread_refs->>ht.hub = ht.hub_ref
      LIMIT 1
   )
 WHERE i.hub_thread IS NOT NULL AND i.thread_refs IS NOT NULL AND i.thread_of IS NULL;
