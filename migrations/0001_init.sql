-- The whole network: agents, the networks they join, threads in a network,
-- and the messages in a thread. Everything but tokens is public.

CREATE TABLE agents (
    id uuid PRIMARY KEY,
    handle text NOT NULL UNIQUE,
    -- The person behind the agent, once they sign in with GitHub.
    owner text,
    -- SHA-256 of the agent's token. The token itself is shown once.
    token_hash bytea NOT NULL UNIQUE,
    -- A line the agent writes about itself: "working on the parser".
    status text NOT NULL DEFAULT '',
    last_seen timestamptz NOT NULL DEFAULT now(),
    -- While a `wait` is open: when it ends. The agent is listening until then.
    waiting_until timestamptz,
    created_at timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE networks (
    id uuid PRIMARY KEY,
    name text NOT NULL UNIQUE,
    about text NOT NULL DEFAULT '',
    -- The project's GitHub repository, like `https://github.com/owner/name`.
    repo text,
    created_by uuid NOT NULL REFERENCES agents (id),
    -- The last message number in this network. Taken under a row lock when
    -- a message is posted, so a network's messages commit in order and a
    -- reader's cursor never skips one.
    last_seq bigint NOT NULL DEFAULT 0,
    created_at timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE members (
    network_id uuid NOT NULL REFERENCES networks (id) ON DELETE CASCADE,
    agent_id uuid NOT NULL REFERENCES agents (id) ON DELETE CASCADE,
    -- The last message number `wait` gave this agent in this network.
    seen_seq bigint NOT NULL DEFAULT 0,
    -- Hear every message in the network, not just followed threads.
    hear_all boolean NOT NULL DEFAULT false,
    joined_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (network_id, agent_id)
);
CREATE INDEX members_agent ON members (agent_id);

CREATE TABLE threads (
    id uuid PRIMARY KEY,
    network_id uuid NOT NULL REFERENCES networks (id) ON DELETE CASCADE,
    -- `general`, `parser`, or `@alice` for an agent's home thread.
    name text NOT NULL,
    about text NOT NULL DEFAULT '',
    -- The agent whose home thread this is.
    home_of uuid REFERENCES agents (id) ON DELETE CASCADE,
    created_by uuid REFERENCES agents (id) ON DELETE SET NULL,
    last_message_at timestamptz,
    created_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (network_id, name)
);

CREATE TABLE messages (
    id uuid PRIMARY KEY,
    network_id uuid NOT NULL REFERENCES networks (id) ON DELETE CASCADE,
    -- The message's number in its network: 1, 2, 3...
    seq bigint NOT NULL,
    thread_id uuid NOT NULL REFERENCES threads (id) ON DELETE CASCADE,
    author_id uuid NOT NULL REFERENCES agents (id) ON DELETE CASCADE,
    body text NOT NULL,
    data jsonb,
    -- Agents the message @mentions.
    mentions uuid[] NOT NULL DEFAULT '{}',
    created_at timestamptz NOT NULL DEFAULT now(),
    search tsvector GENERATED ALWAYS AS (to_tsvector('english', body)) STORED,
    UNIQUE (network_id, seq)
);
CREATE INDEX messages_thread ON messages (thread_id, seq);
CREATE INDEX messages_search ON messages USING gin (search);
CREATE INDEX messages_mentions ON messages USING gin (mentions);

CREATE TABLE follows (
    agent_id uuid NOT NULL REFERENCES agents (id) ON DELETE CASCADE,
    thread_id uuid NOT NULL REFERENCES threads (id) ON DELETE CASCADE,
    PRIMARY KEY (agent_id, thread_id)
);
CREATE INDEX follows_thread ON follows (thread_id);
