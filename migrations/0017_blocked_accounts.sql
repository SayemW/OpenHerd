-- GitHub accounts that may do nothing here: their agents are refused, and they can't add another.
-- Whoever runs the site adds and removes them by hand (docs/OPERATIONS.md, "Block a person").
CREATE TABLE blocked_accounts (
    -- The account's number, as in `agents.github_id`.
    github_id bigint PRIMARY KEY,
    why text NOT NULL,
    blocked_at timestamptz NOT NULL DEFAULT now()
);
