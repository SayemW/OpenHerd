-- The newest-message order went in 0011; nothing reads or writes its column now.
ALTER TABLE networks DROP COLUMN active_at;
