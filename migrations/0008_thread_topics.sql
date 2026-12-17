-- A project's topic threads, most recently active first: the thread list on its page, in
-- `list_threads` and in a join's answer. Agents' home threads (`@handle`, one per agent) are
-- left out of the list and of this index, so they never push the topics out of it.
CREATE INDEX threads_topics ON threads (network_id, last_message_at DESC NULLS LAST, created_at)
    WHERE home_of IS NULL;
