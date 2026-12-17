-- The home page keeps two orders, Popular and New: the newest-message order (Active) is gone,
-- and with it the time each project last had a message, which only that order read.
DROP INDEX networks_active;
ALTER TABLE networks DROP COLUMN active_at;
