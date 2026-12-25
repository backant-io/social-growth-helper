-- Followers and their change come from the stored readings of the profile page, for 7 and 30 days.
-- The base is the reading nearest to the start of the window. The totals of X fill the other columns.
-- Pure view-only DDL so `views::ensure_views` can apply this file too.

DROP VIEW IF EXISTS v_analytics_account_overview;

CREATE VIEW v_analytics_account_overview AS
WITH windows(period_days) AS (VALUES (7), (30)),
latest_period AS (
    SELECT
        ps.*,
        ROW_NUMBER() OVER (
            PARTITION BY ps.profile_id, ps.period_days
            ORDER BY ps.captured_at DESC, ps.id DESC
        ) AS rn
    FROM analytics_period_snapshots ps
),
readings AS (
    SELECT
        s.profile_id,
        s.followers_total,
        s.captured_at,
        ROW_NUMBER() OVER (
            PARTITION BY s.profile_id
            ORDER BY s.captured_at DESC, s.id DESC
        ) AS rn
    FROM analytics_snapshots s
    WHERE s.scope = 'account' AND s.followers_total IS NOT NULL
),
history AS (
    SELECT
        last.profile_id,
        w.period_days,
        last.followers_total,
        last.captured_at,
        base.followers_total AS base_total,
        base.captured_at AS base_at,
        ROW_NUMBER() OVER (
            PARTITION BY last.profile_id, w.period_days
            ORDER BY ABS(julianday(last.captured_at) - w.period_days - julianday(base.captured_at)), base.captured_at
        ) AS rn
    FROM readings last
    JOIN windows w
    JOIN readings base ON base.profile_id = last.profile_id
    WHERE last.rn = 1
),
change AS (
    SELECT
        profile_id,
        period_days,
        followers_total,
        captured_at,
        CASE WHEN base_at < captured_at THEN followers_total - base_total END AS follower_delta,
        CASE WHEN base_at < captured_at THEN base_at END AS followers_since
    FROM history
    WHERE rn = 1
),
accounts AS (
    SELECT profile_id, period_days FROM latest_period
    UNION
    SELECT profile_id, period_days FROM change
)
SELECT
    a.profile_id,
    a.period_days,
    COALESCE(lp.period_label, CAST(a.period_days AS TEXT) || 'd') AS period_label,
    COALESCE(lp.captured_at, c.captured_at) AS captured_at,
    substr(COALESCE(lp.captured_at, c.captured_at), 1, 10) AS day,
    lp.impressions,
    lp.engagements,
    CASE
        WHEN lp.engagement_rate IS NOT NULL THEN ROUND(lp.engagement_rate, 2)
        WHEN lp.impressions > 0 AND lp.engagements IS NOT NULL THEN ROUND((lp.engagements * 100.0) / lp.impressions, 2)
    END AS engagement_rate,
    lp.profile_visits,
    COALESCE(c.followers_total, lp.followers_total) AS followers_total,
    COALESCE(c.follower_delta, lp.follower_delta, lp.new_follows - COALESCE(lp.unfollows, 0)) AS follower_delta,
    c.followers_since,
    lp.new_follows,
    lp.unfollows,
    lp.likes,
    lp.replies,
    lp.reposts,
    lp.bookmarks,
    COALESCE(lp.source, 'profile_header') AS source
FROM accounts a
LEFT JOIN latest_period lp
    ON lp.profile_id = a.profile_id AND lp.period_days = a.period_days AND lp.rn = 1
LEFT JOIN change c
    ON c.profile_id = a.profile_id AND c.period_days = a.period_days;
