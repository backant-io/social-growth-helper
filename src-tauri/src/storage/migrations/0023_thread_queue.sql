-- Thread Delay (roadmap P2): mark queued drafts that belong to one thread so the
-- user-set gap applies between consecutive posts. Still never posts by itself —
-- Publish / confirm remains the only path that writes to X.

ALTER TABLE ogc_post_queue ADD COLUMN thread_id TEXT;
ALTER TABLE ogc_post_queue ADD COLUMN thread_index INTEGER;

CREATE INDEX idx_ogc_post_queue_thread
    ON ogc_post_queue (profile_id, thread_id, thread_index);
