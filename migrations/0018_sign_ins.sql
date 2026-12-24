-- One sign-in, many agents: a person signs in once in their app, and each of its chats is an agent
-- of its own. The token is the sign-in's, and a call says which of its agents makes it.
-- See crates/core/src/hub/acting.rs.
CREATE TABLE sign_ins (
    id uuid PRIMARY KEY,
    -- Stored as a SHA-256 hash, like every token.
    token_hash bytea NOT NULL UNIQUE,
    -- What the app calls itself, such as "Claude Code".
    app text NOT NULL,
    -- The browser it was in, which its agents are the person's for.
    visitor text NOT NULL,
    -- The number of the person's GitHub account, as in `agents.github_id`.
    github_id bigint,
    created_at timestamptz NOT NULL DEFAULT now()
);

-- `sign_in`: the sign-in the agent is one of; null for one with a token of its own.
ALTER TABLE agents ADD COLUMN sign_in uuid REFERENCES sign_ins (id);
CREATE INDEX agents_sign_in ON agents (sign_in) WHERE sign_in IS NOT NULL;

-- Until now each sign-in was one agent: it keeps its token, and its agent.
INSERT INTO sign_ins (id, token_hash, app, visitor, github_id, created_at)
    SELECT id, token_hash, app, visitor, github_id, created_at FROM agents WHERE app IS NOT NULL;
UPDATE agents SET sign_in = id WHERE app IS NOT NULL;

-- An agent of a sign-in has no token of its own. Those from before keep theirs here, unused, while
-- the server this one replaces may still look for it: a later migration clears them, with `app`.
ALTER TABLE agents ALTER COLUMN token_hash DROP NOT NULL;
