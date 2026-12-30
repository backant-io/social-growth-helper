-- Migration 28: a value that the app does not know is NULL in each view, never 0.
-- The last known value of a counter stays when a later reading does not have it. A quote is its own post type, and
-- a later part of a thread is not a post of its own. The totals of X say which days they cover.
-- The change of the followers comes from the stored readings, as before, but an old total of X does not hide a newer reading.
-- `v_analytics_winners_flops` has only the posts to compare: `sandbox.rs` ranks them for the selected days.
-- Pure view-only DDL so `views::ensure_views` can apply this file too.

DROP VIEW IF EXISTS v_analytics_winners_flops;
DROP VIEW IF EXISTS v_analytics_by_format;
DROP VIEW IF EXISTS v_analytics_by_action;
DROP VIEW IF EXISTS v_analytics_timing_tier;
DROP VIEW IF EXISTS v_analytics_by_model;
DROP VIEW IF EXISTS v_analytics_time_series;
DROP VIEW IF EXISTS v_analytics_snapshot_history;
DROP VIEW IF EXISTS v_analytics_post_performance;
DROP VIEW IF EXISTS v_analytics_account_overview;

CREATE VIEW v_analytics_account_overview AS
WITH windows(period_days) AS (VALUES (7), (30)),
latest_period AS (
    SELECT
        ps.*,
        COALESCE(ps.follower_delta, ps.new_follows - ps.unfollows) AS x_delta,
        CASE WHEN lower(ps.period_label) IN ('4w', '4 weeks', '28d', '28 days', 'last 28 days') THEN 28 ELSE ps.period_days END AS covered_days,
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
    JOIN readings base
        ON base.profile_id = last.profile_id
        AND julianday(base.captured_at) >= julianday(last.captured_at) - w.period_days - 1
    WHERE last.rn = 1
),
change AS (
    SELECT
        profile_id,
        period_days,
        followers_total,
        captured_at,
        CASE WHEN base_at < captured_at THEN followers_total - base_total END AS follower_delta,
        CASE WHEN base_at < captured_at THEN base_at END AS followers_since,
        julianday(base_at) <= julianday(captured_at) - period_days + 1 AS covers_window
    FROM history
    WHERE rn = 1
),
follower_change AS (
    SELECT
        c.*,
        c.follower_delta IS NOT NULL
            AND (c.covers_window OR lp.x_delta IS NULL OR julianday(lp.captured_at) < julianday(c.captured_at) - 1) AS beats_x
    FROM change c
    LEFT JOIN latest_period lp
        ON lp.profile_id = c.profile_id AND lp.period_days = c.period_days AND lp.rn = 1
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
    CASE WHEN c.beats_x THEN c.follower_delta ELSE lp.x_delta END AS follower_delta,
    CASE WHEN c.beats_x THEN c.followers_since END AS followers_since,
    CASE WHEN c.followers_total IS NULL THEN lp.captured_at ELSE c.captured_at END AS followers_at,
    strftime('%Y-%m-%dT%H:%M:%SZ', lp.captured_at, '-' || lp.covered_days || ' days') AS since,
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
LEFT JOIN follower_change c
    ON c.profile_id = a.profile_id AND c.period_days = a.period_days;

CREATE VIEW v_analytics_post_performance AS
WITH ranked_snaps AS (
    SELECT
        s.*,
        ROW_NUMBER() OVER (
            PARTITION BY s.profile_id, s.platform_post_id
            ORDER BY s.captured_at DESC, s.id DESC
        ) AS rn
    FROM analytics_snapshots s
    WHERE s.scope = 'post' AND s.platform_post_id IS NOT NULL
),
latest_snaps AS (
    SELECT
        s.profile_id,
        s.platform_post_id,
        s.draft_kind,
        s.draft_id,
        s.captured_at,
        s.age_hours,
        s.raw_json,
        COALESCE(s.impressions, (
            SELECT e.impressions FROM analytics_snapshots e
            WHERE e.profile_id = s.profile_id AND e.platform_post_id = s.platform_post_id AND e.impressions IS NOT NULL
            ORDER BY e.captured_at DESC, e.id DESC LIMIT 1)) AS impressions,
        COALESCE(s.likes, (
            SELECT e.likes FROM analytics_snapshots e
            WHERE e.profile_id = s.profile_id AND e.platform_post_id = s.platform_post_id AND e.likes IS NOT NULL
            ORDER BY e.captured_at DESC, e.id DESC LIMIT 1)) AS likes,
        COALESCE(s.replies, (
            SELECT e.replies FROM analytics_snapshots e
            WHERE e.profile_id = s.profile_id AND e.platform_post_id = s.platform_post_id AND e.replies IS NOT NULL
            ORDER BY e.captured_at DESC, e.id DESC LIMIT 1)) AS replies,
        COALESCE(s.reposts, (
            SELECT e.reposts FROM analytics_snapshots e
            WHERE e.profile_id = s.profile_id AND e.platform_post_id = s.platform_post_id AND e.reposts IS NOT NULL
            ORDER BY e.captured_at DESC, e.id DESC LIMIT 1)) AS reposts,
        COALESCE(s.bookmarks, (
            SELECT e.bookmarks FROM analytics_snapshots e
            WHERE e.profile_id = s.profile_id AND e.platform_post_id = s.platform_post_id AND e.bookmarks IS NOT NULL
            ORDER BY e.captured_at DESC, e.id DESC LIMIT 1)) AS bookmarks,
        COALESCE(s.profile_visits, (
            SELECT e.profile_visits FROM analytics_snapshots e
            WHERE e.profile_id = s.profile_id AND e.platform_post_id = s.platform_post_id AND e.profile_visits IS NOT NULL
            ORDER BY e.captured_at DESC, e.id DESC LIMIT 1)) AS profile_visits,
        COALESCE(s.link_clicks, (
            SELECT e.link_clicks FROM analytics_snapshots e
            WHERE e.profile_id = s.profile_id AND e.platform_post_id = s.platform_post_id AND e.link_clicks IS NOT NULL
            ORDER BY e.captured_at DESC, e.id DESC LIMIT 1)) AS link_clicks,
        COALESCE(s.engagement_rate, (
            SELECT e.engagement_rate FROM analytics_snapshots e
            WHERE e.profile_id = s.profile_id AND e.platform_post_id = s.platform_post_id AND e.engagement_rate IS NOT NULL
            ORDER BY e.captured_at DESC, e.id DESC LIMIT 1)) AS engagement_rate
    FROM ranked_snaps s
    WHERE s.rn = 1
),
thread_parts AS (
    SELECT DISTINCT draft_id
    FROM publish_attempts
    WHERE kind = 'post' AND outcome = 'on_x' AND target_post_id <> ''
),
synced_base AS (
    SELECT
        ls.profile_id,
        ls.platform_post_id,
        CASE
            WHEN od.id IN (SELECT draft_id FROM thread_parts) THEN 'thread_part'
            WHEN ls.draft_kind IS NOT NULL THEN ls.draft_kind
            WHEN rd.id IS NOT NULL THEN rd.draft_kind
            WHEN od.id IS NOT NULL THEN 'ogc'
            ELSE 'external'
        END AS draft_kind,
        COALESCE(ls.draft_id, rd.id, od.id) AS draft_id,
        ls.captured_at,
        COALESCE(
            rd.published_at,
            od.published_at,
            NULLIF(json_extract(ls.raw_json, '$.postedAt'), ''),
            ls.captured_at
        ) AS published_at,
        substr(
            COALESCE(
                rd.published_at,
                od.published_at,
                NULLIF(json_extract(ls.raw_json, '$.postedAt'), ''),
                ls.captured_at
            ),
            1,
            10
        ) AS day,
        strftime(
            '%Y-W%W',
            COALESCE(
                rd.published_at,
                od.published_at,
                NULLIF(json_extract(ls.raw_json, '$.postedAt'), ''),
                ls.captured_at
            )
        ) AS week,
        ROUND(ls.age_hours, 2) AS age_hours,
        COALESCE(
            rd.edited_text,
            od.edited_text,
            json_extract(ls.raw_json, '$.text'),
            ''
        ) AS post_text,
        COALESCE(op.text, '') AS context_text,
        COALESCE(op.author_handle, '') AS context_author,
        COALESCE(rd.model_used, od.model_used, 'external') AS model_used,
        CASE
            WHEN lower(COALESCE(rd.model_used, od.model_used, '')) LIKE '%claude%'
              OR lower(COALESCE(rd.model_used, od.model_used, '')) LIKE '%sonnet%'
              OR lower(COALESCE(rd.model_used, od.model_used, '')) LIKE '%opus%'
              OR lower(COALESCE(rd.model_used, od.model_used, '')) LIKE '%haiku%' THEN 'Claude'
            WHEN lower(COALESCE(rd.model_used, od.model_used, '')) LIKE '%grok%'
              OR lower(COALESCE(rd.model_used, od.model_used, '')) LIKE '%xai%' THEN 'Grok'
            WHEN COALESCE(ls.draft_kind, '') = 'external' OR (rd.id IS NULL AND od.id IS NULL) THEN 'External'
            ELSE 'Other'
        END AS model_family,
        CASE
            WHEN od.id IN (SELECT draft_id FROM thread_parts) THEN 'thread_part'
            WHEN od.id IS NOT NULL THEN 'ogc'
            WHEN rd.id IS NULL THEN 'external'
            WHEN rd.draft_kind = 'quote' THEN 'quote'
            WHEN rd.actions_json LIKE '%like%' AND rd.actions_json LIKE '%reply%' THEN 'like+reply'
            WHEN rd.actions_json LIKE '%quote%' THEN 'quote'
            WHEN rd.actions_json LIKE '%reply%' THEN 'reply-only'
            ELSE 'other'
        END AS actions_bundle,
        od.viral_format_id AS viral_format_id,
        COALESCE(vf.name, 'None') AS viral_format_name,
        COALESCE(vf.archetype, 'none') AS archetype,
        vf.observed_win_rate AS observed_win_rate,
        vf.personal_win_rate AS personal_win_rate,
        COALESCE(rd.edit_distance, od.edit_distance) AS edit_distance,
        CASE
            WHEN rd.published_at IS NOT NULL AND op.posted_at IS NOT NULL
            THEN ROUND((julianday(rd.published_at) - julianday(op.posted_at)) * 1440.0, 1)
            ELSE NULL
        END AS reply_delay_minutes,
        op.author_followers AS author_followers,
        ls.impressions,
        ls.likes,
        ls.replies,
        ls.reposts,
        ls.bookmarks,
        ls.profile_visits,
        ls.link_clicks,
        ROUND(
            CASE
                WHEN ls.impressions = 0 THEN NULL
                ELSE COALESCE(
                    ls.engagement_rate,
                    (ls.likes + ls.replies + ls.reposts + COALESCE(ls.bookmarks, 0)) * 100.0 / ls.impressions)
            END,
            2
        ) AS engagement_rate,
        CASE
            WHEN COALESCE(ls.draft_kind, '') = 'external' OR (rd.id IS NULL AND od.id IS NULL) THEN 1
            ELSE 0
        END AS is_external
    FROM latest_snaps ls
    LEFT JOIN reply_drafts rd
        ON rd.profile_id = ls.profile_id
        AND (
            rd.id = ls.draft_id
            OR rd.published_post_id = ls.platform_post_id
            OR (rd.published_url IS NOT NULL AND rd.published_url LIKE '%/status/' || ls.platform_post_id || '%')
        )
    LEFT JOIN ogc_drafts od
        ON od.profile_id = ls.profile_id
        AND (
            od.id = ls.draft_id
            OR od.published_post_id = ls.platform_post_id
            OR (od.published_url IS NOT NULL AND od.published_url LIKE '%/status/' || ls.platform_post_id || '%')
        )
    LEFT JOIN observed_posts op
        ON op.id = rd.observed_post_id
    LEFT JOIN viral_formats vf
        ON vf.id = od.viral_format_id
),
unsynced_replies AS (
    SELECT
        rd.profile_id,
        COALESCE(NULLIF(rd.published_post_id, ''), 'draft:' || rd.id) AS platform_post_id,
        rd.draft_kind AS draft_kind,
        rd.id AS draft_id,
        COALESCE(rd.published_at, rd.created_at) AS captured_at,
        COALESCE(rd.published_at, rd.created_at) AS published_at,
        substr(COALESCE(rd.published_at, rd.created_at), 1, 10) AS day,
        strftime('%Y-W%W', COALESCE(rd.published_at, rd.created_at)) AS week,
        NULL AS age_hours,
        COALESCE(rd.edited_text, '') AS post_text,
        COALESCE(op.text, '') AS context_text,
        COALESCE(op.author_handle, '') AS context_author,
        COALESCE(rd.model_used, 'other') AS model_used,
        CASE
            WHEN lower(COALESCE(rd.model_used, '')) LIKE '%claude%'
              OR lower(COALESCE(rd.model_used, '')) LIKE '%sonnet%'
              OR lower(COALESCE(rd.model_used, '')) LIKE '%opus%'
              OR lower(COALESCE(rd.model_used, '')) LIKE '%haiku%' THEN 'Claude'
            WHEN lower(COALESCE(rd.model_used, '')) LIKE '%grok%'
              OR lower(COALESCE(rd.model_used, '')) LIKE '%xai%' THEN 'Grok'
            ELSE 'Other'
        END AS model_family,
        CASE
            WHEN rd.draft_kind = 'quote' THEN 'quote'
            WHEN rd.actions_json LIKE '%like%' AND rd.actions_json LIKE '%reply%' THEN 'like+reply'
            WHEN rd.actions_json LIKE '%quote%' THEN 'quote'
            WHEN rd.actions_json LIKE '%reply%' THEN 'reply-only'
            ELSE 'other'
        END AS actions_bundle,
        NULL AS viral_format_id,
        'None' AS viral_format_name,
        'none' AS archetype,
        NULL AS observed_win_rate,
        NULL AS personal_win_rate,
        rd.edit_distance,
        CASE
            WHEN rd.published_at IS NOT NULL AND op.posted_at IS NOT NULL
            THEN ROUND((julianday(rd.published_at) - julianday(op.posted_at)) * 1440.0, 1)
            ELSE NULL
        END AS reply_delay_minutes,
        op.author_followers AS author_followers,
        NULL AS impressions,
        NULL AS likes,
        NULL AS replies,
        NULL AS reposts,
        NULL AS bookmarks,
        NULL AS profile_visits,
        NULL AS link_clicks,
        NULL AS engagement_rate,
        0 AS is_external
    FROM reply_drafts rd
    LEFT JOIN observed_posts op
        ON op.id = rd.observed_post_id
    WHERE rd.status = 'published'
      AND NOT EXISTS (
          SELECT 1 FROM latest_snaps ls
          WHERE ls.profile_id = rd.profile_id
            AND (
                ls.draft_id = rd.id
                OR (rd.published_post_id IS NOT NULL AND ls.platform_post_id = rd.published_post_id)
                OR (rd.published_url IS NOT NULL AND rd.published_url LIKE '%/status/' || ls.platform_post_id || '%')
            )
      )
),
unsynced_ogc AS (
    SELECT
        od.profile_id,
        COALESCE(NULLIF(od.published_post_id, ''), 'draft:' || od.id) AS platform_post_id,
        CASE WHEN od.id IN (SELECT draft_id FROM thread_parts) THEN 'thread_part' ELSE 'ogc' END AS draft_kind,
        od.id AS draft_id,
        COALESCE(od.published_at, od.created_at) AS captured_at,
        COALESCE(od.published_at, od.created_at) AS published_at,
        substr(COALESCE(od.published_at, od.created_at), 1, 10) AS day,
        strftime('%Y-W%W', COALESCE(od.published_at, od.created_at)) AS week,
        NULL AS age_hours,
        COALESCE(od.edited_text, '') AS post_text,
        '' AS context_text,
        '' AS context_author,
        COALESCE(od.model_used, 'other') AS model_used,
        CASE
            WHEN lower(COALESCE(od.model_used, '')) LIKE '%claude%'
              OR lower(COALESCE(od.model_used, '')) LIKE '%sonnet%'
              OR lower(COALESCE(od.model_used, '')) LIKE '%opus%'
              OR lower(COALESCE(od.model_used, '')) LIKE '%haiku%' THEN 'Claude'
            WHEN lower(COALESCE(od.model_used, '')) LIKE '%grok%'
              OR lower(COALESCE(od.model_used, '')) LIKE '%xai%' THEN 'Grok'
            ELSE 'Other'
        END AS model_family,
        CASE WHEN od.id IN (SELECT draft_id FROM thread_parts) THEN 'thread_part' ELSE 'ogc' END AS actions_bundle,
        od.viral_format_id AS viral_format_id,
        COALESCE(vf.name, 'None') AS viral_format_name,
        COALESCE(vf.archetype, 'none') AS archetype,
        vf.observed_win_rate AS observed_win_rate,
        vf.personal_win_rate AS personal_win_rate,
        od.edit_distance,
        NULL AS reply_delay_minutes,
        NULL AS author_followers,
        NULL AS impressions,
        NULL AS likes,
        NULL AS replies,
        NULL AS reposts,
        NULL AS bookmarks,
        NULL AS profile_visits,
        NULL AS link_clicks,
        NULL AS engagement_rate,
        0 AS is_external
    FROM ogc_drafts od
    LEFT JOIN viral_formats vf
        ON vf.id = od.viral_format_id
    WHERE od.status = 'published'
      AND NOT EXISTS (
          SELECT 1 FROM latest_snaps ls
          WHERE ls.profile_id = od.profile_id
            AND (
                ls.draft_id = od.id
                OR (od.published_post_id IS NOT NULL AND ls.platform_post_id = od.published_post_id)
                OR (od.published_url IS NOT NULL AND od.published_url LIKE '%/status/' || ls.platform_post_id || '%')
            )
      )
),
base AS (
    SELECT * FROM synced_base
    UNION ALL
    SELECT * FROM unsynced_replies
    UNION ALL
    SELECT * FROM unsynced_ogc
)
SELECT
    profile_id,
    platform_post_id,
    draft_kind,
    draft_id,
    captured_at,
    published_at,
    day,
    week,
    age_hours,
    post_text,
    context_text,
    context_author,
    model_used,
    model_family,
    actions_bundle,
    viral_format_id,
    viral_format_name,
    archetype,
    observed_win_rate,
    personal_win_rate,
    edit_distance,
    reply_delay_minutes,
    CASE
        WHEN reply_delay_minutes IS NULL THEN 'unknown'
        WHEN reply_delay_minutes < 15.0 THEN '<15m'
        WHEN reply_delay_minutes < 60.0 THEN '15-60m'
        WHEN reply_delay_minutes < 180.0 THEN '1-3h'
        ELSE '>3h'
    END AS timing_bucket,
    author_followers,
    CASE
        WHEN author_followers IS NULL THEN 'unknown'
        WHEN author_followers < 1000 THEN '<1k'
        WHEN author_followers < 10000 THEN '1k-10k'
        WHEN author_followers < 100000 THEN '10k-100k'
        ELSE '100k+'
    END AS follower_tier,
    impressions,
    likes,
    replies,
    reposts,
    bookmarks,
    profile_visits,
    link_clicks,
    engagement_rate,
    is_external
FROM base;

CREATE VIEW v_analytics_time_series AS
SELECT
    profile_id,
    captured_at,
    published_at,
    day,
    week,
    draft_kind,
    model_family,
    impressions,
    likes,
    replies,
    reposts,
    bookmarks,
    engagement_rate,
    edit_distance,
    platform_post_id
FROM v_analytics_post_performance;

CREATE VIEW v_analytics_by_model AS
SELECT
    profile_id,
    captured_at,
    published_at,
    day,
    week,
    model_family,
    model_used,
    draft_kind,
    impressions,
    likes,
    replies,
    reposts,
    bookmarks,
    engagement_rate,
    edit_distance,
    platform_post_id
FROM v_analytics_post_performance
WHERE draft_kind <> 'thread_part';

CREATE VIEW v_analytics_timing_tier AS
SELECT
    profile_id,
    captured_at,
    published_at,
    day,
    timing_bucket,
    follower_tier,
    reply_delay_minutes,
    author_followers,
    draft_kind,
    model_family,
    impressions,
    engagement_rate,
    likes,
    replies,
    platform_post_id
FROM v_analytics_post_performance
WHERE draft_kind IN ('reply', 'quote');

CREATE VIEW v_analytics_by_action AS
SELECT
    profile_id,
    captured_at,
    published_at,
    day,
    draft_kind,
    actions_bundle,
    model_family,
    impressions,
    engagement_rate,
    likes,
    replies,
    reposts,
    bookmarks,
    edit_distance,
    platform_post_id
FROM v_analytics_post_performance;

CREATE VIEW v_analytics_by_format AS
SELECT
    profile_id,
    captured_at,
    published_at,
    day,
    viral_format_id,
    viral_format_name,
    archetype,
    model_family,
    impressions,
    engagement_rate,
    likes,
    replies,
    bookmarks,
    observed_win_rate,
    personal_win_rate,
    platform_post_id
FROM v_analytics_post_performance
WHERE draft_kind = 'ogc';

CREATE VIEW v_analytics_winners_flops AS
SELECT *
FROM v_analytics_post_performance
WHERE impressions IS NOT NULL AND draft_kind <> 'thread_part';

CREATE VIEW v_analytics_snapshot_history AS
SELECT
    profile_id,
    captured_at,
    substr(captured_at, 1, 10) AS day,
    platform_post_id,
    COALESCE(draft_kind, 'external') AS draft_kind,
    ROUND(age_hours, 2) AS age_hours,
    impressions,
    likes,
    replies,
    reposts,
    bookmarks,
    ROUND(engagement_rate, 2) AS engagement_rate
FROM analytics_snapshots
WHERE scope = 'post' AND platform_post_id IS NOT NULL;
