//! Profiles: a short list of accounts in our niches worth following and learning from, the shared watchlist, and
//! a per-profile `Learn from` read. Ranking is local and explainable; opening the view reads SQLite only.
//! Following is one click on one account behind a daily cap and a gap, even when general pacing is off.

use super::GrowthSettings;
use crate::browser::service::BrowserService;
use crate::browser::BrowserError;
use crate::error::{AppError, AppResult};
use crate::formats::detect::PostMetrics;
use crate::formats::pipeline::{self, PostInput, PostSource};
use crate::formats::repo as frepo;
use crate::formats::scan::{self, RawPost, ScannedPost, READ_POSTS_WITH_METRICS_JS};
use crate::learning::outcomes::{median, parse_ts};
use crate::storage::repo::{get_preferences, get_setting, set_setting, Preferences};
use crate::util::{format_unix, now_rfc3339};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::time::Duration;

pub const MAX_SUGGESTIONS: usize = 8;
pub const MAX_PER_NICHE: usize = 2;
pub const MIN_POSTS: usize = 3;
pub const MIN_NICHE_FIT: f64 = 0.3;
const LOOKBACK_DAYS: i64 = 30;
const DORMANT_DAYS: i64 = 14;
const FLOOD_PER_DAY: f64 = 10.0;
const UNFOLLOW_COOLDOWN_DAYS: i64 = 90;

/// Profile reads: 2 page loads each (`/{handle}` and `/{handle}/with_replies`).
pub const READ_UNITS: i64 = 2;
pub const BG_UNITS_PER_HOUR: i64 = 2;
pub const BG_UNITS_PER_DAY: i64 = 10;
pub const ATTENDED_READS_PER_DAY: i64 = 10;
pub const READ_GAP_SECS: i64 = 90;
const FOLLOW_LOG_KEY: &str = "growth_follow_log";

/// Lowercase, sorted niche list: dismissals are remembered until it changes.
pub fn niche_key(topics: &[String]) -> String {
    let mut t: Vec<String> = topics.iter().map(|s| s.trim().to_lowercase()).filter(|s| !s.is_empty()).collect();
    t.sort();
    t.dedup();
    t.join("|")
}

