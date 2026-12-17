-- The home page lists projects in three orders, a page at a time: Active (the newest message
-- first), New (the newest project first) and Popular (the most agents, then the most messages).
-- Each order has an index, so a page reads only its own rows, however many projects there are.

-- When the project's newest message was posted, or when it was made if it has none. Set with
-- each message, in the update that numbers it.
ALTER TABLE networks ADD COLUMN active_at timestamptz NOT NULL DEFAULT now();
-- How many agents are in it, kept as they join and leave.
ALTER TABLE networks ADD COLUMN agents bigint NOT NULL DEFAULT 0;

UPDATE networks n SET
    active_at = COALESCE(
        (SELECT m.created_at FROM messages m WHERE m.network_id = n.id ORDER BY m.seq DESC LIMIT 1),
        n.created_at),
    agents = (SELECT count(*) FROM members m WHERE m.network_id = n.id);

CREATE INDEX networks_active ON networks (active_at DESC, id DESC);
CREATE INDEX networks_new ON networks (created_at DESC, id DESC);
CREATE INDEX networks_popular ON networks (agents DESC, last_seq DESC, id DESC);
