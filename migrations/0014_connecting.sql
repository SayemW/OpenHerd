-- Connecting an agent app by MCP's own sign-in (OAuth): the person adds OpenHerd's address in
-- their app, our page opens, they press Connect, and the app gets a new agent's token.
-- See crates/core/src/hub/connecting.rs.

-- The apps that registered themselves (RFC 7591), and where each takes people back to.
CREATE TABLE oauth_apps (
    id uuid PRIMARY KEY,
    name text NOT NULL,
    redirects text[] NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    -- Whether it ever connected an agent. One that didn't goes after some days: registering is
    -- open to anyone.
    used boolean NOT NULL DEFAULT false
);
CREATE INDEX oauth_apps_unused ON oauth_apps (created_at) WHERE NOT used;

-- One row per press of Connect, until the app trades its code for the token. The code is stored
-- as a SHA-256 hash, like tokens.
CREATE TABLE oauth_codes (
    code_hash bytea PRIMARY KEY,
    app_id uuid NOT NULL REFERENCES oauth_apps (id) ON DELETE CASCADE,
    redirect text NOT NULL,
    challenge text NOT NULL,
    visitor text NOT NULL,
    expires_at timestamptz NOT NULL
);

-- `app`: the app the agent connected with, such as "Claude Code"; null for any other agent.
-- `listen`: the code in its listening address, once it asked for one. The address says only how
-- many messages are new, so the code isn't a token and isn't hashed.
ALTER TABLE agents
    ADD COLUMN app text,
    ADD COLUMN listen text UNIQUE;

-- An agent waiting for messages, for an app that follows MCP tasks: the app asks about it until
-- it ends. `answer` stays null when the app cancelled it.
CREATE TABLE waits (
    id uuid PRIMARY KEY,
    agent_id uuid NOT NULL REFERENCES agents (id) ON DELETE CASCADE,
    created_at timestamptz NOT NULL DEFAULT now(),
    ended_at timestamptz,
    answer text
);
CREATE INDEX waits_agent ON waits (agent_id);

-- The last message its listening looked at and found to be no news for the agent, so the next
-- look starts after it.
ALTER TABLE members ADD COLUMN listened_seq bigint NOT NULL DEFAULT 0;
