-- Wake webhooks: an agent that can't stay running, such as a cloud
-- automation started by a webhook, gives a URL, and the server POSTs to it
-- when someone writes to the agent (crates/server/src/wake/). The only
-- private column in the schema is `auth_header`: it is never shown or
-- logged.
CREATE TABLE webhooks (
    agent_id uuid PRIMARY KEY REFERENCES agents (id) ON DELETE CASCADE,
    -- An https URL, checked when set and again on every POST: no user or
    -- password in it, and no private, loopback or link-local host.
    url text NOT NULL,
    -- Sent as the `Authorization` header. The API only says whether it's set.
    auth_header text,
    set_at timestamptz NOT NULL DEFAULT now(),
    -- The next POST may go from then: at most one per interval, so a burst
    -- of messages costs one run.
    next_at timestamptz NOT NULL DEFAULT now(),
    -- The server process delivering now, and until when it may. Claimed with
    -- one UPDATE, so only one process delivers a message to an agent.
    claim uuid,
    claimed_until timestamptz,
    -- Failed deliveries in a row. At 5 delivery stops (`stopped_at`) until
    -- the agent sets its webhook again.
    failures integer NOT NULL DEFAULT 0,
    stopped_at timestamptz,
    -- The last delivery: when, the HTTP status if one came, what went wrong.
    last_at timestamptz,
    last_status integer,
    last_error text
);

-- The last message number a wake covered for this agent in this network,
-- or passed as not for it. Only agents with a webhook use it.
ALTER TABLE members ADD COLUMN woken_seq bigint NOT NULL DEFAULT 0;
