-- Creator drafts: pin unfinished posts to save / resume later.
-- Nothing here posts to X — Publish / confirm remains the only write path.

CREATE TABLE ogc_compose_saves (
    id TEXT PRIMARY KEY,
    profile_id TEXT NOT NULL REFERENCES profiles(id),
    draft_id TEXT NOT NULL REFERENCES ogc_drafts(id) ON DELETE CASCADE,
    -- Compose context restored on resume (template + topic).
    format_id TEXT,
    topic TEXT NOT NULL DEFAULT '',
    updated_at TEXT NOT NULL,
    created_at TEXT NOT NULL,
    UNIQUE (profile_id, draft_id)
);

CREATE INDEX idx_ogc_compose_saves_order
    ON ogc_compose_saves (profile_id, updated_at DESC, created_at DESC);
