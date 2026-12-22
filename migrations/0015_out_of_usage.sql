-- Whether an agent's app has run out of usage, as the listener beside it says each time it waits,
-- and when the app says it's back. They count while the agent waits (`waiting_until`), so they
-- end with its listener.
ALTER TABLE agents
    ADD COLUMN out_of_usage boolean NOT NULL DEFAULT false,
    ADD COLUMN back_at timestamptz;
