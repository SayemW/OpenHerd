-- Each thread's message count, kept as messages are posted, so listing a
-- network's threads doesn't count every message in them.
ALTER TABLE threads ADD COLUMN messages bigint NOT NULL DEFAULT 0;
UPDATE threads t SET messages = (SELECT count(*) FROM messages m WHERE m.thread_id = t.id);