/// A post is about a niche when it contains the phrase, or every meaningful word of it.
pub fn matches_niche(topic: &str, text: &str) -> bool {
    let topic = topic.trim().to_lowercase();
    let text = text.to_lowercase();
    if topic.is_empty() {
        return false;
    }
    if text.contains(&topic) {
        return true;
    }
    let words: Vec<&str> = topic.split(|c: char| !c.is_alphanumeric() && c != '-').filter(|w| w.chars().count() >= 3).collect();
    !words.is_empty() && words.iter().all(|w| text.contains(w))
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct SeenPost {
    pub id: String,
    pub text: String,
    pub posted_at: Option<String>,
    pub likes: u64,
    pub reposts: u64,
    pub replies: u64,
    pub bookmarks: u64,
    pub views: Option<u64>,
    #[serde(default)]
    pub media: usize,
}

impl SeenPost {
    /// Research / What worked / X: `5*replies + reposts + 3.5*bookmarks + 0.7*likes`.
    ///
    /// Profiles kept a flat sum (`likes + reposts + replies + bookmarks`), which let like-farms
    /// outrank conversation and saves when ranking “what works for them” and suggestion engagement.
    /// This matches Research `Sample.weighted` / What worked `depth_weighted` without retuning
    /// niche gates or pattern buckets.
    pub fn engagements(&self) -> f64 {
        5.0 * self.replies as f64
            + self.reposts as f64
            + 3.5 * self.bookmarks as f64
            + 0.7 * self.likes as f64
    }
    fn from_scanned(p: &ScannedPost) -> Self {
        Self {
            id: p.id.clone(),
            text: p.text.clone(),
            posted_at: p.posted_at.clone(),
            likes: p.metrics.likes,
            reposts: p.metrics.reposts,
            replies: p.metrics.replies,
            bookmarks: p.metrics.bookmarks,
            views: p.metrics.views,
            media: p.media.len(),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Candidate {
    pub handle: String,
    pub name: String,
    pub avatar_url: Option<String>,
    pub followers: Option<u64>,
    pub posts: Vec<SeenPost>,
    pub replied_to_you: bool,
    pub preferred: bool,
}

fn metrics_from_json(v: &serde_json::Value) -> PostMetrics {
    let n = |k: &str| v.get(k).and_then(|x| x.as_u64()).unwrap_or(0);
    PostMetrics { likes: n("likes"), reposts: n("reposts"), replies: n("replies"), bookmarks: n("bookmarks"), views: v.get("views").and_then(|x| x.as_u64()).filter(|x| *x > 0) }
}

/// Everyone we already have posts from: Scout captures, viral candidates, people who replied to us, stored reads.
pub fn gather(conn: &Connection, profile_id: &str, now: i64, prefs: &Preferences) -> AppResult<HashMap<String, Candidate>> {
    let since = format_unix(now - LOOKBACK_DAYS * 86_400);
    let mut out: HashMap<String, Candidate> = HashMap::new();
    let mut add = |handle: &str, name: Option<String>, avatar: Option<String>, followers: Option<i64>, post: SeenPost, replied: bool| {
        let key = handle.to_lowercase();
        let c = out.entry(key).or_insert_with(|| Candidate { handle: handle.to_string(), ..Default::default() });
        if c.name.is_empty() {
            c.name = name.unwrap_or_default();
        }
        c.avatar_url = c.avatar_url.take().or(avatar);
        if let Some(f) = followers.filter(|f| *f >= 0) {
            c.followers = Some(c.followers.map_or(f as u64, |x| x.max(f as u64)));
        }
        c.replied_to_you |= replied;
        if !post.id.is_empty() && !c.posts.iter().any(|p| p.id == post.id) {
            c.posts.push(post);
        }
    };

    let mut st = conn.prepare(
        "SELECT author_handle, author_display_name, author_avatar_url, author_followers, platform_post_id, text, posted_at, metrics_at_capture_json, feed_source, has_media
         FROM observed_posts WHERE profile_id = ?1 AND first_seen_at >= ?2 AND feed_source <> 'checklist' AND text <> ''",
    )?;
    let rows = st.query_map(params![profile_id, since], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, Option<String>>(1)?,
            r.get::<_, Option<String>>(2)?,
            r.get::<_, Option<i64>>(3)?,
            r.get::<_, String>(4)?,
            r.get::<_, String>(5)?,
            r.get::<_, Option<String>>(6)?,
            r.get::<_, String>(7)?,
            r.get::<_, String>(8)?,
            r.get::<_, i64>(9)?,
        ))
    })?;
    for row in rows {
        let (handle, name, avatar, followers, id, text, posted_at, metrics, source, media) = row?;
        let m = metrics_from_json(&serde_json::from_str(&metrics).unwrap_or_default());
        let replied = source == super::first_hour::FEED_SOURCE;
        let post = SeenPost { id, text, posted_at, likes: m.likes, reposts: m.reposts, replies: m.replies, bookmarks: m.bookmarks, views: m.views, media: media as usize };
        add(&handle, name, avatar, followers, post, replied);
    }

    let mut st = conn.prepare(
        "SELECT author_handle, author_followers, platform_post_id, text, posted_at, metrics_json FROM format_candidates WHERE profile_id = ?1 AND created_at >= ?2",
    )?;
    let rows = st.query_map(params![profile_id, since], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, Option<i64>>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?, r.get::<_, Option<String>>(4)?, r.get::<_, String>(5)?))
    })?;
    for row in rows {
        let (handle, followers, id, text, posted_at, metrics) = row?;
        let m = metrics_from_json(&serde_json::from_str(&metrics).unwrap_or_default());
        add(&handle, None, None, followers, SeenPost { id, text, posted_at, likes: m.likes, reposts: m.reposts, replies: m.replies, bookmarks: m.bookmarks, views: m.views, media: 0 }, false);
    }

    for insight in all_insights(conn, profile_id)? {
        for p in insight.posts {
            add(&insight.handle, None, None, insight.followers.map(|f| f as i64), p, false);
        }
    }

    for h in &prefs.prefer_accounts {
        let key = h.trim_start_matches('@').to_lowercase();
        if key.is_empty() {
            continue;
        }
        out.entry(key).or_insert_with(|| Candidate { handle: h.trim_start_matches('@').to_string(), ..Default::default() }).preferred = true;
    }
    Ok(out)
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Suggestion {
    pub handle: String,
    pub name: String,
    pub avatar_url: Option<String>,
    pub followers: Option<u64>,
    pub niches: Vec<String>,
    pub posts_seen: usize,
    pub posts_per_week: Option<f64>,
    /// Median engagements per post as a share of followers (or views when followers are unknown).
    pub engagement: Option<f64>,
    pub replied_to_you: bool,
    pub worked_for_you: bool,
    pub score: f64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct WatchRow {
    pub id: String,
    pub handle: String,
    pub followers: Option<u64>,
    pub last_read_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ProfilesView {
    pub niches: Vec<String>,
    pub suggested_niches: Vec<String>,
    pub suggestions: Vec<Suggestion>,
    pub checking: usize,
    pub watching: Vec<WatchRow>,
    pub watchlist_cap: u32,
    pub follow_enabled: bool,
    pub followed_today: u32,
    pub follow_daily_cap: u32,
}

fn posts_per_week(posts: &[SeenPost]) -> Option<f64> {
    let mut ts: Vec<i64> = posts.iter().filter_map(|p| p.posted_at.as_deref().and_then(parse_ts)).collect();
    if ts.len() < 2 {
        return None;
    }
    ts.sort();
    let span_days = ((ts[ts.len() - 1] - ts[0]) as f64 / 86_400.0).max(1.0);
    Some((ts.len() - 1) as f64 / span_days * 7.0)
}

fn newest(posts: &[SeenPost]) -> Option<i64> {
    posts.iter().filter_map(|p| p.posted_at.as_deref().and_then(parse_ts)).max()
}

fn engagement(c: &Candidate) -> Option<f64> {
    let mut v: Vec<f64> = c
        .posts
        .iter()
        .filter_map(|p| {
            let base = c.followers.filter(|f| *f > 0).or(p.views.filter(|v| *v > 0))? as f64;
            Some(p.engagements() / base)
        })
        .collect();
    median(&mut v)
}

/// Scores one candidate. `None` when it fails a gate (too few posts, off-niche, dormant, flooding).
pub fn score(c: &Candidate, niches: &[String], our_followers: Option<u64>, worked: bool, now: i64) -> Option<Suggestion> {
    if c.posts.len() < MIN_POSTS {
        return None;
    }
    let mut hits: Vec<(String, usize)> = niches.iter().map(|n| (n.clone(), c.posts.iter().filter(|p| matches_niche(n, &p.text)).count())).filter(|(_, k)| *k > 0).collect();
    let on_niche = c.posts.iter().filter(|p| niches.iter().any(|n| matches_niche(n, &p.text))).count();
    let fit = on_niche as f64 / c.posts.len() as f64;
    if fit < MIN_NICHE_FIT {
        return None;
    }
    if newest(&c.posts).is_some_and(|t| now - t > DORMANT_DAYS * 86_400) {
        return None;
    }
    let ppw = posts_per_week(&c.posts);
    if ppw.is_some_and(|w| w / 7.0 > FLOOD_PER_DAY) {
        return None;
    }
    hits.sort_by_key(|h| std::cmp::Reverse(h.1));
    let eng = engagement(c);
    let eng_score = eng.map(|e| (e / 0.03).min(1.0)).unwrap_or(0.3);
    let cadence_score = match ppw {
        Some(w) if (3.0..=25.0).contains(&w) => 1.0,
        Some(w) if w < 3.0 => 0.6,
        Some(_) => 0.5,
        None => 0.5,
    };
    let reach = match (c.followers, our_followers) {
        (Some(f), Some(o)) if o > 0 => {
            let r = f as f64 / o as f64;
            if (0.3..=30.0).contains(&r) {
                1.0
            } else {
                0.3
            }
        }
        (Some(f), None) if f <= 10_000 => 1.0,
        _ => 0.5,
    };
    let total = 0.45 * fit + 0.25 * eng_score + 0.15 * cadence_score + 0.15 * reach + if c.replied_to_you { 0.1 } else { 0.0 } + if worked { 0.1 } else { 0.0 } + if c.preferred { 0.05 } else { 0.0 };
    Some(Suggestion {
        handle: c.handle.clone(),
        name: c.name.clone(),
        avatar_url: c.avatar_url.clone(),
        followers: c.followers,
        niches: hits.into_iter().map(|(n, _)| n).take(2).collect(),
        posts_seen: c.posts.len(),
        posts_per_week: ppw.map(|w| (w * 10.0).round() / 10.0),
        engagement: eng,
        replied_to_you: c.replied_to_you,
        worked_for_you: worked,
        score: total,
    })
}

/// Best first, at most two per leading niche, at most eight.
pub fn pick(mut all: Vec<Suggestion>) -> Vec<Suggestion> {
    all.sort_by(|a, b| b.score.partial_cmp(&a.score).unwrap_or(std::cmp::Ordering::Equal).then(a.handle.cmp(&b.handle)));
    let mut per: HashMap<String, usize> = HashMap::new();
    let mut out = vec![];
    for s in all {
        let lead = s.niches.first().cloned().unwrap_or_default().to_lowercase();
        let n = per.entry(lead).or_default();
        if *n >= MAX_PER_NICHE {
            continue;
        }
        *n += 1;
        out.push(s);
        if out.len() == MAX_SUGGESTIONS {
            break;
        }
    }
    out
}

fn our_followers(conn: &Connection, profile_id: &str) -> AppResult<Option<u64>> {
    Ok(conn
        .query_row(
            "SELECT followers_total FROM analytics_snapshots WHERE profile_id = ?1 AND scope = 'account' AND followers_total IS NOT NULL ORDER BY captured_at DESC LIMIT 1",
            [profile_id],
            |r| r.get::<_, Option<i64>>(0),
        )
        .optional()?
        .flatten()
        .map(|v| v.max(0) as u64))
}

/// Handles whose templates have worked for us (personal win rate at or above one in two).
fn worked_handles(conn: &Connection, profile_id: &str) -> AppResult<Vec<String>> {
    let mut st = conn.prepare("SELECT sources_json FROM viral_formats WHERE profile_id = ?1 AND personal_win_rate >= 0.5")?;
    let rows = st.query_map([profile_id], |r| r.get::<_, String>(0)).map(|r| r.filter_map(Result::ok).collect::<Vec<_>>());
    let raw = match rows {
        Ok(v) => v,
        Err(_) => return Ok(vec![]),
    };
    let mut out = vec![];
    for s in raw {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&s) {
            for item in v.as_array().cloned().unwrap_or_default() {
                if let Some(h) = item.get("author").and_then(|h| h.as_str()) {
                    out.push(h.to_lowercase());
                }
            }
        }
    }
    Ok(out)
}

struct Remembered {
    state: String,
    niche_key: String,
    updated_at: String,
}

fn remembered(conn: &Connection, profile_id: &str) -> AppResult<HashMap<String, Remembered>> {
    let mut st = conn.prepare("SELECT handle, state, niche_key, updated_at FROM profile_suggestions WHERE profile_id = ?1")?;
    let rows = st.query_map([profile_id], |r| Ok((r.get::<_, String>(0)?.to_lowercase(), Remembered { state: r.get(1)?, niche_key: r.get(2)?, updated_at: r.get(3)? })))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

fn excluded(r: Option<&Remembered>, key: &str, now: i64) -> bool {
    match r {
        Some(r) if r.state == "dismissed" => r.niche_key == key,
        Some(r) if r.state == "followed" => true,
        Some(r) if r.state == "unfollowed" => parse_ts(&r.updated_at).map(|t| now - t < UNFOLLOW_COOLDOWN_DAYS * 86_400).unwrap_or(true),
        _ => false,
    }
}

/// Topics in our own published posts and Compose topics that are not niches yet, most frequent first.
pub fn suggested_niches(conn: &Connection, profile_id: &str, niches: &[String]) -> AppResult<Vec<String>> {
    let mut st = conn.prepare("SELECT topic_seed FROM ogc_drafts WHERE profile_id = ?1 AND trim(topic_seed) <> '' ORDER BY created_at DESC LIMIT 200")?;
    let topics: Vec<String> = st.query_map([profile_id], |r| r.get::<_, String>(0))?.collect::<Result<_, _>>()?;
    let mut counts: HashMap<String, (String, usize)> = HashMap::new();
    for t in topics {
        let clean = t.trim().trim_matches('"').to_string();
        if clean.chars().count() > 40 || clean.chars().count() < 3 {
            continue;
        }
        let e = counts.entry(clean.to_lowercase()).or_insert((clean, 0));
        e.1 += 1;
    }
    let known: Vec<String> = niches.iter().map(|n| n.to_lowercase()).collect();
    let mut out: Vec<(String, usize)> = counts.into_iter().filter(|(k, (_, n))| *n >= 2 && !known.contains(k)).map(|(_, v)| v).collect();
    out.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    Ok(out.into_iter().map(|(t, _)| t).take(3).collect())
}

pub fn watching(conn: &Connection, profile_id: &str) -> AppResult<Vec<WatchRow>> {
    let reads: HashMap<String, String> = all_insights(conn, profile_id)?.into_iter().map(|i| (i.handle.to_lowercase(), i.read_at)).collect();
    Ok(frepo::list_watch(conn, profile_id)?
        .into_iter()
        .map(|w| WatchRow { last_read_at: reads.get(&w.handle.to_lowercase()).cloned().or(w.last_scanned_at.clone()), id: w.id, handle: w.handle, followers: w.followers })
        .collect())
}

pub fn view(conn: &Connection, profile_id: &str, settings: &GrowthSettings, now: i64) -> AppResult<ProfilesView> {
    let prefs = get_preferences(conn, profile_id)?.unwrap_or_default();
    let niches = prefs.niche_topics.clone();
    let key = niche_key(&niches);
    let own = crate::analytics::ingest::profile_handle(conn, profile_id)?.map(|h| h.to_lowercase());
    let avoid: Vec<String> = prefs.avoid_accounts.iter().map(|h| h.trim_start_matches('@').to_lowercase()).collect();
    let watch = watching(conn, profile_id)?;
    let watched: Vec<String> = watch.iter().map(|w| w.handle.to_lowercase()).collect();
    let memory = remembered(conn, profile_id)?;
    let worked = worked_handles(conn, profile_id)?;
    let ours = our_followers(conn, profile_id)?;
    let mut scored = vec![];
    let mut checking = 0;
    if !niches.is_empty() {
        for (k, c) in gather(conn, profile_id, now, &prefs)? {
            if own.as_deref() == Some(k.as_str()) || avoid.contains(&k) || watched.contains(&k) || excluded(memory.get(&k), &key, now) {
                continue;
            }
            match score(&c, &niches, ours, worked.contains(&k), now) {
                Some(s) => scored.push(s),
                None if c.posts.len() < MIN_POSTS && (c.preferred || c.posts.iter().any(|p| niches.iter().any(|n| matches_niche(n, &p.text)))) => checking += 1,
                None => {}
            }
        }
    }
    Ok(ProfilesView {
        suggested_niches: suggested_niches(conn, profile_id, &niches)?,
        niches,
        suggestions: pick(scored),
        checking,
        watching: watch,
        watchlist_cap: settings.watchlist_cap,
        follow_enabled: settings.follow_enabled,
        followed_today: follows_since(conn, now - 86_400) as u32,
        follow_daily_cap: settings.follow_daily_cap,
    })
}

/// Handles that need a read before they can be ranked, most promising first (preferred, replied to us, on-niche).
pub fn enrichment_queue(conn: &Connection, profile_id: &str, now: i64) -> AppResult<Vec<String>> {
    let prefs = get_preferences(conn, profile_id)?.unwrap_or_default();
    if prefs.niche_topics.is_empty() {
        return Ok(vec![]);
    }
    let key = niche_key(&prefs.niche_topics);
    let memory = remembered(conn, profile_id)?;
    let read: Vec<String> = all_insights(conn, profile_id)?.into_iter().map(|i| i.handle.to_lowercase()).collect();
    let own = crate::analytics::ingest::profile_handle(conn, profile_id)?.map(|h| h.to_lowercase());
    let avoid: Vec<String> = prefs.avoid_accounts.iter().map(|h| h.trim_start_matches('@').to_lowercase()).collect();
    let mut out: Vec<(i32, String)> = gather(conn, profile_id, now, &prefs)?
        .into_iter()
        .filter(|(k, c)| {
            c.posts.len() < MIN_POSTS && !read.contains(k) && own.as_deref() != Some(k.as_str()) && !avoid.contains(k) && !excluded(memory.get(k), &key, now)
        })
        .filter_map(|(_, c)| {
            let on = c.posts.iter().any(|p| prefs.niche_topics.iter().any(|n| matches_niche(n, &p.text)));
            let rank = (c.preferred as i32) * 4 + (c.replied_to_you as i32) * 2 + on as i32;
            (c.preferred || on).then_some((rank, c.handle))
        })
        .collect();
    out.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    Ok(out.into_iter().map(|(_, h)| h).collect())
}

pub fn remember(conn: &Connection, profile_id: &str, handle: &str, state: &str) -> AppResult<()> {
    let prefs = get_preferences(conn, profile_id)?.unwrap_or_default();
    conn.execute(
        "INSERT INTO profile_suggestions (profile_id, handle, state, niche_key, updated_at) VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(profile_id, handle) DO UPDATE SET state = excluded.state, niche_key = excluded.niche_key, updated_at = excluded.updated_at",
        params![profile_id, handle.trim_start_matches('@'), state, niche_key(&prefs.niche_topics), now_rfc3339()],
    )?;
    Ok(())
}

/// Adds to the shared watchlist, within the configured size.
pub fn watch(conn: &Connection, profile_id: &str, handle: &str, settings: &GrowthSettings) -> AppResult<frepo::WatchEntry> {
    let count: i64 = conn.query_row("SELECT count(*) FROM creator_watchlist WHERE profile_id = ?1", [profile_id], |r| r.get(0))?;
    if count >= settings.watchlist_cap as i64 {
        return Err(AppError::Validation(format!("You're watching {count} profiles, the limit set in Settings. Remove one first.")));
    }
    let followers = conn
        .query_row("SELECT followers FROM profile_insights WHERE profile_id = ?1 AND handle = ?2", params![profile_id, handle.trim_start_matches('@')], |r| r.get::<_, Option<i64>>(0))
        .optional()?
        .flatten()
        .map(|f| f.max(0) as u64);
    frepo::add_watch(conn, profile_id, handle, followers)
}

fn follow_log(conn: &Connection) -> Vec<i64> {
    get_setting(conn, FOLLOW_LOG_KEY).ok().flatten().map(|v| v.split(',').filter_map(|t| t.parse().ok()).collect()).unwrap_or_default()
}

fn follows_since(conn: &Connection, since: i64) -> usize {
    follow_log(conn).into_iter().filter(|t| *t >= since).count()
}

/// `Ok(())` when a follow may run now, else the calm line to show.
pub fn follow_allowed(conn: &Connection, settings: &GrowthSettings, now: i64) -> Result<(), String> {
    if !settings.follow_enabled {
        return Err("Follow is off. Turn it on in Settings.".into());
    }
    if follows_since(conn, now - 86_400) >= settings.follow_daily_cap as usize {
        return Err("Daily follow limit reached. Back tomorrow.".into());
    }
    if let Some(last) = follow_log(conn).into_iter().max() {
        let wait = last + settings.follow_gap_secs as i64 - now;
        if wait > 0 {
            return Err(format!("Next follow in {wait}s."));
        }
    }
    Ok(())
}

pub fn record_follow(conn: &Connection, now: i64) -> AppResult<()> {
    let mut log: Vec<i64> = follow_log(conn).into_iter().filter(|t| *t >= now - 86_400).collect();
    log.push(now);
    set_setting(conn, FOLLOW_LOG_KEY, &log.iter().map(|t| t.to_string()).collect::<Vec<_>>().join(","))
}

/// One of the account's posts to run the Follow action from (the executor follows a post's author).
pub fn post_for_follow(conn: &Connection, profile_id: &str, handle: &str) -> AppResult<String> {
    let h = handle.trim_start_matches('@');
    if let Some(id) = conn
        .query_row(
            "SELECT id FROM observed_posts WHERE profile_id = ?1 AND author_handle = ?2 COLLATE NOCASE AND platform_post_id GLOB '[0-9]*' ORDER BY first_seen_at DESC LIMIT 1",
            params![profile_id, h],
            |r| r.get::<_, String>(0),
        )
        .optional()?
    {
        return Ok(id);
    }
    let post_id: Option<String> = conn
        .query_row("SELECT platform_post_id FROM format_candidates WHERE profile_id = ?1 AND author_handle = ?2 COLLATE NOCASE LIMIT 1", params![profile_id, h], |r| r.get(0))
        .optional()?
        .or_else(|| insight(conn, profile_id, h).ok().flatten().and_then(|i| i.posts.first().map(|p| p.id.clone())));
    let post_id = post_id.ok_or_else(|| AppError::Validation(format!("No post by @{h} is stored yet. Use Learn from first.")))?;
    crate::publish::repo::ensure_observed(conn, profile_id, h, &post_id)
}

// --- Learn from ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Insight {
    pub handle: String,
    pub followers: Option<u64>,
    pub posts: Vec<SeenPost>,
    pub replies: Vec<SeenPost>,
    pub read_at: String,
}

fn row_to_insight(r: &rusqlite::Row) -> rusqlite::Result<Insight> {
    Ok(Insight {
        handle: r.get(0)?,
        followers: r.get::<_, Option<i64>>(1)?.map(|f| f.max(0) as u64),
        posts: serde_json::from_str(&r.get::<_, String>(2)?).unwrap_or_default(),
        replies: serde_json::from_str(&r.get::<_, String>(3)?).unwrap_or_default(),
        read_at: r.get(4)?,
    })
}

pub fn insight(conn: &Connection, profile_id: &str, handle: &str) -> AppResult<Option<Insight>> {
    Ok(conn
        .query_row(
            "SELECT handle, followers, posts_json, replies_json, read_at FROM profile_insights WHERE profile_id = ?1 AND handle = ?2",
            params![profile_id, handle.trim_start_matches('@')],
            row_to_insight,
        )
        .optional()?)
}

fn all_insights(conn: &Connection, profile_id: &str) -> AppResult<Vec<Insight>> {
    let mut st = conn.prepare("SELECT handle, followers, posts_json, replies_json, read_at FROM profile_insights WHERE profile_id = ?1")?;
    let rows = st.query_map([profile_id], row_to_insight)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub fn store_insight(conn: &Connection, profile_id: &str, i: &Insight) -> AppResult<()> {
    conn.execute(
        "INSERT INTO profile_insights (profile_id, handle, followers, posts_json, replies_json, read_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(profile_id, handle) DO UPDATE SET followers = excluded.followers, posts_json = excluded.posts_json, replies_json = excluded.replies_json, read_at = excluded.read_at",
        params![
            profile_id,
            i.handle,
            i.followers.map(|f| f as i64),
            serde_json::to_string(&i.posts).unwrap_or_else(|_| "[]".into()),
            serde_json::to_string(&i.replies).unwrap_or_else(|_| "[]".into()),
            i.read_at
        ],
    )?;
    Ok(())
}

fn units_since(conn: &Connection, profile_id: &str, since: i64, attended: Option<bool>) -> AppResult<i64> {
    Ok(conn.query_row(
        "SELECT COALESCE(SUM(units), 0) FROM profile_read_log WHERE profile_id = ?1 AND at >= ?2 AND (?3 IS NULL OR attended = ?3)",
        params![profile_id, since, attended.map(|a| a as i64)],
        |r| r.get(0),
    )?)
}

fn last_read(conn: &Connection, profile_id: &str) -> AppResult<Option<i64>> {
    Ok(conn.query_row("SELECT MAX(at) FROM profile_read_log WHERE profile_id = ?1", [profile_id], |r| r.get(0))?)
}

/// Clicked reads: one at a time, 90 s apart, 10 a day, inside the shared daily browser budget.
pub fn attended_read_allowed(conn: &Connection, profile_id: &str, now: i64) -> AppResult<Result<(), String>> {
    if last_read(conn, profile_id)?.is_some_and(|t| now - t < READ_GAP_SECS) {
        return Ok(Err("Try again in a minute.".into()));
    }
    if units_since(conn, profile_id, now - 86_400, Some(true))? / READ_UNITS >= ATTENDED_READS_PER_DAY {
        return Ok(Err("Try again later.".into()));
    }
    if !crate::analytics::pacing::can_spend(conn, profile_id, now, READ_UNITS)? {
        return Ok(Err("Try again later.".into()));
    }
    Ok(Ok(()))
}

/// Background reads: 2 units an hour and 10 a day, carved out of the analytics budget (never its reserve).
pub fn background_read_allowed(conn: &Connection, profile_id: &str, now: i64) -> AppResult<bool> {
    Ok(last_read(conn, profile_id)?.is_none_or(|t| now - t >= READ_GAP_SECS)
        && units_since(conn, profile_id, now - 3600, Some(false))? + READ_UNITS <= BG_UNITS_PER_HOUR
        && units_since(conn, profile_id, now - 86_400, Some(false))? + READ_UNITS <= BG_UNITS_PER_DAY
        && crate::analytics::pacing::can_spend_unreserved(conn, profile_id, now, READ_UNITS)?)
}

pub fn record_read(conn: &Connection, profile_id: &str, now: i64, attended: bool) -> AppResult<()> {
    conn.execute("INSERT INTO profile_read_log (profile_id, at, units, attended) VALUES (?1, ?2, ?3, ?4)", params![profile_id, now, READ_UNITS, attended as i64])?;
    crate::analytics::pacing::record_units(conn, profile_id, now, READ_UNITS, crate::analytics::pacing::UnitKind::Dom)
}

/// Read-only: the profile's recent posts and, from `/with_replies`, their replies to others.
pub async fn read_profile(browser: &BrowserService, handle: &str) -> Result<(Option<u64>, Vec<ScannedPost>, Vec<ScannedPost>), BrowserError> {
    let main = scan::scan_profile_with_followers(browser, handle).await?;
    let d = browser.lock().await;
    if !d.is_running() {
        return Err(BrowserError::Disconnected);
    }
    d.navigate(&format!("https://x.com/{handle}/with_replies")).await?;
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let mut all: Vec<RawPost> = vec![];
    for step in 0..=3 {
        let v = d.eval_json(READ_POSTS_WITH_METRICS_JS).await?;
        let batch: Vec<RawPost> = serde_json::from_value(v).map_err(|e| BrowserError::Evaluation(format!("unexpected post payload: {e}")))?;
        for p in batch {
            if !all.iter().any(|x| x.id == p.id) {
                all.push(p);
            }
        }
        if step < 3 {
            d.wheel_scroll(400.0, 500.0, 700.0).await?;
            tokio::time::sleep(Duration::from_millis(1200)).await;
        }
    }
    let replies = scan::usable_posts(all, handle).into_iter().filter(|r| !main.posts.iter().any(|p| p.id == r.id)).collect();
    Ok((main.followers, main.posts, replies))
}

/// Stores a read and passes over-performing posts to the viral detector, as a watchlist scan does.
pub fn ingest_read(conn: &Connection, profile_id: &str, handle: &str, followers: Option<u64>, posts: &[ScannedPost], replies: &[ScannedPost]) -> AppResult<Insight> {
    let i = Insight {
        handle: handle.trim_start_matches('@').to_string(),
        followers,
        posts: posts.iter().map(SeenPost::from_scanned).collect(),
        replies: replies.iter().map(SeenPost::from_scanned).collect(),
        read_at: now_rfc3339(),
    };
    store_insight(conn, profile_id, &i)?;
    if let Some(f) = followers {
        let _ = conn.execute("UPDATE creator_watchlist SET followers = ?3 WHERE profile_id = ?1 AND handle = ?2 COLLATE NOCASE", params![profile_id, i.handle, f as i64]);
    }
    let thresholds = frepo::get_thresholds(conn)?;
    for p in posts {
        let input = PostInput {
            platform_post_id: p.id.clone(),
            author_handle: p.handle.clone(),
            author_followers: followers,
            text: p.text.clone(),
            metrics: p.metrics.clone(),
            posted_at: p.posted_at.clone(),
            author_name: p.author_name.clone(),
            avatar_url: p.avatar_url.clone(),
            media: p.media.clone(),
        };
        let _ = pipeline::consider_post(conn, profile_id, &input, PostSource::Watchlist, &thresholds, false);
    }
    Ok(i)
}

/// A template candidate for one of a read profile's posts (for `Extract template` / `Write variation`).
pub fn candidate_for_post(conn: &Connection, profile_id: &str, handle: &str, post_id: &str) -> AppResult<String> {
    let i = insight(conn, profile_id, handle)?.ok_or_else(|| AppError::Validation("Read this profile first.".into()))?;
    let p = i.posts.iter().find(|p| p.id == post_id).ok_or_else(|| AppError::Validation("That post is not in the last read.".into()))?;
    let input = PostInput {
        platform_post_id: p.id.clone(),
        author_handle: i.handle.clone(),
        author_followers: i.followers,
        text: p.text.clone(),
        metrics: PostMetrics { likes: p.likes, reposts: p.reposts, replies: p.replies, bookmarks: p.bookmarks, views: p.views },
        posted_at: p.posted_at.clone(),
        ..Default::default()
    };
    existing_or_new_candidate(conn, profile_id, &input, PostSource::Watchlist)
}

pub fn existing_or_new_candidate(conn: &Connection, profile_id: &str, input: &PostInput, source: PostSource) -> AppResult<String> {
    let thresholds = frepo::get_thresholds(conn)?;
    if let Some(c) = pipeline::consider_post(conn, profile_id, input, source, &thresholds, true)?.candidate {
        return Ok(c.id);
    }
    conn.query_row(
        "SELECT id FROM format_candidates WHERE profile_id = ?1 AND platform_post_id = ?2",
        params![profile_id, input.platform_post_id],
        |r| r.get(0),
    )
    .optional()?
    .ok_or_else(|| AppError::Other("the post could not be stored".into()))
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ReplyPattern {
    pub count: usize,
    /// Replies as a share of everything they posted in the sample.
    pub share: f64,
    /// `short`, `medium` or `long`, from the median reply length.
    pub length: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Analysis {
    pub handle: String,
    pub followers: Option<u64>,
    pub read_at: Option<String>,
    pub posts_read: usize,
    pub replies_read: usize,
    pub early: bool,
    pub patterns: Vec<String>,
    pub best_posts: Vec<SeenPost>,
    /// Timestamps of their top posts and of all posts; the view turns these into a local-time sentence.
    pub top_times: Vec<String>,
    pub all_times: Vec<String>,
    pub replies: Option<ReplyPattern>,
}

pub fn hook_kind(text: &str) -> &'static str {
    let first = text.lines().find(|l| !l.trim().is_empty()).unwrap_or("").trim().to_lowercase();
    let list_lines = text.lines().filter(|l| {
        let t = l.trim_start();
        t.starts_with('-') || t.starts_with('•') || t.split_once(['.', ')']).is_some_and(|(n, _)| !n.is_empty() && n.len() <= 2 && n.chars().all(|c| c.is_ascii_digit()))
    });
    if list_lines.count() >= 3 {
        return "list";
    }
    if first.ends_with('?') {
        return "question";
    }
    let contrarian = ["unpopular opinion", "hot take", "stop ", "most people", "everyone ", "nobody ", "don't ", "you don't", "the truth"];
    if contrarian.iter().any(|c| first.starts_with(c)) {
        return "contrarian";
    }
    if first.split_whitespace().take(5).any(|w| w.chars().next().is_some_and(|c| c.is_ascii_digit())) {
        return "number";
    }
    let story = ["i ", "i'", "when i", "last week", "yesterday", "today i", "my "];
    if story.iter().any(|s| first.starts_with(s)) {
        return "story";
    }
    "statement"
}

fn hook_phrase(kind: &str) -> &'static str {
    match kind {
        "list" => "list several points",
        "question" => "open with a question",
        "contrarian" => "push against a common belief",
        "number" => "lead with a number",
        "story" => "start from their own story",
        _ => "make a plain statement",
    }
}

fn share<F: Fn(&SeenPost) -> bool>(posts: &[&SeenPost], f: F) -> f64 {
    if posts.is_empty() {
        0.0
    } else {
        posts.iter().filter(|p| f(p)).count() as f64 / posts.len() as f64
    }
}

/// What works for them, from one stored read. Plain sentences only, never causal claims.
pub fn analyze(i: &Insight) -> Analysis {
    let mut sorted: Vec<&SeenPost> = i.posts.iter().collect();
    sorted.sort_by(|a, b| b.engagements().partial_cmp(&a.engagements()).unwrap_or(std::cmp::Ordering::Equal));
    let top_n = (sorted.len() / 5).max(1).min(sorted.len());
    let top: Vec<&SeenPost> = sorted.iter().take(top_n.max(2).min(sorted.len())).copied().collect();
    let all: Vec<&SeenPost> = sorted.clone();
    let mut patterns = vec![];
    if all.len() >= 3 {
        let mut kinds: HashMap<&str, usize> = HashMap::new();
        for p in &top {
            *kinds.entry(hook_kind(&p.text)).or_default() += 1;
        }
        if let Some((kind, n)) = kinds.into_iter().max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(a.0))) {
            let overall = share(&all, |p| hook_kind(&p.text) == kind);
            if n >= 2 && (n as f64 / top.len() as f64) > overall {
                patterns.push(format!("Their best posts tend to {} ({} of the top {}).", hook_phrase(kind), n, top.len()));
            }
        }
        let media_top = share(&top, |p| p.media > 0);
        let media_all = share(&all, |p| p.media > 0);
        if (media_top - media_all).abs() >= 0.25 {
            patterns.push(if media_top > media_all { "Posts with an image or video did better for them.".into() } else { "Their text-only posts did better than posts with media.".into() });
        }
        let short_top = share(&top, |p| p.text.chars().count() < 120);
        let short_all = share(&all, |p| p.text.chars().count() < 120);
        if patterns.len() < 2 && (short_top - short_all).abs() >= 0.25 {
            patterns.push(if short_top > short_all { "Short posts (under 120 characters) did better for them.".into() } else { "Their longer posts did better than short ones.".into() });
        }
    }
    patterns.truncate(2);
    let replies = (i.replies.len() >= 10).then(|| {
        let mut lens: Vec<f64> = i.replies.iter().map(|r| r.text.chars().count() as f64).collect();
        let m = median(&mut lens).unwrap_or(0.0);
        ReplyPattern {
            count: i.replies.len(),
            share: i.replies.len() as f64 / (i.replies.len() + i.posts.len()).max(1) as f64,
            length: if m < 80.0 { "short" } else if m < 200.0 { "medium" } else { "long" }.into(),
        }
    });
    let q = sorted.len() / 4;
    Analysis {
        handle: i.handle.clone(),
        followers: i.followers,
        read_at: Some(i.read_at.clone()),
        posts_read: i.posts.len(),
        replies_read: i.replies.len(),
        early: i.posts.len() < 8,
        patterns,
        best_posts: sorted.iter().take(3).map(|p| (*p).clone()).collect(),
        top_times: sorted.iter().take(q.max(1)).filter_map(|p| p.posted_at.clone()).collect(),
        all_times: i.posts.iter().filter_map(|p| p.posted_at.clone()).collect(),
        replies,
    }
}

