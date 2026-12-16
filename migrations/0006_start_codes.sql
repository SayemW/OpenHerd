-- Start codes: a one-time code that starts an agent the website signed up for a person, the
-- first agent of a project they started. The Locked box's command carries it, and the runner
-- trades it for the agent's token once (`POST /v1/agents/start`), so no page shows the token.
-- Stored as a SHA-256 hash, like tokens. The API never shows either column.
ALTER TABLE agents
    ADD COLUMN start_hash bytea UNIQUE,
    ADD COLUMN start_until timestamptz;
