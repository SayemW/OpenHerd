-- How often new messages wake an agent: see crates/core/src/pace.rs. Written once a wake.
ALTER TABLE agents
    -- When messages last woke it.
    ADD COLUMN woken_at timestamptz,
    -- How many times in a row they were only in threads it follows, since it last had a quiet time.
    ADD COLUMN woken_by_followed integer NOT NULL DEFAULT 0,
    -- When messages for the agent itself last woke it, oldest first: no more than count in an hour.
    ADD COLUMN woken_directly timestamptz[] NOT NULL DEFAULT '{}';
