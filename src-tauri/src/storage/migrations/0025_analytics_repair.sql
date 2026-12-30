-- Migration 25: repairs analytics that older versions stored wrong.

-- X keeps impressions, clicks and visits in `grid_metrics[{metric_type, metric_value}]`. Older versions did not
-- read that list, so the values are empty although the stored answer of X has them.
CREATE TEMP TABLE grid_values AS
SELECT
    s.id AS snapshot_id,
    replace(lower(json_extract(node.value, '$.metric_type')), '_', '') AS kind,
    CAST(json_extract(node.value, '$.metric_value') AS INTEGER) AS amount
FROM analytics_snapshots s
JOIN json_tree(CASE WHEN json_valid(s.raw_json) THEN s.raw_json ELSE '{}' END) node
WHERE s.scope = 'post'
  AND s.raw_json LIKE '%metric_type%'
  AND node.type = 'object'
  AND json_type(node.value, '$.metric_type') = 'text'
  AND CAST(json_extract(node.value, '$.metric_value') AS TEXT) GLOB '[0-9]*'
  AND CAST(json_extract(node.value, '$.metric_value') AS TEXT) NOT GLOB '*[^0-9.]*';

CREATE INDEX temp.idx_grid_values ON grid_values(snapshot_id, kind);

UPDATE analytics_snapshots
SET impressions = COALESCE(impressions, (
        SELECT g.amount FROM grid_values g WHERE g.snapshot_id = analytics_snapshots.id AND g.kind = 'impressions')),
    profile_visits = COALESCE(profile_visits, (
        SELECT g.amount FROM grid_values g WHERE g.snapshot_id = analytics_snapshots.id
          AND g.kind IN ('profilevisits', 'profileclicks', 'userprofileclicks'))),
    link_clicks = COALESCE(link_clicks, (
        SELECT g.amount FROM grid_values g WHERE g.snapshot_id = analytics_snapshots.id
          AND g.kind IN ('linkclicks', 'urlclicks', 'urllinkclicks')))
WHERE id IN (SELECT snapshot_id FROM grid_values);

UPDATE analytics_snapshots
SET engagement_rate = ROUND(100.0 * COALESCE(
        (SELECT g.amount FROM grid_values g WHERE g.snapshot_id = analytics_snapshots.id AND g.kind = 'engagements'),
        COALESCE(likes, 0) + COALESCE(replies, 0) + COALESCE(reposts, 0) + COALESCE(bookmarks, 0)
    ) / impressions, 2)
WHERE engagement_rate IS NULL
  AND impressions > 0
  AND id IN (SELECT snapshot_id FROM grid_values);

DROP TABLE grid_values;

-- A profile page has no visits and clicks. Its readings keep the last known values, so that they stay visible.
UPDATE analytics_snapshots
SET profile_visits = COALESCE(profile_visits, (
        SELECT e.profile_visits FROM analytics_snapshots e
        WHERE e.profile_id = analytics_snapshots.profile_id AND e.platform_post_id = analytics_snapshots.platform_post_id
          AND e.captured_at < analytics_snapshots.captured_at AND e.profile_visits IS NOT NULL
        ORDER BY e.captured_at DESC LIMIT 1)),
    link_clicks = COALESCE(link_clicks, (
        SELECT e.link_clicks FROM analytics_snapshots e
        WHERE e.profile_id = analytics_snapshots.profile_id AND e.platform_post_id = analytics_snapshots.platform_post_id
          AND e.captured_at < analytics_snapshots.captured_at AND e.link_clicks IS NOT NULL
        ORDER BY e.captured_at DESC LIMIT 1))
WHERE scope = 'post' AND platform_post_id IS NOT NULL;

-- The account page of X shows the verified followers. Older versions stored that number as all followers,
-- but not when the page also had a card with the label `Followers`.
UPDATE analytics_period_snapshots
SET followers_total = NULL
WHERE raw_json LIKE '%verified followers%'
  AND COALESCE(CASE WHEN json_valid(raw_json) THEN json_extract(raw_json, '$.labeledMetrics.followers') END, '') NOT GLOB '*[0-9]*';

-- Three missing analytics pages ended the tracking of posts that are on X. The next read decides again.
UPDATE analytics_sync_state
SET retired = 0, missing_count = 0, next_due_at = 0
WHERE retired = 1 AND missing_count >= 3;

-- Stored charts get the labels of the current starter dashboard.
CREATE TEMP TABLE new_labels (old_title TEXT PRIMARY KEY, title TEXT NOT NULL, subtitle TEXT NOT NULL);
INSERT INTO new_labels (old_title, title, subtitle) VALUES
    ('Follower Delta', 'Follower Change', 'Followers gained or lost in this period'),
    ('OGC Published', 'Posts Published', 'Your own posts'),
    ('Impressions Trend by Model', 'Impressions Trend by Model', 'Impressions of each day by AI model'),
    ('Claude vs Grok Performance', 'Claude vs Grok Performance', 'Average impressions, engagement and edits'),
    ('Reply Timing × Target Tier', 'Reply Time and Author Size', 'Average impressions by age of the post and followers of its author'),
    ('Reply Timing × Author Tier', 'Reply Time and Author Size', 'Average impressions by age of the post and followers of its author'),
    ('By Action Bundle & Kind', 'Results by Post Type', 'Average impressions of replies, quotes and posts'),
    ('Performance by Action Bundle', 'Results by Post Type', 'Average impressions of replies, quotes and posts'),
    ('Engagement Funnel by Action', 'Impressions by Post Type', 'Impressions of replies, quotes and posts'),
    ('OGC Performance by Viral Format', 'Posts by Template', 'Which templates work best'),
    ('Performance by Viral Format', 'Posts by Template', 'Which templates work best'),
    ('Edit Distance vs Impressions', 'Your Edits and Impressions', 'Each dot is one post');

UPDATE dashboard_widgets
SET spec_json = (
        SELECT json_set(spec_json, '$.title', l.title, '$.options.subtitle', l.subtitle)
        FROM new_labels l WHERE l.old_title = dashboard_widgets.title)
WHERE title IN (SELECT old_title FROM new_labels) AND json_valid(spec_json);

UPDATE dashboard_widgets
SET title = (SELECT l.title FROM new_labels l WHERE l.old_title = dashboard_widgets.title)
WHERE title IN (SELECT old_title FROM new_labels);

DROP TABLE new_labels;

UPDATE dashboard_widgets
SET spec_json = json_set(
        spec_json,
        '$.title', replace(json_extract(spec_json, '$.title'), 'OGC', 'Post'),
        '$.options.subtitle', replace(json_extract(spec_json, '$.options.subtitle'), 'OGC', 'Post'))
WHERE json_valid(spec_json) AND spec_json LIKE '%OGC%';

UPDATE dashboard_widgets SET title = replace(title, 'OGC', 'Post') WHERE title LIKE '%OGC%';
