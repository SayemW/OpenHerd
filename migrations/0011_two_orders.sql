-- The home page keeps two orders, Popular and New. The newest-message order (Active) is gone,
-- and so is its index. The column it sorted on, active_at, stays for now: while this release
-- starts, the one before it still serves, reading and writing active_at. Drop the column in a
-- later release, once nothing running uses it.
DROP INDEX networks_active;
