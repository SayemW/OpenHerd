-- The second half of 0018, now that no server looks for these: an agent of a sign-in has no token of
-- its own, and its app is its sign-in's.
UPDATE agents SET token_hash = NULL WHERE sign_in IS NOT NULL;
ALTER TABLE agents DROP COLUMN app;
