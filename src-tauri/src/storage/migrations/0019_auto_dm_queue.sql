-- Migration 19: Auto DM draft review queue (P3 PR1).
-- Hold suggested DM drafts for human edit + per-click confirm.
-- Nothing here sends to X; Send still goes through the publish ownership gate.

CREATE TABLE auto_dm_drafts (
    id TEXT PRIMARY KEY,
    profile_id TEXT NOT NULL REFERENCES profiles(id),
    recipient_handle TEXT NOT NULL,
    -- Why this draft is allowed: recipient asked first (DM or stated keyword reply).
    trigger_kind TEXT NOT NULL DEFAULT 'prior_ask'
        CHECK (trigger_kind IN ('prior_ask', 'keyword_reply')),
    trigger_note TEXT NOT NULL DEFAULT '',
    initial_text TEXT NOT NULL DEFAULT '',
    edited_text TEXT NOT NULL DEFAULT '',
    -- draft | discarded | sending | confirmed | sent | failed
    status TEXT NOT NULL DEFAULT 'draft'
        CHECK (status IN ('draft', 'discarded', 'sending', 'confirmed', 'sent', 'failed')),
    user_approved_at TEXT,
    sent_at TEXT,
    error_message TEXT,
    created_at TEXT NOT NULL
);

CREATE INDEX idx_auto_dm_drafts_profile_status
    ON auto_dm_drafts(profile_id, status, created_at DESC);

CREATE INDEX idx_auto_dm_drafts_sent_day
    ON auto_dm_drafts(profile_id, user_approved_at);
