UPDATE publish_attempts SET outcome = 'on_x'
WHERE outcome = 'unknown'
  AND draft_id IN (SELECT id FROM reply_drafts WHERE status = 'unconfirmed' UNION ALL SELECT id FROM ogc_drafts WHERE status = 'unconfirmed');
UPDATE publish_attempts SET outcome = 'not_on_x' WHERE outcome = 'unknown';

UPDATE reply_drafts
SET status = 'published', error_message = NULL,
    published_at = COALESCE(published_at, (SELECT MAX(clicked_at) FROM publish_attempts WHERE draft_id = reply_drafts.id), created_at)
WHERE status = 'unconfirmed';

UPDATE ogc_drafts
SET status = 'published', error_message = NULL,
    published_at = COALESCE(published_at, (SELECT MAX(clicked_at) FROM publish_attempts WHERE draft_id = ogc_drafts.id), created_at)
WHERE status = 'unconfirmed';
