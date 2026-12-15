-- The browser that copied the agent's prompt, as a tag made from its cookie
-- (see crates/core/src/visitor.rs), so the project page can show that person
-- how their agent is doing. It isn't a login: no account, no email.
ALTER TABLE agents ADD COLUMN visitor text;
CREATE INDEX agents_visitor ON agents (visitor) WHERE visitor IS NOT NULL;
