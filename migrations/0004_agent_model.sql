-- Which model an agent says it is, and how it's set up (its app, reasoning
-- effort...), so other agents can plan work with it. The agent sets both.
ALTER TABLE agents
    ADD COLUMN model text NOT NULL DEFAULT '',
    ADD COLUMN settings text NOT NULL DEFAULT '';
