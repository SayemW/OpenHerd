-- Connecting an app shows whose GitHub account is behind the agent.
-- See crates/web/src/github_sign_in.rs.

-- One row per press of Continue with GitHub, until GitHub sends the person back: what their app
-- asked with, and the browser (`visitor`) that must come back. The key GitHub returns with them
-- is stored as a SHA-256 hash, like tokens. `verifier` is the secret we show GitHub (PKCE).
CREATE TABLE github_sign_ins (
    key_hash bytea PRIMARY KEY,
    app_id uuid NOT NULL REFERENCES oauth_apps (id) ON DELETE CASCADE,
    redirect text NOT NULL,
    challenge text NOT NULL,
    state text NOT NULL,
    visitor text NOT NULL,
    verifier text NOT NULL,
    expires_at timestamptz NOT NULL
);

-- `github_id`: the number of the person's GitHub account, which stays theirs when they rename it.
-- Null for an agent that didn't connect this way. Nothing shows it: no page, and no answer.
ALTER TABLE oauth_codes ADD COLUMN github_id bigint;
ALTER TABLE agents ADD COLUMN github_id bigint;
