-- Stronger post analytics PR1: expose per-post profile visits / link clicks on winners & flops.
DROP VIEW IF EXISTS v_analytics_winners_flops;

CREATE VIEW v_analytics_winners_flops AS
WITH ranked AS (
    SELECT
        p.*,
        ROW_NUMBER() OVER (PARTITION BY p.profile_id ORDER BY p.impressions DESC, p.engagement_rate DESC) AS rank_desc,
        ROW_NUMBER() OVER (PARTITION BY p.profile_id ORDER BY p.impressions ASC, p.engagement_rate ASC) AS rank_asc,
        COUNT(*) OVER (PARTITION BY p.profile_id) AS total_posts
    FROM v_analytics_post_performance p
    WHERE p.impressions IS NOT NULL
)
SELECT
    profile_id,
    captured_at,
    published_at,
    platform_post_id,
    CASE
        WHEN total_posts >= 2 AND rank_desc <= MAX(1, CAST((total_posts + 9) / 10 AS INTEGER)) THEN 'winner'
        WHEN total_posts >= 2 AND rank_asc <= MAX(1, CAST((total_posts + 9) / 10 AS INTEGER)) THEN 'flop'
        WHEN total_posts = 1 THEN 'winner'
        ELSE 'middle'
    END AS tier,
    rank_desc,
    total_posts,
    draft_kind,
    model_family,
    post_text,
    context_text,
    context_author,
    impressions,
    likes,
    replies,
    reposts,
    bookmarks,
    profile_visits,
    link_clicks,
    engagement_rate,
    edit_distance,
    is_external
FROM ranked;

-- Existing starter galleries keep old select_columns; append the new calm signals when missing.
UPDATE dashboard_widgets
SET spec_json = json_insert(spec_json, '$.select_columns[#]', 'profile_visits')
WHERE title = 'Winners & Flops Gallery'
  AND instr(spec_json, '"profile_visits"') = 0;

UPDATE dashboard_widgets
SET spec_json = json_insert(spec_json, '$.select_columns[#]', 'link_clicks')
WHERE title = 'Winners & Flops Gallery'
  AND instr(spec_json, '"link_clicks"') = 0;
