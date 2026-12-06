-- 4.10.0 (Message reactions; USER 2026-12-06 rulings m62b53813625d, ma0f35a53d38d,
-- mbe788b12d853, m7e1199ae5380, md912a2480367): local + cross-org + Mail hub 2.9.0
-- reactions storage, monotonic per-message first-wake latch, net-delta passive
-- [ORG NOTICES] queue, per-hub union snapshots, poll cursors, and outbound queue.

CREATE TABLE IF NOT EXISTS ot.mail_reactions (
  id              bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  org_id          bigint NOT NULL REFERENCES ot.orgs (id) ON DELETE CASCADE,
  target_kind     text NOT NULL CHECK (target_kind IN ('mail', 'org_inbox')),
  target_uid      text NOT NULL,
  actor_kind      text NOT NULL CHECK (actor_kind IN ('user', 'agent', 'net', 'org')),
  actor_id        text NOT NULL,
  actor_name      text NOT NULL,
  emoji           text NOT NULL,
  created_at      timestamptz NOT NULL DEFAULT now(),
  UNIQUE (org_id, target_kind, target_uid, actor_kind, actor_id, emoji)
);
CREATE INDEX IF NOT EXISTS mail_reactions_target
  ON ot.mail_reactions (org_id, target_kind, target_uid);

CREATE TABLE IF NOT EXISTS ot.net_hub_reactions (
  org_id          bigint NOT NULL REFERENCES ot.orgs (id) ON DELETE CASCADE,
  hub_id          text NOT NULL,
  org_inbox_uid   text NOT NULL,
  actor_slug      text NOT NULL,
  emoji           text NOT NULL,
  at              timestamptz NOT NULL,
  PRIMARY KEY (org_id, hub_id, org_inbox_uid, actor_slug, emoji)
);
CREATE INDEX IF NOT EXISTS net_hub_reactions_target
  ON ot.net_hub_reactions (org_id, org_inbox_uid);

CREATE TABLE IF NOT EXISTS ot.mail_reaction_state (
  org_id            bigint NOT NULL REFERENCES ot.orgs (id) ON DELETE CASCADE,
  target_kind       text NOT NULL CHECK (target_kind IN ('mail', 'org_inbox')),
  target_uid        text NOT NULL,
  first_woken_at    timestamptz NOT NULL DEFAULT now(),
  first_actor_kind  text NOT NULL,
  first_actor_id    text NOT NULL,
  first_emoji       text NOT NULL,
  PRIMARY KEY (org_id, target_kind, target_uid)
);

CREATE TABLE IF NOT EXISTS ot.mail_reaction_notices (
  id              bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  org_id          bigint NOT NULL REFERENCES ot.orgs (id) ON DELETE CASCADE,
  recipient_id    bigint NOT NULL REFERENCES ot.agents (id) ON DELETE CASCADE,
  target_kind     text NOT NULL CHECK (target_kind IN ('mail', 'org_inbox')),
  target_uid      text NOT NULL,
  actor_kind      text NOT NULL CHECK (actor_kind IN ('user', 'agent', 'net', 'org')),
  actor_id        text NOT NULL,
  actor_name      text NOT NULL,
  emoji           text NOT NULL,
  delta           text NOT NULL CHECK (delta IN ('added', 'removed')),
  at              timestamptz NOT NULL DEFAULT now(),
  claimed_turn    bigint,
  delivered_turn  bigint
);
CREATE UNIQUE INDEX IF NOT EXISTS mail_reaction_notices_pending
  ON ot.mail_reaction_notices (org_id, recipient_id, target_kind, target_uid, actor_kind, actor_id, emoji)
  WHERE claimed_turn IS NULL AND delivered_turn IS NULL;
CREATE INDEX IF NOT EXISTS mail_reaction_notices_recipient
  ON ot.mail_reaction_notices (recipient_id, id)
  WHERE claimed_turn IS NULL AND delivered_turn IS NULL;
CREATE INDEX IF NOT EXISTS mail_reaction_notices_claimed
  ON ot.mail_reaction_notices (claimed_turn)
  WHERE claimed_turn IS NOT NULL AND delivered_turn IS NULL;

CREATE TABLE IF NOT EXISTS ot.net_reaction_cursors (
  org_id    bigint NOT NULL REFERENCES ot.orgs (id) ON DELETE CASCADE,
  hub_id    text NOT NULL,
  cursor    text NOT NULL DEFAULT '',
  PRIMARY KEY (org_id, hub_id)
);

CREATE TABLE IF NOT EXISTS ot.net_pending_reactions (
  id             bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  org_id         bigint NOT NULL REFERENCES ot.orgs (id) ON DELETE CASCADE,
  org_inbox_uid  text NOT NULL,
  net_id         text NOT NULL,
  hub_id         text NOT NULL,
  peer           text NOT NULL,
  emoji          text NOT NULL,
  op             text NOT NULL CHECK (op IN ('add', 'remove')),
  tries          integer NOT NULL DEFAULT 0,
  last_err       text,
  next_at        timestamptz NOT NULL DEFAULT now(),
  UNIQUE (org_id, hub_id, net_id, emoji)
);

CREATE INDEX IF NOT EXISTS mail_pending_reaction_target
  ON ot.mail (org_id, recipient_agent_id, (extra->'reaction_target'->>'kind'), (extra->'reaction_target'->>'uid'))
  WHERE kind = 'reaction' AND state = 'pending';
