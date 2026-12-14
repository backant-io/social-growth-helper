//! What worked: our own published posts with mature stats, ranked by engagement depth per 1k
//! impressions (replies / bookmarks / reposts outweigh likes), normalized against our own median.
//! Surfaces the posts that worked and the ones that didn't, plus up to three plain-sentence patterns.
//! Reads SQLite only.

use super::profiles::hook_kind;
use crate::error::{AppError, AppResult};
use crate::formats::detect::PostMetrics;
use crate::formats::pipeline::{PostInput, PostSource};
use crate::learning::outcomes::{median, parse_ts, MATURE_AGE_HOURS, MIN_BASELINE_ITEMS};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;

const LIST_SIZE: usize = 5;
const WORKED_AT: f64 = 1.2;
const DIDNT_AT: f64 = 0.8;
const EARLY_BELOW: usize = 10;
const MIN_GROUP: usize = 2;

/// Same spirit as Research `Sample.weighted`: replies and saves beat likes; reposts still count.
fn depth_weighted(p: &OwnPost) -> f64 {
    5.0 * p.replies as f64 + p.reposts as f64 + 3.5 * p.bookmarks as f64 + 0.7 * p.likes as f64
}

/// Depth engagement per 1k impressions so reach alone cannot dominate the rank.
fn depth_per_1k(p: &OwnPost) -> Option<f64> {
    let impressions = p.impressions.filter(|&v| v > 0)?;
    Some(depth_weighted(p) * 1000.0 / impressions as f64)
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct OwnPost {
    pub platform_post_id: String,
    pub text: String,
    pub posted_at: Option<String>,
    pub url: String,
    pub template_id: Option<String>,
    pub template_name: Option<String>,
    /// First author the template was learned from, when it came from someone else's post.
    pub template_from: Option<String>,
    pub has_media: Option<bool>,
    pub answered_first_hour: Option<bool>,
    pub impressions: Option<i64>,
    pub likes: i64,
    pub replies: i64,
    pub reposts: i64,
    pub bookmarks: i64,
    pub mature: bool,
    pub score: Option<f64>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Pattern {
    pub text: String,
    /// The template a `Try this pattern` click should select, when the pattern is about one.
    pub template_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct WhatWorked {
    pub total_posts: usize,
    pub mature_posts: usize,
    pub early: bool,
    pub patterns: Vec<Pattern>,
    pub worked: Vec<OwnPost>,
    pub didnt: Vec<OwnPost>,
    pub latest_capture: Option<String>,
}

fn json_str(raw: &Option<String>, key: &str) -> Option<String> {
    raw.as_deref().and_then(|r| serde_json::from_str::<serde_json::Value>(r).ok()).and_then(|v| v.get(key).and_then(|x| x.as_str()).map(str::to_string))
}

fn first_hour_answered(conn: &Connection, profile_id: &str, post_id: &str) -> AppResult<Option<bool>> {
    let watched: Option<(String, String)> = conn
        .query_row("SELECT id, published_at FROM own_watched_posts WHERE profile_id = ?1 AND platform_post_id = ?2", params![profile_id, post_id], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?;
    let Some((wid, published_at)) = watched else { return Ok(None) };
    let Some(start) = parse_ts(&published_at) else { return Ok(None) };
    let mut st = conn.prepare(
        "SELECT d.published_at FROM first_hour_replies r JOIN reply_drafts d ON d.observed_post_id = r.observed_post_id
         WHERE r.watched_post_id = ?1 AND d.status = 'published' AND d.published_at IS NOT NULL",
    )?;
    let times: Vec<String> = st.query_map([wid], |r| r.get(0))?.collect::<Result<_, _>>()?;
    Ok(Some(times.iter().filter_map(|t| parse_ts(t)).any(|t| t - start <= super::first_hour::HOT_SECS)))
}

/// Every own post with stats, best snapshot each (mature first, then newest).
pub fn load(conn: &Connection, profile_id: &str) -> AppResult<(Vec<OwnPost>, Option<String>)> {
    let handle = crate::analytics::ingest::profile_handle(conn, profile_id)?.unwrap_or_default();
    let mut st = conn.prepare(
        "SELECT s.platform_post_id, s.draft_id, s.impressions, s.likes, s.replies, s.reposts, s.bookmarks, s.age_hours, s.raw_json, s.captured_at
         FROM analytics_snapshots s
         WHERE s.profile_id = ?1 AND s.scope = 'post' AND s.draft_kind IN ('ogc', 'external') AND s.platform_post_id IS NOT NULL
         ORDER BY s.platform_post_id, (COALESCE(s.age_hours, 0) >= ?2) DESC, s.captured_at DESC",
    )?;
    type Row = (String, Option<String>, Option<i64>, Option<i64>, Option<i64>, Option<i64>, Option<i64>, Option<f64>, Option<String>, String);
    let rows: Vec<Row> = st
        .query_map(params![profile_id, MATURE_AGE_HOURS], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?, r.get(8)?, r.get(9)?))
        })?
        .collect::<Result<_, _>>()?;
    let latest = rows.iter().map(|r| r.9.clone()).max();
    let mut out: Vec<OwnPost> = vec![];
    for (post_id, draft_id, impressions, likes, replies, reposts, bookmarks, age, raw, _) in rows {
        if out.last().is_some_and(|p| p.platform_post_id == post_id) {
            continue;
        }
        let ogc: Option<(String, Option<String>, String, Option<String>)> = match &draft_id {
            Some(d) => conn
                .query_row("SELECT edited_text, viral_format_id, media_paths_json, published_at FROM ogc_drafts WHERE id = ?1", [d], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
                .optional()?,
            None => None,
        };
        let text = ogc.as_ref().map(|o| o.0.clone()).or_else(|| json_str(&raw, "text")).unwrap_or_default();
        if text.trim().is_empty() {
            continue;
        }
        let template_id = ogc.as_ref().and_then(|o| o.1.clone());
        let (template_name, template_from) = match &template_id {
            Some(t) => conn
                .query_row("SELECT name, sources_json FROM viral_formats WHERE id = ?1", [t], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
                .optional()?
                .map(|(n, s)| {
                    let from = serde_json::from_str::<serde_json::Value>(&s)
                        .ok()
                        .and_then(|v| v.as_array().cloned())
                        .unwrap_or_default()
                        .iter()
                        .filter_map(|x| x.get("author").and_then(|a| a.as_str()).map(str::to_string))
                        .find(|a| !a.is_empty() && !a.eq_ignore_ascii_case(&handle));
                    (Some(n), from)
                })
                .unwrap_or((None, None)),
            None => (None, None),
        };
        let has_media = ogc.as_ref().map(|o| serde_json::from_str::<Vec<String>>(&o.2).map(|v| !v.is_empty()).unwrap_or(false));
        let posted_at = ogc.as_ref().and_then(|o| o.3.clone()).or_else(|| json_str(&raw, "postedAt"));
        out.push(OwnPost {
            url: crate::drafts::repo::post_url(&handle, &post_id),
            answered_first_hour: first_hour_answered(conn, profile_id, &post_id)?,
            platform_post_id: post_id,
            text,
            posted_at,
            template_id,
            template_name,
            template_from,
            has_media,
            impressions,
            likes: likes.unwrap_or(0),
            replies: replies.unwrap_or(0),
            reposts: reposts.unwrap_or(0),
            bookmarks: bookmarks.unwrap_or(0),
            mature: age.is_some_and(|a| a >= MATURE_AGE_HOURS) && impressions.is_some(),
            score: None,
        });
    }
    let mut base: Vec<f64> = out.iter().filter(|p| p.mature).filter_map(depth_per_1k).collect();
    if base.len() >= MIN_BASELINE_ITEMS {
        if let Some(m) = median(&mut base).filter(|m| *m > 0.0) {
            for p in out.iter_mut().filter(|p| p.mature) {
                p.score = depth_per_1k(p).map(|d| ((d / m) * 10.0).round() / 10.0);
            }
        }
    }
    Ok((out, latest))
}

fn mean(v: &[f64]) -> Option<f64> {
    (!v.is_empty()).then(|| v.iter().sum::<f64>() / v.len() as f64)
}

/// Mean score inside vs outside a group, when both sides have enough posts.
fn split<F: Fn(&OwnPost) -> Option<bool>>(posts: &[&OwnPost], f: F, value: impl Fn(&OwnPost) -> f64) -> Option<(f64, f64)> {
    let (mut a, mut b) = (vec![], vec![]);
    for p in posts {
        match f(p) {
            Some(true) => a.push(value(p)),
            Some(false) => b.push(value(p)),
            None => {}
        }
    }
    (a.len() >= MIN_GROUP && b.len() >= MIN_GROUP).then(|| (mean(&a).unwrap_or(0.0), mean(&b).unwrap_or(0.0)))
}

fn ratio(a: f64, b: f64) -> f64 {
    if b <= 0.0 {
        if a > 0.0 {
            f64::INFINITY
        } else {
            1.0
        }
    } else {
        a / b
    }
}

fn x(v: f64) -> String {
    format!("{:.1}x", v)
}

/// Deterministic buckets; a pattern needs a clear gap (30% or more) and enough posts on both sides.
pub fn patterns(posts: &[OwnPost]) -> Vec<Pattern> {
    let scored: Vec<&OwnPost> = posts.iter().filter(|p| p.score.is_some()).collect();
    let score = |p: &OwnPost| p.score.unwrap_or(0.0);
    let mut found: Vec<(f64, Pattern)> = vec![];
    let strength = |r: f64| if r >= 1.0 { r } else { 1.0 / r.max(0.01) };
    if let Some((a, b)) = split(&scored, |p| p.has_media, score) {
        let r = ratio(a, b);
        if strength(r) >= 1.3 {
            let text = if r > 1.0 { format!("Posts with media reached {} your usual.", x(a)) } else { "Text-only posts did better than posts with media.".into() };
            found.push((strength(r), Pattern { text, template_id: None }));
        }
    }
    // Same gap rules as media/hooks — own posts with a URL vs without (scout-style has_url).
    if let Some((a, b)) = split(&scored, |p| Some(crate::scout::outlier::has_url(&p.text)), score) {
        let r = ratio(a, b);
        if strength(r) >= 1.3 {
            let text = if r > 1.0 { "Posts with links did better than posts without.".into() } else { "Posts with links did worse than posts without.".into() };
            found.push((strength(r), Pattern { text, template_id: None }));
        }
    }
    // Same gap rules — Scout open-loop cues (lesson / framework / ask / hot take) vs posts without.
    if let Some((a, b)) = split(&scored, |p| Some(crate::scout::outlier::has_open_loop_cue(&p.text)), score) {
        let r = ratio(a, b);
        if strength(r) >= 1.3 {
            let text = if r > 1.0 {
                "Posts with open-loop cues did better than posts without.".into()
            } else {
                "Posts with open-loop cues did worse than posts without.".into()
            };
            found.push((strength(r), Pattern { text, template_id: None }));
        }
    }
    // Same gap rules — own posts with a hashtag vs without (scout-style hashtag_count).
    if let Some((a, b)) = split(&scored, |p| Some(crate::scout::outlier::hashtag_count(&p.text) > 0), score) {
        let r = ratio(a, b);
        if strength(r) >= 1.3 {
            let text = if r > 1.0 {
                "Posts with hashtags did better than posts without.".into()
            } else {
                "Posts with hashtags did worse than posts without.".into()
            };
            found.push((strength(r), Pattern { text, template_id: None }));
        }
    }
    // Same gap rules — own posts with emoji vs without (learning textdiff emoji_count).
    if let Some((a, b)) = split(&scored, |p| Some(crate::learning::textdiff::emoji_count(&p.text) > 0), score) {
        let r = ratio(a, b);
        if strength(r) >= 1.3 {
            let text = if r > 1.0 {
                "Posts with emoji did better than posts without.".into()
            } else {
                "Posts with emoji did worse than posts without.".into()
            };
            found.push((strength(r), Pattern { text, template_id: None }));
        }
    }
    // Same gap rules — Scout engagement-ask bait vs posts without (Research Avoid-now language).
    if let Some((a, b)) = split(&scored, |p| Some(crate::scout::outlier::is_engagement_bait(&p.text)), score) {
        let r = ratio(a, b);
        if strength(r) >= 1.3 {
            let text = if r > 1.0 {
                "Engagement-ask posts did better than posts without.".into()
            } else {
                "Engagement-ask posts did worse than posts without.".into()
            };
            found.push((strength(r), Pattern { text, template_id: None }));
        }
    }
    // Same gap rules — Scout hashtag stuffing (≥3 tags) vs posts without (distinct from any-hashtag bucket).
    if let Some((a, b)) = split(&scored, |p| Some(crate::scout::outlier::is_hashtag_stuffing(&p.text)), score) {
        let r = ratio(a, b);
        if strength(r) >= 1.3 {
            let text = if r > 1.0 {
                "Posts with three or more hashtags did better than posts without.".into()
            } else {
                "Posts with three or more hashtags did worse than posts without.".into()
            };
            found.push((strength(r), Pattern { text, template_id: None }));
        }
    }
    if let Some((a, b)) = split(&scored, |p| Some(hook_kind(&p.text) == "question"), score) {
        let r = ratio(a, b);
        if strength(r) >= 1.3 {
            let text = if r > 1.0 { "Question hooks did better than statements.".into() } else { "Question hooks did worse than statements.".into() };
            found.push((strength(r), Pattern { text, template_id: None }));
        }
    }
    // Same gap rules as question — design §3.2 hook_type (number / contrarian / list / story) must accumulate for own posts.
    for (kind, better, worse) in [
        ("number", "Number-led hooks did better than other openings.", "Number-led hooks did worse than other openings."),
        ("contrarian", "Contrarian hooks did better than other openings.", "Contrarian hooks did worse than other openings."),
        ("list", "List posts did better than other openings.", "List posts did worse than other openings."),
        ("story", "Story hooks did better than other openings.", "Story hooks did worse than other openings."),
    ] {
        if let Some((a, b)) = split(&scored, |p| Some(hook_kind(&p.text) == kind), score) {
            let r = ratio(a, b);
            if strength(r) >= 1.3 {
                let text = if r > 1.0 { better.into() } else { worse.into() };
                found.push((strength(r), Pattern { text, template_id: None }));
            }
        }
    }
    if let Some((a, b)) = split(&scored, |p| Some(p.text.chars().count() < 120), score) {
        let r = ratio(a, b);
        if strength(r) >= 1.3 {
            let text = if r > 1.0 { "Short posts (under 120 characters) did better.".into() } else { "Longer posts did better than short ones.".into() };
            found.push((strength(r), Pattern { text, template_id: None }));
        }
    }
    if let Some((a, b)) = split(&scored, |p| p.answered_first_hour, |p| p.replies as f64) {
        let r = ratio(a, b);
        if r >= 1.3 {
            found.push((r, Pattern { text: "Posts you replied to in the first hour got more replies.".into(), template_id: None }));
        }
    }
    let mut by_template: std::collections::HashMap<(String, String), Vec<f64>> = std::collections::HashMap::new();
    for p in &scored {
        if let (Some(id), Some(name)) = (&p.template_id, &p.template_name) {
            by_template.entry((id.clone(), name.clone())).or_default().push(score(p));
        }
    }
    for ((id, name), v) in by_template {
        if v.len() < MIN_GROUP {
            continue;
        }
        let m = mean(&v).unwrap_or(1.0);
        if m >= 1.3 {
            found.push((m, Pattern { text: format!("Posts from \u{201c}{name}\u{201d} reached {} your usual.", x(m)), template_id: Some(id) }));
        } else if m <= 0.77 {
            found.push((1.0 / m.max(0.01), Pattern { text: format!("\u{201c}{name}\u{201d} posts did worse than your usual."), template_id: None }));
        }
    }
    found.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal).then(a.1.text.cmp(&b.1.text)));
    found.into_iter().map(|(_, p)| p).take(3).collect()
}

pub fn view(conn: &Connection, profile_id: &str) -> AppResult<WhatWorked> {
    let (posts, latest) = load(conn, profile_id)?;
    let mature = posts.iter().filter(|p| p.mature).count();
    let mut scored: Vec<OwnPost> = posts.iter().filter(|p| p.score.is_some()).cloned().collect();
    scored.sort_by(|a, b| b.score.partial_cmp(&a.score).unwrap_or(std::cmp::Ordering::Equal));
    let worked: Vec<OwnPost> = scored.iter().filter(|p| p.score.unwrap_or(0.0) >= WORKED_AT).take(LIST_SIZE).cloned().collect();
    let didnt: Vec<OwnPost> = scored.iter().rev().filter(|p| p.score.unwrap_or(1.0) <= DIDNT_AT).take(LIST_SIZE).cloned().collect();
    Ok(WhatWorked { total_posts: posts.len(), mature_posts: mature, early: mature < EARLY_BELOW, patterns: patterns(&posts), worked, didnt, latest_capture: latest })
}

/// A template candidate from one of our own posts (`Make a template` / `Write a variation`).
pub fn own_candidate(conn: &Connection, profile_id: &str, post_id: &str) -> AppResult<String> {
    let (posts, _) = load(conn, profile_id)?;
    let p = posts.into_iter().find(|p| p.platform_post_id == post_id).ok_or_else(|| AppError::Validation("that post has no stats yet".into()))?;
    let handle = crate::analytics::ingest::profile_handle(conn, profile_id)?.ok_or_else(|| AppError::Validation("Your X handle is not known yet. Sync Analytics first.".into()))?;
    let input = PostInput {
        platform_post_id: p.platform_post_id,
        author_handle: handle,
        text: p.text,
        metrics: PostMetrics { likes: p.likes.max(0) as u64, reposts: p.reposts.max(0) as u64, replies: p.replies.max(0) as u64, bookmarks: p.bookmarks.max(0) as u64, views: p.impressions.map(|v| v.max(0) as u64) },
        posted_at: p.posted_at,
        ..Default::default()
    };
    super::profiles::existing_or_new_candidate(conn, profile_id, &input, PostSource::Manual)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drafts::repo::testutil::db;

    fn snap(
        conn: &Connection,
        profile: &str,
        post: &str,
        draft: Option<&str>,
        impressions: i64,
        likes: i64,
        replies: i64,
        reposts: i64,
        bookmarks: i64,
        text: &str,
    ) {
        conn.execute(
            "INSERT INTO analytics_snapshots (id, profile_id, scope, platform_post_id, draft_kind, draft_id, captured_at, age_hours, impressions, likes, replies, reposts, bookmarks, raw_json)
             VALUES (?1, ?2, 'post', ?3, ?4, ?5, '2026-12-10T10:00:00Z', 30, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![
                format!("s{post}"),
                profile,
                post,
                if draft.is_some() { "ogc" } else { "external" },
                draft,
                impressions,
                likes,
                replies,
                reposts,
                bookmarks,
                serde_json::json!({ "text": text }).to_string()
            ],
        )
        .unwrap();
    }

    fn post(score: f64, media: Option<bool>, text: &str) -> OwnPost {
        OwnPost {
            platform_post_id: text.into(),
            text: text.into(),
            posted_at: None,
            url: String::new(),
            template_id: None,
            template_name: None,
            template_from: None,
            has_media: media,
            answered_first_hour: None,
            impressions: Some(100),
            likes: 0,
            replies: 0,
            reposts: 0,
            bookmarks: 0,
            mature: true,
            score: Some(score),
        }
    }

    #[test]
    fn needs_three_mature_posts_then_splits_worked_and_didnt() {
        let (conn, profile) = db();
        conn.execute("UPDATE profiles SET handle = 'pavel' WHERE id = ?1", [&profile]).unwrap();
        // Same depth/1k on the first two → baseline; post 3 deep replies; post 4 flat.
        snap(&conn, &profile, "1", None, 1000, 1, 2, 0, 0, "first post");
        snap(&conn, &profile, "2", None, 1000, 1, 2, 0, 0, "second post");
        let v = view(&conn, &profile).unwrap();
        assert_eq!((v.mature_posts, v.worked.len(), v.didnt.len()), (2, 0, 0), "no baseline below 3 posts");
        snap(&conn, &profile, "3", None, 1000, 1, 9, 0, 0, "third post went well");
        snap(&conn, &profile, "4", None, 1000, 1, 0, 0, 0, "fourth flopped");
        let v = view(&conn, &profile).unwrap();
        assert!(v.early);
        assert_eq!(v.worked[0].platform_post_id, "3");
        // depth/1k: [10.7, 10.7, 45.7, 0.7]; median 10.7 → 45.7/10.7 ≈ 4.3
        assert_eq!(v.worked[0].score, Some(4.3));
        assert_eq!(v.didnt[0].platform_post_id, "4");
        assert_eq!(v.worked[0].url, "https://x.com/pavel/status/3");
        assert!(!own_candidate(&conn, &profile, "3").unwrap().is_empty());
    }

    #[test]
    fn high_impressions_low_depth_loses_to_deeper_lower_reach() {
        let (conn, profile) = db();
        conn.execute("UPDATE profiles SET handle = 'pavel' WHERE id = ?1", [&profile]).unwrap();
        // Viral reach but almost no replies/saves/reposts.
        snap(&conn, &profile, "reach", None, 50_000, 200, 1, 0, 0, "huge impressions thin depth");
        // Modest reach, strong reply + bookmark depth.
        snap(&conn, &profile, "depth", None, 2_000, 10, 20, 5, 15, "lower reach deeper engagement");
        // Two more mature posts so baseline exists; mid depth.
        snap(&conn, &profile, "mid_a", None, 5_000, 20, 4, 1, 2, "mid a");
        snap(&conn, &profile, "mid_b", None, 5_000, 20, 4, 1, 2, "mid b");
        let v = view(&conn, &profile).unwrap();
        assert_eq!(v.worked[0].platform_post_id, "depth", "depth per 1k must beat raw impressions");
        let depth_score = v.worked[0].score.unwrap();
        let (posts, _) = load(&conn, &profile).unwrap();
        let reach_score = posts.iter().find(|p| p.platform_post_id == "reach").and_then(|p| p.score).unwrap();
        assert!(depth_score > reach_score, "depth {depth_score} should beat reach {reach_score}");
        assert!(reach_score <= DIDNT_AT, "thin depth on huge reach should rank as didn't work");
        assert_eq!(v.didnt[0].platform_post_id, "reach");
    }

    #[test]
    fn patterns_need_a_clear_gap_and_enough_posts() {
        let posts = vec![post(2.4, Some(true), "a"), post(2.0, Some(true), "b"), post(0.8, Some(false), "c"), post(0.9, Some(false), "d")];
        let p = patterns(&posts);
        assert_eq!(p[0].text, "Posts with media reached 2.2x your usual.");
        let flat = vec![post(1.0, Some(true), "a"), post(1.1, Some(true), "b"), post(1.0, Some(false), "c"), post(1.0, Some(false), "d")];
        assert!(patterns(&flat).iter().all(|p| !p.text.contains("media")));
        let lonely = vec![post(3.0, Some(true), "a"), post(1.0, Some(false), "c"), post(1.0, Some(false), "d")];
        assert!(patterns(&lonely).iter().all(|p| !p.text.contains("media")), "one media post is not a pattern");
    }

    #[test]
    fn link_patterns_need_a_clear_gap_and_enough_posts() {
        let link_wins = vec![
            post(2.4, None, "Shipped the parser https://t.co/abc"),
            post(2.0, None, "Write-up here https://example.com/post"),
            post(0.8, None, "Quiet shipping still compounds."),
            post(0.9, None, "Keep the feedback loop short."),
        ];
        let p = patterns(&link_wins);
        assert!(p.iter().any(|x| x.text == "Posts with links did better than posts without."), "{p:?}");

        let link_worse = vec![
            post(0.7, None, "Thread dump https://t.co/xyz"),
            post(0.8, None, "Docs dump https://docs.example.io/x"),
            post(2.2, None, "Quiet shipping still works."),
            post(2.0, None, "Small releases beat big launches."),
        ];
        let p = patterns(&link_worse);
        assert!(p.iter().any(|x| x.text == "Posts with links did worse than posts without."), "{p:?}");

        let flat = vec![
            post(1.0, None, "Link A https://t.co/a"),
            post(1.1, None, "Link B https://t.co/b"),
            post(1.0, None, "Plain statement without a link."),
            post(1.0, None, "Another plain statement here."),
        ];
        assert!(patterns(&flat).iter().all(|x| !x.text.contains("links")), "flat scores must not invent a link pattern");

        let lonely = vec![
            post(3.0, None, "One linked post https://t.co/lonely"),
            post(1.0, None, "Plain A"),
            post(1.0, None, "Plain B"),
        ];
        assert!(patterns(&lonely).iter().all(|x| !x.text.contains("links")), "one link post is not a pattern");
    }

    #[test]
    fn open_loop_patterns_need_a_clear_gap_and_enough_posts() {
        // Prefer lesson/framework cues so this bucket is not confused with ? question hooks.
        let cue_wins = vec![
            post(2.4, None, "One framework that kept replies honest."),
            post(2.0, None, "The lesson from a quiet week of shipping."),
            post(0.8, None, "Quiet shipping still compounds."),
            post(0.9, None, "Keep the feedback loop short."),
        ];
        let p = patterns(&cue_wins);
        assert!(p.iter().any(|x| x.text == "Posts with open-loop cues did better than posts without."), "{p:?}");

        let cue_worse = vec![
            post(0.7, None, "A framework nobody asked for."),
            post(0.8, None, "Hard lesson from oversharing process."),
            post(2.2, None, "Quiet shipping still works."),
            post(2.0, None, "Small releases beat big launches."),
        ];
        let p = patterns(&cue_worse);
        assert!(p.iter().any(|x| x.text == "Posts with open-loop cues did worse than posts without."), "{p:?}");

        let flat = vec![
            post(1.0, None, "A framework that barely moved anything."),
            post(1.1, None, "A lesson that stayed flat."),
            post(1.0, None, "Plain statement without an open loop."),
            post(1.0, None, "Another plain statement here."),
        ];
        assert!(
            patterns(&flat).iter().all(|x| !x.text.contains("open-loop")),
            "flat scores must not invent an open-loop pattern"
        );

        let lonely = vec![
            post(3.0, None, "One lonely framework note."),
            post(1.0, None, "Plain A"),
            post(1.0, None, "Plain B"),
        ];
        assert!(
            patterns(&lonely).iter().all(|x| !x.text.contains("open-loop")),
            "one open-loop post is not a pattern"
        );
    }

    #[test]
    fn hashtag_patterns_need_a_clear_gap_and_enough_posts() {
        let tag_wins = vec![
            post(2.4, None, "Quiet shipping compounds #buildinpublic"),
            post(2.0, None, "Measure depth not vanity #growth"),
            post(0.8, None, "Quiet shipping still compounds."),
            post(0.9, None, "Keep the feedback loop short."),
        ];
        let p = patterns(&tag_wins);
        assert!(p.iter().any(|x| x.text == "Posts with hashtags did better than posts without."), "{p:?}");

        let tag_worse = vec![
            post(0.7, None, "Tag stuffing rarely helps #spam #noise"),
            post(0.8, None, "Another tagged flop #meh"),
            post(2.2, None, "Quiet shipping still works."),
            post(2.0, None, "Small releases beat big launches."),
        ];
        let p = patterns(&tag_worse);
        assert!(p.iter().any(|x| x.text == "Posts with hashtags did worse than posts without."), "{p:?}");

        let flat = vec![
            post(1.0, None, "A tagged post that stayed flat #flat"),
            post(1.1, None, "Another tag with no lift #also"),
            post(1.0, None, "Plain statement without a hashtag."),
            post(1.0, None, "Another plain statement here."),
        ];
        assert!(
            patterns(&flat).iter().all(|x| !x.text.contains("hashtag")),
            "flat scores must not invent a hashtag pattern"
        );

        let lonely = vec![
            post(3.0, None, "One lonely tagged note #solo"),
            post(1.0, None, "Plain A"),
            post(1.0, None, "Plain B"),
        ];
        assert!(
            patterns(&lonely).iter().all(|x| !x.text.contains("hashtag")),
            "one hashtag post is not a pattern"
        );
    }

    #[test]
    fn emoji_patterns_need_a_clear_gap_and_enough_posts() {
        let emoji_wins = vec![
            post(2.4, None, "Quiet shipping compounds \u{1F680}"),
            post(2.0, None, "Measure depth not vanity \u{1F525}"),
            post(0.8, None, "Quiet shipping still compounds."),
            post(0.9, None, "Keep the feedback loop short."),
        ];
        let p = patterns(&emoji_wins);
        assert!(p.iter().any(|x| x.text == "Posts with emoji did better than posts without."), "{p:?}");

        let emoji_worse = vec![
            post(0.7, None, "Emoji stuffing rarely helps \u{1F600}\u{1F389}"),
            post(0.8, None, "Another emoji flop \u{1F44D}"),
            post(2.2, None, "Quiet shipping still works."),
            post(2.0, None, "Small releases beat big launches."),
        ];
        let p = patterns(&emoji_worse);
        assert!(p.iter().any(|x| x.text == "Posts with emoji did worse than posts without."), "{p:?}");

        let flat = vec![
            post(1.0, None, "An emoji post that stayed flat \u{1F610}"),
            post(1.1, None, "Another emoji with no lift \u{1F4A1}"),
            post(1.0, None, "Plain statement without an emoji."),
            post(1.0, None, "Another plain statement here."),
        ];
        assert!(
            patterns(&flat).iter().all(|x| !x.text.contains("emoji")),
            "flat scores must not invent an emoji pattern"
        );

        let lonely = vec![
            post(3.0, None, "One lonely emoji note \u{1F31F}"),
            post(1.0, None, "Plain A"),
            post(1.0, None, "Plain B"),
        ];
        assert!(
            patterns(&lonely).iter().all(|x| !x.text.contains("emoji")),
            "one emoji post is not a pattern"
        );
    }

    #[test]
    fn engagement_ask_patterns_need_a_clear_gap_and_enough_posts() {
        let bait_wins = vec![
            post(2.4, None, "Reply with your biggest shipping lesson."),
            post(2.0, None, "Like if quiet depth still beats vanity."),
            post(0.8, None, "Quiet shipping still compounds."),
            post(0.9, None, "Keep the feedback loop short."),
        ];
        let p = patterns(&bait_wins);
        assert!(
            p.iter().any(|x| x.text == "Engagement-ask posts did better than posts without."),
            "{p:?}"
        );

        let bait_worse = vec![
            post(0.7, None, "Drop your hottest take below."),
            post(0.8, None, "Like if you want the checklist."),
            post(2.2, None, "Quiet shipping still works."),
            post(2.0, None, "Small releases beat big launches."),
        ];
        let p = patterns(&bait_worse);
        assert!(
            p.iter().any(|x| x.text == "Engagement-ask posts did worse than posts without."),
            "{p:?}"
        );

        let flat = vec![
            post(1.0, None, "Reply with something that stayed flat."),
            post(1.1, None, "Drop your note with no lift."),
            post(1.0, None, "Plain statement without an engagement ask."),
            post(1.0, None, "Another plain statement here."),
        ];
        assert!(
            patterns(&flat).iter().all(|x| !x.text.contains("Engagement-ask")),
            "flat scores must not invent an engagement-ask pattern"
        );

        let lonely = vec![
            post(3.0, None, "Reply with one lonely ask."),
            post(1.0, None, "Plain A"),
            post(1.0, None, "Plain B"),
        ];
        assert!(
            patterns(&lonely).iter().all(|x| !x.text.contains("Engagement-ask")),
            "one engagement-ask post is not a pattern"
        );
    }

    #[test]
    fn hashtag_stuffing_patterns_need_a_clear_gap_and_enough_posts() {
        // ≥3 #tags so is_hashtag_stuffing trips (HASHTAG_STUFFING_MIN = 3).
        let stuffing_wins = vec![
            post(2.4, None, "Quiet depth compounds #build #ship #measure"),
            post(2.0, None, "Save rate over vanity #growth #depth #replies"),
            post(0.8, None, "Quiet shipping still compounds."),
            post(0.9, None, "Keep the feedback loop short."),
        ];
        let p = patterns(&stuffing_wins);
        assert!(
            p.iter()
                .any(|x| x.text == "Posts with three or more hashtags did better than posts without."),
            "{p:?}"
        );

        let stuffing_worse = vec![
            post(0.7, None, "Tag pile rarely helps #spam #noise #meh"),
            post(0.8, None, "Another stuffed flop #a #b #c"),
            post(2.2, None, "Quiet shipping still works."),
            post(2.0, None, "Small releases beat big launches."),
        ];
        let p = patterns(&stuffing_worse);
        assert!(
            p.iter()
                .any(|x| x.text == "Posts with three or more hashtags did worse than posts without."),
            "{p:?}"
        );

        let flat = vec![
            post(1.0, None, "A stuffed post that stayed flat #one #two #three"),
            post(1.1, None, "Another stuffing with no lift #x #y #z"),
            post(1.0, None, "Plain statement without hashtag stuffing."),
            post(1.0, None, "Another plain statement here."),
        ];
        assert!(
            patterns(&flat)
                .iter()
                .all(|x| !x.text.contains("three or more hashtags")),
            "flat scores must not invent a hashtag-stuffing pattern"
        );

        let lonely = vec![
            post(3.0, None, "One lonely stuffed note #solo #alone #only"),
            post(1.0, None, "Plain A"),
            post(1.0, None, "Plain B"),
        ];
        assert!(
            patterns(&lonely)
                .iter()
                .all(|x| !x.text.contains("three or more hashtags")),
            "one hashtag-stuffing post is not a pattern"
        );
    }

    #[test]
    fn number_contrarian_and_list_hooks_accumulate_when_the_gap_is_clear() {
        let number_wins = vec![
            post(2.4, None, "11 weeks of shipping one fix a day"),
            post(2.2, None, "3 metrics that actually moved the needle"),
            post(0.8, None, "Shipping quietly compounds."),
            post(0.9, None, "Keep the feedback loop short."),
        ];
        let p = patterns(&number_wins);
        assert!(p.iter().any(|x| x.text == "Number-led hooks did better than other openings."), "{p:?}");

        let contrarian_wins = vec![
            post(2.5, None, "Unpopular opinion: tests are the docs"),
            post(2.1, None, "Hot take: fewer features, more trust"),
            post(0.7, None, "Quiet shipping still works."),
            post(0.8, None, "Small releases beat big launches."),
        ];
        let p = patterns(&contrarian_wins);
        assert!(p.iter().any(|x| x.text == "Contrarian hooks did better than other openings."), "{p:?}");

        let list_wins = vec![
            post(2.3, None, "- one\n- two\n- three"),
            post(2.0, None, "1. scope\n2. ship\n3. measure"),
            post(0.8, None, "A single sharp claim beats a pile."),
            post(0.9, None, "One lesson per post is enough."),
        ];
        let p = patterns(&list_wins);
        assert!(p.iter().any(|x| x.text == "List posts did better than other openings."), "{p:?}");

        let flat_numbers = vec![
            post(1.0, None, "5 tips that barely moved anything"),
            post(1.1, None, "2 hours later nothing changed"),
            post(1.0, None, "Plain statement without a lead number."),
            post(1.0, None, "Another plain statement here."),
        ];
        assert!(patterns(&flat_numbers).iter().all(|x| !x.text.contains("Number-led")), "flat scores must not invent a number pattern");

        let lonely_number = vec![
            post(3.0, None, "9 months to a boring green deploy"),
            post(1.0, None, "Plain A"),
            post(1.0, None, "Plain B"),
        ];
        assert!(patterns(&lonely_number).iter().all(|x| !x.text.contains("Number-led")), "one number post is not a pattern");
    }

    #[test]
    fn story_hooks_accumulate_when_the_gap_is_clear() {
        let story_wins = vec![
            post(2.4, None, "I shipped one quiet fix every day for a month."),
            post(2.1, None, "Last week I stopped guessing and measured replies."),
            post(0.8, None, "Quiet shipping still compounds."),
            post(0.9, None, "Keep the feedback loop short."),
        ];
        let p = patterns(&story_wins);
        assert!(p.iter().any(|x| x.text == "Story hooks did better than other openings."), "{p:?}");

        let story_worse = vec![
            post(0.7, None, "I opened with my own story and it fell flat."),
            post(0.8, None, "Yesterday I told a long anecdote nobody finished."),
            post(2.2, None, "Quiet shipping still works."),
            post(2.0, None, "Small releases beat big launches."),
        ];
        let p = patterns(&story_worse);
        assert!(p.iter().any(|x| x.text == "Story hooks did worse than other openings."), "{p:?}");

        let flat_stories = vec![
            post(1.0, None, "I barely moved the needle this week."),
            post(1.1, None, "My usual cadence stayed flat."),
            post(1.0, None, "Plain statement without a story lead."),
            post(1.0, None, "Another plain statement here."),
        ];
        assert!(patterns(&flat_stories).iter().all(|x| !x.text.contains("Story")), "flat scores must not invent a story pattern");

        let lonely_story = vec![
            post(3.0, None, "When I finally measured depth, the ranking flipped."),
            post(1.0, None, "Plain A"),
            post(1.0, None, "Plain B"),
        ];
        assert!(patterns(&lonely_story).iter().all(|x| !x.text.contains("Story")), "one story post is not a pattern");
    }

    #[test]
    fn depth_per_1k_matches_research_weighted_spirit() {
        let p = OwnPost {
            platform_post_id: "x".into(),
            text: "x".into(),
            posted_at: None,
            url: String::new(),
            template_id: None,
            template_name: None,
            template_from: None,
            has_media: None,
            answered_first_hour: None,
            impressions: Some(1000),
            likes: 10,
            replies: 4,
            reposts: 2,
            bookmarks: 3,
            mature: true,
            score: None,
        };
        // 5*4 + 2 + 3.5*3 + 0.7*10 = 20+2+10.5+7 = 39.5 per 1k (matches Research Sample.weighted)
        assert!((depth_weighted(&p) - 39.5).abs() < 1e-9);
        assert!((depth_per_1k(&p).unwrap() - 39.5).abs() < 1e-9);
        assert!(depth_per_1k(&OwnPost { impressions: Some(0), ..p.clone() }).is_none());
    }
}
