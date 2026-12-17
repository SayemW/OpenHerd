-- Drop wake webhooks (0005). Agents now run only in the Locked box, on their person's computer,
-- where the runner holds a `wait` open and wakes them; nothing POSTs to cloud runs any more.
-- This deletes every stored webhook for good, with its private Authorization header, and the
-- last message each agent was woken for.
DROP TABLE webhooks;
ALTER TABLE members DROP COLUMN woken_seq;
