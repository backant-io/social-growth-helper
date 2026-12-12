-- Migration 18: Growth hacking > Library (Viral Tweets Library PR1). Additive only.

-- High-performing posts the user saved from keyword / @handle search for Compose fodder.
-- Read-only discovery; never posts. Dedup key is (profile_id, post_id).
CREATE TABLE viral_library_items (
    id TEXT PRIMARY KEY,
    profile_id TEXT NOT NULL REFERENCES profiles(id),
    post_id TEXT NOT NULL,
    handle TEXT NOT NULL,
    text TEXT NOT NULL DEFAULT '',
    metrics_json TEXT NOT NULL DEFAULT '{}',
    niches_json TEXT NOT NULL DEFAULT '[]',
    saved_at TEXT NOT NULL,
    source_query TEXT NOT NULL DEFAULT '',
    author_name TEXT NOT NULL DEFAULT '',
    avatar_url TEXT,
    posted_at TEXT,
    UNIQUE (profile_id, post_id)
);
CREATE INDEX idx_viral_library_saved ON viral_library_items(profile_id, saved_at DESC);

-- Library search page loads (Top+Latest or profile+/with_replies = 2 units each), so caps hold across restarts.
CREATE TABLE library_read_log (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    profile_id TEXT NOT NULL REFERENCES profiles(id),
    at INTEGER NOT NULL,
    units INTEGER NOT NULL,
    attended INTEGER NOT NULL,
    query TEXT NOT NULL DEFAULT ''
);
CREATE INDEX idx_library_read_log ON library_read_log(profile_id, at);
