-- Migration 15: Creator > Growth hacking (First hour, Profiles). Additive only.

-- Our own fresh posts whose replies First hour watches. Registered when a Creator post publishes, or by link.
CREATE TABLE own_watched_posts (
    id TEXT PRIMARY KEY,
    profile_id TEXT NOT NULL REFERENCES profiles(id),
    platform_post_id TEXT NOT NULL,
    handle TEXT NOT NULL,
    text TEXT NOT NULL DEFAULT '',
    published_at TEXT NOT NULL,
    source TEXT NOT NULL CHECK (source IN ('creator', 'manual')),
    last_checked_at TEXT,
    check_error TEXT,
    created_at TEXT NOT NULL,
    UNIQUE (profile_id, platform_post_id)
);

-- Replies by other people under a watched post. The reply itself is an `observed_posts` row with
-- feed_source 'own_thread', so the reply draft and publish pipeline is reused without touching the Scout queue.
CREATE TABLE first_hour_replies (
    id TEXT PRIMARY KEY,
    profile_id TEXT NOT NULL REFERENCES profiles(id),
    watched_post_id TEXT NOT NULL REFERENCES own_watched_posts(id),
    observed_post_id TEXT NOT NULL REFERENCES observed_posts(id),
    skipped INTEGER NOT NULL DEFAULT 0,
    first_seen_at TEXT NOT NULL,
    UNIQUE (watched_post_id, observed_post_id)
);
CREATE INDEX idx_first_hour_replies ON first_hour_replies(profile_id, watched_post_id);

-- Accounts suggested in Profiles and what the user did with each (watch, follow, not relevant).
CREATE TABLE profile_suggestions (
    profile_id TEXT NOT NULL REFERENCES profiles(id),
    handle TEXT NOT NULL COLLATE NOCASE,
    state TEXT NOT NULL CHECK (state IN ('dismissed', 'followed', 'unfollowed')),
    niche_key TEXT NOT NULL DEFAULT '',
    updated_at TEXT NOT NULL,
    PRIMARY KEY (profile_id, handle)
);

-- One stored profile read (recent posts and replies) per account, for ranking and the Learn from view.
CREATE TABLE profile_insights (
    profile_id TEXT NOT NULL REFERENCES profiles(id),
    handle TEXT NOT NULL COLLATE NOCASE,
    followers INTEGER,
    posts_json TEXT NOT NULL DEFAULT '[]',
    replies_json TEXT NOT NULL DEFAULT '[]',
    read_at TEXT NOT NULL,
    PRIMARY KEY (profile_id, handle)
);

-- Profile page loads (2 per read), so the Profiles sub-caps hold across restarts.
CREATE TABLE profile_read_log (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    profile_id TEXT NOT NULL REFERENCES profiles(id),
    at INTEGER NOT NULL,
    units INTEGER NOT NULL,
    attended INTEGER NOT NULL
);
CREATE INDEX idx_profile_read_log ON profile_read_log(profile_id, at);
