-- A message has one publication anchor. Only direct, independently verified
-- copies earn a holder row. An unverified legacy ID can prevent a duplicate
-- fan-out, but cannot justify sending another hub a read receipt.
CREATE TABLE ot.net_received (
    org_id bigint NOT NULL REFERENCES ot.orgs(id) ON DELETE CASCADE,
    net_id text NOT NULL,
    anchor text NOT NULL,
    sender text NOT NULL,
    recipient text NOT NULL,
    from_owner text NOT NULL,
    to_owner text NOT NULL,
    thread_of text,
    digest text NOT NULL,
    published_at timestamptz,
    read_at timestamptz,
    PRIMARY KEY (org_id, net_id)
);

CREATE TABLE ot.net_received_holders (
    org_id bigint NOT NULL,
    net_id text NOT NULL,
    hub text NOT NULL,
    address text NOT NULL,
    instance uuid NOT NULL,
    accepted_at timestamptz NOT NULL,
    fetched_at timestamptz NOT NULL DEFAULT now(),
    thread_ref text,
    files jsonb,
    cancelled boolean NOT NULL DEFAULT false,
    delivered_at timestamptz,
    read_at timestamptz,
    delivered_sent boolean NOT NULL DEFAULT false,
    read_sent boolean NOT NULL DEFAULT false,
    next_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (org_id, net_id, hub),
    UNIQUE (org_id, net_id, instance),
    FOREIGN KEY (org_id, net_id) REFERENCES ot.net_received ON DELETE CASCADE
);
CREATE INDEX net_received_due ON ot.net_received_holders(org_id, hub, next_at)
    WHERE NOT cancelled AND ((delivered_at IS NOT NULL AND NOT delivered_sent)
                           OR (read_at IS NOT NULL AND NOT read_sent));

-- Bound conflict evidence to one marker per configured route/message. It
-- confers no holder rights and stores no alternate body or download URL.
CREATE TABLE ot.net_receive_conflicts (
    org_id bigint NOT NULL REFERENCES ot.orgs(id) ON DELETE CASCADE,
    net_id text NOT NULL,
    hub text NOT NULL,
    detected_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (org_id, net_id, hub)
);

-- Retain historical anchor associations without fabricating authenticated
-- recipients, digests or receipt rights. NULL anchor marks ambiguous history.
CREATE TABLE ot.net_received_legacy (
    org_id bigint NOT NULL REFERENCES ot.orgs(id) ON DELETE CASCADE,
    net_id text NOT NULL,
    anchor text,
    PRIMARY KEY (org_id, net_id)
);
INSERT INTO ot.net_received_legacy(org_id, net_id, anchor)
SELECT org_id, net_id,
       CASE WHEN count(*)=count(hub) AND min(hub)=max(hub) THEN min(hub) END
FROM (
    SELECT org_id, net_id, hub FROM ot.org_inbox WHERE dir='in' AND net_id IS NOT NULL
    UNION ALL
    SELECT org_id, net_id, hub FROM ot.net_incoming
) AS history
GROUP BY org_id, net_id;
