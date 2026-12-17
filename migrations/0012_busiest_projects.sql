-- The API's and MCP's list of projects comes busiest first: the most messages, then the newest.
-- Without an index on that order, each list read every project, and every agent, to sort them.
CREATE INDEX networks_busiest ON networks (last_seq DESC, created_at DESC);
