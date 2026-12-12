-- Creator post queue: hold drafts for "next" or a chosen time. Never posts by itself —
-- Publish / confirm remains the only path that writes to X.

CREATE TABLE ogc_post_queue (
    id TEXT PRIMARY KEY,
    profile_id TEXT NOT NULL REFERENCES profiles(id),
    draft_id TEXT NOT NULL REFERENCES ogc_drafts(id) ON DELETE CASCADE,
    -- NULL = next to post (manual order). Otherwise RFC3339 UTC the user picked.
    scheduled_for TEXT,
    position INTEGER NOT NULL,
    created_at TEXT NOT NULL,
    UNIQUE (profile_id, draft_id)
);

CREATE INDEX idx_ogc_post_queue_order
    ON ogc_post_queue (profile_id, scheduled_for ASC, position ASC, created_at ASC);
