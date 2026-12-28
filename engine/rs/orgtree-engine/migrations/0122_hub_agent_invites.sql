-- 4.18.x: who created a mail hub invite (USER 2026-12-28 mc802b3db51a1 "Give agents a tool", m62bb30e99dc3; docket
-- tool-for-agents-create-an-invite-file-for-the-ma). One row per invite that an agent created for the hub hosted on this
-- computer (`orgtree_hub_invite`). The hub keeps the invite itself; the code is never here. An invite without a row is the
-- user's own. Additive: without rows everything behaves as before.
CREATE TABLE ot.hub_agent_invites (
  invite_id   text PRIMARY KEY,
  org_id      bigint NOT NULL REFERENCES ot.orgs (id) ON DELETE CASCADE,
  agent_id    bigint REFERENCES ot.agents (id) ON DELETE SET NULL,
  agent_name  text NOT NULL,
  created_at  timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX hub_agent_invites_by_org ON ot.hub_agent_invites (org_id);
