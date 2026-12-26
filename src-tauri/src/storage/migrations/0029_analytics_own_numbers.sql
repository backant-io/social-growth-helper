-- Migration 29: repairs analytics that older versions stored wrong.

-- X shows the post above each reply and the reposts on a profile page. Older versions stored them as posts of the user.
DELETE FROM analytics_snapshots
WHERE scope = 'post' AND draft_id IS NULL
  AND EXISTS (
      SELECT 1 FROM profiles p
      WHERE p.id = analytics_snapshots.profile_id
        AND ltrim(p.handle, '@') <> ''
        AND lower(ltrim(p.handle, '@')) <> lower(CASE WHEN json_valid(raw_json) THEN json_extract(raw_json, '$.handle') END)
  );

-- Older versions calculated a rate and a follower change with 0 for each number that X did not give. The app shows a
-- stored result before its own, so these results go away. A result that X gave stays.
UPDATE analytics_snapshots
SET engagement_rate = NULL
WHERE scope = 'post'
  AND (impressions = 0
       OR ((likes IS NULL OR replies IS NULL OR reposts IS NULL)
           AND ABS(engagement_rate - 100.0 * (COALESCE(likes, 0) + COALESCE(replies, 0) + COALESCE(reposts, 0) + COALESCE(bookmarks, 0)) / impressions) < 0.0051));

UPDATE analytics_period_snapshots
SET engagement_rate = NULL
WHERE engagements IS NULL
  AND (impressions = 0
       OR ((likes IS NULL OR replies IS NULL OR reposts IS NULL)
           AND ABS(engagement_rate - 100.0 * (COALESCE(likes, 0) + COALESCE(replies, 0) + COALESCE(reposts, 0) + COALESCE(bookmarks, 0)) / impressions) < 0.0051));

UPDATE analytics_period_snapshots
SET follower_delta = NULL
WHERE unfollows IS NULL AND follower_delta = new_follows;

-- A chart follows the days of the page. Only a chart that the user asks for with its own days has a number here.
UPDATE dashboard_widgets
SET spec_json = json_set(spec_json, '$.window_days', NULL)
WHERE json_valid(spec_json);

-- A quote is a post on the profile, as on the page Today.
UPDATE dashboard_widgets
SET spec_json = json_set(
        spec_json, '$.filters[0].op', 'eq', '$.filters[0].value', 'reply',
        '$.options.subtitle', CASE title WHEN 'Replies Published' THEN 'Replies that you sent' ELSE 'Average impressions of one reply' END)
WHERE json_valid(spec_json)
  AND title IN ('Replies Published', 'Avg Impressions / Reply')
  AND json_extract(spec_json, '$.filters[0].column') = 'draft_kind'
  AND json_extract(spec_json, '$.filters[0].value') = '["reply","quote"]';

UPDATE dashboard_widgets
SET spec_json = json_set(spec_json, '$.filters[0].op', 'in', '$.filters[0].value', json('["ogc","quote"]'), '$.options.subtitle', 'Your own posts, quotes and threads')
WHERE json_valid(spec_json)
  AND title = 'Posts Published'
  AND json_extract(spec_json, '$.filters[0].column') = 'draft_kind'
  AND json_extract(spec_json, '$.filters[0].value') = 'ogc';

-- A trend has one row for each day and AI model. Its old limit was made for 30 days.
UPDATE dashboard_widgets
SET spec_json = json_set(spec_json, '$.limit', 1464)
WHERE json_valid(spec_json)
  AND json_extract(spec_json, '$.limit') = 120
  AND json_extract(spec_json, '$.group_by[0]') IN ('day', 'week');
