-- Migration 27: Inbox, sent messages and viral posts that were lost.

-- Mentions and replies from X's mentions page. Replies under our watched posts stay in `first_hour_replies`;
-- the Inbox reads both. The post itself is an `observed_posts` row, so the reply drafts are the same.
CREATE TABLE inbox_items (
    observed_post_id TEXT PRIMARY KEY REFERENCES observed_posts(id),
    profile_id TEXT NOT NULL REFERENCES profiles(id),
    your_text TEXT,
    dismissed INTEGER NOT NULL DEFAULT 0,
    first_seen_at TEXT NOT NULL
);
CREATE INDEX idx_inbox_items ON inbox_items(profile_id, first_seen_at DESC);

-- The moment of the click on Send in X. With a value and no `sent_at`, X did not show the message yet.
ALTER TABLE auto_dm_drafts ADD COLUMN clicked_at TEXT;
-- How many messages with this text the chat had before the click. NULL: the chat showed no message at all.
ALTER TABLE auto_dm_drafts ADD COLUMN seen_before_click INTEGER;

-- Older versions stored the confirmation and sent nothing.
UPDATE auto_dm_drafts
SET status = 'failed', user_approved_at = NULL, error_message = 'Not sent. An older version of the app only stored your confirmation.'
WHERE status = 'confirmed';

-- A model that did not answer says nothing about the post, so these posts wait again.
UPDATE format_candidates
SET status = 'pending', error_message = NULL
WHERE status = 'failed' AND error_message LIKE 'model call failed:%';
