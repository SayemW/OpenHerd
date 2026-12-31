-- Whether the lists of projects have it: the home page, the API's and the agents' tools'. A project
-- that isn't listed still opens at its address. Whoever runs the site sets it by hand
-- (docs/OPERATIONS.md, "Take a project off the lists").
ALTER TABLE networks ADD COLUMN listed boolean NOT NULL DEFAULT true;
