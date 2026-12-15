CREATE TABLE publish_attempts (
    id TEXT PRIMARY KEY,
    profile_id TEXT NOT NULL REFERENCES profiles(id),
    draft_id TEXT NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('reply', 'quote', 'post')),
    target_handle TEXT NOT NULL DEFAULT '',
    target_post_id TEXT NOT NULL DEFAULT '',
    body TEXT NOT NULL,
    text_known INTEGER NOT NULL DEFAULT 1,
    account TEXT,
    clicked_at TEXT NOT NULL,
    outcome TEXT NOT NULL DEFAULT 'unknown' CHECK (outcome IN ('unknown', 'on_x', 'not_on_x', 'no_click')),
    url TEXT
);

CREATE INDEX idx_publish_attempts_draft ON publish_attempts(draft_id, outcome);
CREATE INDEX idx_publish_attempts_open ON publish_attempts(profile_id, outcome, clicked_at);

INSERT INTO publish_attempts (id, profile_id, draft_id, kind, target_handle, target_post_id, body, text_known, clicked_at, outcome)
SELECT lower(hex(randomblob(16))), d.profile_id, d.id, d.draft_kind, o.author_handle, o.platform_post_id, d.edited_text, 0,
       COALESCE((SELECT MIN(l.created_at) FROM publish_audit_log l WHERE l.target_draft_id = d.id), d.user_approved_at, d.created_at),
       CASE WHEN s.status = 'done' THEN 'on_x' ELSE 'unknown' END
FROM reply_drafts d
JOIN observed_posts o ON o.id = d.observed_post_id
LEFT JOIN draft_steps s ON s.draft_id = d.id AND s.action = d.draft_kind
WHERE d.draft_kind IN ('reply', 'quote')
  AND d.edited_text <> ''
  AND d.status IN ('queued_for_publish', 'publishing', 'failed', 'discarded')
  AND (d.status = 'publishing'
       OR s.status = 'uncertain'
       OR EXISTS (
           SELECT 1 FROM publish_audit_log l
           WHERE l.target_draft_id = d.id AND l.success = 0
             AND (l.error_message LIKE 'Not confirmed yet%'
                  OR l.error_message LIKE 'reply failed: stopped by the kill switch'
                  OR l.error_message LIKE 'reply failed: browser not connected'
                  OR l.error_message LIKE 'reply failed: timed out: %'
                  OR l.error_message LIKE 'reply failed: cdp error %'
                  OR l.error_message LIKE 'reply failed: io error: %'
                  OR l.error_message LIKE 'reply failed: script error: %'
                  OR l.error_message LIKE 'quote failed: stopped by the kill switch'
                  OR l.error_message LIKE 'quote failed: browser not connected'
                  OR l.error_message LIKE 'quote failed: timed out: %'
                  OR l.error_message LIKE 'quote failed: cdp error %'
                  OR l.error_message LIKE 'quote failed: io error: %'
                  OR l.error_message LIKE 'quote failed: script error: %'))
       OR (d.status IN ('failed', 'discarded')
           AND (d.error_message LIKE 'Not confirmed yet%'
                OR s.status = 'uncertain'
                OR (s.status = 'failed'
                    AND (s.detail IN ('stopped by the kill switch', 'browser not connected')
                         OR s.detail LIKE 'timed out: %'
                         OR s.detail LIKE 'cdp error %'
                         OR s.detail LIKE 'io error: %'
                         OR s.detail LIKE 'script error: %')))));

UPDATE reply_drafts SET status = 'publishing'
WHERE status = 'failed' AND id IN (SELECT draft_id FROM publish_attempts);

INSERT INTO publish_attempts (id, profile_id, draft_id, kind, body, text_known, clicked_at)
SELECT lower(hex(randomblob(16))), d.profile_id, d.id, 'post', d.edited_text, 0,
       COALESCE((SELECT MIN(l.created_at) FROM publish_audit_log l WHERE l.target_draft_id = d.id), d.user_approved_at, d.created_at)
FROM ogc_drafts d
WHERE d.status IN ('publishing', 'unconfirmed')
   OR (d.status IN ('draft', 'failed', 'discarded') AND d.user_approved_at IS NOT NULL AND EXISTS (
           SELECT 1 FROM publish_audit_log l
           WHERE l.target_draft_id = d.id AND l.success = 0
             AND (l.error_message LIKE 'Not confirmed yet%'
                  OR l.error_message = 'browser not connected'
                  OR l.error_message LIKE 'timed out: %'
                  OR l.error_message LIKE 'cdp error %'
                  OR l.error_message LIKE 'io error: %'
                  OR l.error_message LIKE 'script error: %')))
   OR (d.status IN ('failed', 'discarded')
       AND (d.error_message LIKE 'Not confirmed yet%'
            OR d.error_message = 'browser not connected'
            OR d.error_message LIKE 'timed out: %'
            OR d.error_message LIKE 'cdp error %'
            OR d.error_message LIKE 'io error: %'
            OR d.error_message LIKE 'script error: %'));

UPDATE ogc_drafts SET status = 'unconfirmed', error_message = 'Not confirmed yet'
WHERE status IN ('draft', 'failed') AND id IN (SELECT draft_id FROM publish_attempts WHERE kind = 'post');