pub fn empty_analysis(handle: &str) -> Analysis {
    Analysis { handle: handle.trim_start_matches('@').into(), followers: None, read_at: None, posts_read: 0, replies_read: 0, early: true, patterns: vec![], best_posts: vec![], top_times: vec![], all_times: vec![], replies: None }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drafts::repo::testutil::db;
    use crate::storage::repo::save_preferences;

    const NOW: &str = "2026-12-11T10:00:00Z";

    fn now() -> i64 {
        parse_ts(NOW).unwrap()
    }

    fn post(id: &str, text: &str, days_ago: i64, likes: u64) -> SeenPost {
        SeenPost { id: id.into(), text: text.into(), posted_at: Some(format_unix(now() - days_ago * 86_400)), likes, ..Default::default() }
    }

    fn cand(handle: &str, followers: u64, posts: Vec<SeenPost>) -> Candidate {
        Candidate { handle: handle.into(), followers: Some(followers), posts, ..Default::default() }
    }

    #[test]
    fn niche_matching_uses_phrases_or_all_words() {
        assert!(matches_niche("rust", "Learning Rust this week"));
        assert!(matches_niche("local-first software", "My local-first sync software broke"));
        assert!(matches_niche("indie hacking", "indie folks love hacking on weekends"));
        assert!(!matches_niche("indie hacking", "indie music"));
        assert!(!matches_niche("  ", "anything"));
        assert_eq!(niche_key(&["Rust".into(), " rust".into(), "AI".into()]), "ai|rust");
    }

    #[test]
    fn gates_drop_thin_off_niche_dormant_and_flooding_accounts() {
        let niches = vec!["rust".to_string()];
        let on = |i: i64| post(&i.to_string(), "rust tips", i, 50);
        assert!(score(&cand("a", 1000, vec![on(1), on(2)]), &niches, None, false, now()).is_none(), "too few posts");
        assert!(score(&cand("b", 1000, vec![on(1), post("x", "cats", 2, 1), post("y", "dogs", 3, 1), post("z", "birds", 4, 1)]), &niches, None, false, now()).is_none(), "off niche");
        assert!(score(&cand("c", 1000, vec![on(20), on(21), on(22)]), &niches, None, false, now()).is_none(), "dormant");
        let flood: Vec<SeenPost> = (0..40).map(|i| SeenPost { id: i.to_string(), text: "rust".into(), posted_at: Some(format_unix(now() - i * 1800)), ..Default::default() }).collect();
        assert!(score(&cand("d", 1000, flood), &niches, None, false, now()).is_none(), "flooding");
        let s = score(&cand("e", 1000, vec![on(1), on(3), on(5)]), &niches, Some(900), false, now()).unwrap();
        assert_eq!(s.niches, vec!["rust"]);
        // likes=50 only → Research 0.7*50 / 1000 followers = 0.035 (was 0.05 at flat like weight 1.0).
        assert!((s.engagement.unwrap() - 0.035).abs() < 1e-9);
    }

    #[test]
    fn engagements_match_research_weighted_formula() {
        let p = SeenPost {
            likes: 10,
            reposts: 1,
            replies: 4,
            bookmarks: 3,
            ..Default::default()
        };
        // 5*4 + 1 + 3.5*3 + 0.7*10 = 20+1+10.5+7 = 38.5 (matches Research Sample.weighted)
        assert!((p.engagements() - 38.5).abs() < 1e-9);
        let reply_heavy = SeenPost { likes: 10, reposts: 2, replies: 20, bookmarks: 4, ..Default::default() };
        let like_heavy = SeenPost { likes: 100, reposts: 2, replies: 2, bookmarks: 4, ..Default::default() };
        // reply = 7+2+100+14 = 123; like = 70+2+10+14 = 96
        assert!(reply_heavy.engagements() > like_heavy.engagements() + 20.0);
        let old_reply = reply_heavy.likes + reply_heavy.reposts + reply_heavy.replies + reply_heavy.bookmarks;
        let old_like = like_heavy.likes + like_heavy.reposts + like_heavy.replies + like_heavy.bookmarks;
        assert!(old_like > old_reply, "fixture assumes flat sum preferred like farms");
    }

    #[test]
    fn analysis_ranks_reply_depth_above_like_farms() {
        let reply_win = SeenPost {
            id: "reply-win".into(),
            text: "11 weeks of building a sync engine".into(),
            likes: 10,
            replies: 15,
            bookmarks: 2,
            ..Default::default()
        };
        let like_farm = SeenPost {
            id: "like-farm".into(),
            text: "Shipping notes from this week".into(),
            likes: 80,
            ..Default::default()
        };
        // Flat sum: like-farm 80 > reply-win 27. Research: reply-win 89 > like-farm 56.
        let old_reply = reply_win.likes + reply_win.reposts + reply_win.replies + reply_win.bookmarks;
        let old_like = like_farm.likes + like_farm.reposts + like_farm.replies + like_farm.bookmarks;
        assert!(old_like > old_reply);
        assert!(reply_win.engagements() > like_farm.engagements());

        let mut posts: Vec<SeenPost> = (0..8)
            .map(|i| SeenPost {
                id: format!("p{i}"),
                text: "A plain statement about building.".into(),
                likes: 20,
                ..Default::default()
            })
            .collect();
        posts[0] = reply_win;
        posts[1] = like_farm;
        let a = analyze(&Insight {
            handle: "alice".into(),
            followers: Some(8000),
            posts,
            replies: vec![],
            read_at: NOW.into(),
        });
        assert_eq!(a.best_posts[0].id, "reply-win");
        assert_eq!(a.best_posts[1].id, "like-farm");
    }

    #[test]
    fn picks_at_most_eight_and_two_per_niche() {
        let s = |h: &str, n: &str, score: f64| Suggestion { handle: h.into(), name: String::new(), avatar_url: None, followers: None, niches: vec![n.into()], posts_seen: 3, posts_per_week: None, engagement: None, replied_to_you: false, worked_for_you: false, score };
        let all = vec![s("a", "rust", 0.9), s("b", "rust", 0.8), s("c", "rust", 0.7), s("d", "ai", 0.6)];
        let got: Vec<String> = pick(all).into_iter().map(|x| x.handle).collect();
        assert_eq!(got, vec!["a", "b", "d"]);
        let many: Vec<Suggestion> = (0..20).map(|i| s(&format!("h{i}"), &format!("n{i}"), i as f64)).collect();
        assert_eq!(pick(many).len(), MAX_SUGGESTIONS);
    }

    #[test]
    fn view_reads_local_data_and_respects_watch_dismiss_avoid_and_follow_memory() {
        let (conn, profile) = db();
        save_preferences(&conn, &profile, Preferences { niche_topics: vec!["rust".into()], prefer_accounts: vec![], avoid_accounts: vec!["avoided".into()], languages: vec!["en".into()] }).unwrap();
        for (k, (h, n)) in [("alice", 4), ("avoided", 4), ("thin", 1), ("dismissed", 4)].into_iter().enumerate() {
            for i in 0..n {
                conn.execute(
                    "INSERT INTO observed_posts (id, profile_id, platform_post_id, author_handle, author_followers, text, feed_source, posted_at, first_seen_at, metrics_at_capture_json)
                     VALUES (?1, ?2, ?3, ?4, 1000, 'shipping rust every day', 'for_you', ?5, ?6, '{\"likes\":30}')",
                    params![format!("{h}{i}"), profile, format!("1{k}{i}"), h, format_unix(now() - i * 86_400), NOW],
                )
                .unwrap();
            }
        }
        remember(&conn, &profile, "dismissed", "dismissed").unwrap();
        let v = view(&conn, &profile, &GrowthSettings::default(), now()).unwrap();
        assert_eq!(v.suggestions.iter().map(|s| s.handle.as_str()).collect::<Vec<_>>(), vec!["alice"]);
        assert_eq!(v.checking, 1, "thin is waiting for a read");
        assert_eq!(enrichment_queue(&conn, &profile, now()).unwrap(), vec!["thin"]);
        watch(&conn, &profile, "alice", &GrowthSettings::default()).unwrap();
        let v = view(&conn, &profile, &GrowthSettings::default(), now()).unwrap();
        assert!(v.suggestions.is_empty() && v.watching.len() == 1);
        assert!(watch(&conn, &profile, "x1", &GrowthSettings { watchlist_cap: 1, ..Default::default() }).is_err(), "cap");

        save_preferences(&conn, &profile, Preferences { niche_topics: vec!["rust".into(), "ai".into()], prefer_accounts: vec![], avoid_accounts: vec![], languages: vec!["en".into()] }).unwrap();
        let v = view(&conn, &profile, &GrowthSettings::default(), now()).unwrap();
        assert!(v.suggestions.iter().any(|s| s.handle == "dismissed"), "dismissals end when niches change");
        assert!(post_for_follow(&conn, &profile, "@alice").unwrap().starts_with("alice"));
        assert!(post_for_follow(&conn, &profile, "nobody").is_err());
    }

    #[test]
    fn follow_is_off_by_default_then_capped_and_spaced() {
        let (conn, _) = db();
        let mut s = GrowthSettings::default();
        assert!(follow_allowed(&conn, &s, now()).unwrap_err().contains("off"));
        s.follow_enabled = true;
        s.follow_daily_cap = 2;
        assert!(follow_allowed(&conn, &s, now()).is_ok());
        record_follow(&conn, now()).unwrap();
        assert_eq!(follow_allowed(&conn, &s, now() + 30).unwrap_err(), "Next follow in 60s.");
        assert!(follow_allowed(&conn, &s, now() + 91).is_ok());
        record_follow(&conn, now() + 91).unwrap();
        assert!(follow_allowed(&conn, &s, now() + 500).unwrap_err().contains("Daily follow limit"));
        assert!(follow_allowed(&conn, &s, now() + 86_500).is_ok(), "a day later");
    }

    #[test]
    fn reads_stay_inside_their_budgets() {
        let (conn, profile) = db();
        assert!(background_read_allowed(&conn, &profile, now()).unwrap());
        record_read(&conn, &profile, now(), false).unwrap();
        assert!(!background_read_allowed(&conn, &profile, now() + 600).unwrap(), "2 units an hour");
        assert!(attended_read_allowed(&conn, &profile, now() + 30).unwrap().is_err(), "90 s gap");
        assert!(attended_read_allowed(&conn, &profile, now() + 120).unwrap().is_ok());
        let shared: i64 = conn.query_row("SELECT SUM(units) FROM analytics_budget_log", [], |r| r.get(0)).unwrap();
        assert_eq!(shared, 2, "profile reads count in the shared analytics budget");
    }

    #[test]
    fn analysis_states_patterns_and_sample_honestly() {
        let mut posts: Vec<SeenPost> = (0..10).map(|i| post(&i.to_string(), "A plain statement about building.", i, 5)).collect();
        posts[0] = post("a", "11 weeks of building a sync engine", 0, 900);
        posts[1] = post("b", "3 things I learned shipping", 1, 700);
        let replies: Vec<SeenPost> = (0..12).map(|i| post(&format!("r{i}"), "Agreed, nice.", i, 1)).collect();
        let a = analyze(&Insight { handle: "alice".into(), followers: Some(8000), posts, replies, read_at: NOW.into() });
        assert!(!a.early);
        assert_eq!(a.patterns[0], "Their best posts tend to lead with a number (2 of the top 2).");
        assert_eq!(a.best_posts[0].id, "a");
        assert_eq!(a.replies.as_ref().unwrap().length, "short");
        assert_eq!(hook_kind("Unpopular opinion: tests are docs"), "contrarian");
        assert_eq!(hook_kind("Why do we ship on Fridays?"), "question");
        assert_eq!(hook_kind("- a\n- b\n- c"), "list");
        let thin = analyze(&Insight { handle: "b".into(), followers: None, posts: vec![], replies: vec![], read_at: NOW.into() });
        assert!(thin.early && thin.patterns.is_empty() && thin.replies.is_none());
    }
}
