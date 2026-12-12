//! Growth hacking > Library: keyword / @handle search for high-performing posts, save to
//! `viral_library_items`, open on X. Read-only browsing; never auto-posts. Searches spend the shared
//! analytics-style unit budget (Top+Latest or profile+/with_replies = 2 units).
//! PR2: optional exclude chips on search + on-demand "Picked for you" from niches + analytics (+ AI).

use crate::browser::service::BrowserService;
use crate::browser::BrowserError;
use crate::error::{AppError, AppResult};
use crate::formats::detect::{weighted_engagement, PostMetrics};
use crate::formats::llm::{JsonRequest, LlmError, StructuredLlm, TASK_FORMAT_EXTRACTION};
use crate::formats::scan::{parse_metrics_label, usable_posts, RawPost, ScannedPost, READ_POSTS_WITH_METRICS_JS};
use crate::guard::{extract_json, neutralize, UNTRUSTED_RULES};
use crate::scout::search::{self, Tab};
use crate::storage::repo::get_preferences;
use crate::util::{new_id, now_rfc3339};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::time::Duration;

/// One search opens two pages (Top+Latest, or profile + with_replies).
pub const SEARCH_UNITS: i64 = 2;
pub const SEARCH_GAP_SECS: i64 = 90;
pub const ATTENDED_SEARCHES_PER_DAY: i64 = 10;
pub const BG_UNITS_PER_HOUR: i64 = 2;
pub const BG_UNITS_PER_DAY: i64 = 10;
pub const MAX_RESULTS: usize = 24;
pub const MAX_EXCLUDES: usize = 20;
pub const MAX_PICKS: usize = 6;
pub const PICK_SHORTLIST: usize = 12;
const SCROLL_STEPS: usize = 3;

const PICK_SYSTEM: &str = "You rank saved viral posts for a creator's Compose inspiration. \
Return JSON only: {\"picks\":[{\"id\":\"…\",\"reason\":\"…\"}]}. \
Pick at most 6 ids from the candidate list. Reasons are one short calm clause (no hashtags, no CTAs). \
Never invent ids. Prefer niche fit and patterns that matched their own analytics.";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QueryKind {
    Keyword(String),
    Handle(String),
}

/// Leading `@` → profile top posts; otherwise a keyword search (Top then Latest).
pub fn parse_query(raw: &str) -> AppResult<QueryKind> {
    let q = raw.trim();
    if q.is_empty() {
        return Err(AppError::Validation("type a keyword or @handle".into()));
    }
    if q.starts_with('@') {
        let cleaned = crate::phase3::clean_handles(&[q.to_string()]);
        let h = cleaned.into_iter().next().ok_or_else(|| AppError::Validation("that is not an X handle".into()))?;
        return Ok(QueryKind::Handle(h));
    }
    let keywords = search::normalize_keywords(&[q.to_string()]);
    let k = keywords.into_iter().next().ok_or_else(|| AppError::Validation("type a keyword or @handle".into()))?;
    if k.chars().count() > search::MAX_KEYWORD_CHARS {
        return Err(AppError::Validation(format!("keep the keyword under {} characters", search::MAX_KEYWORD_CHARS)));
    }
    Ok(QueryKind::Keyword(k))
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LibraryItem {
    pub id: String,
    pub post_id: String,
    pub handle: String,
    pub text: String,
    pub metrics: PostMetrics,
    pub niches: Vec<String>,
    pub saved_at: String,
    pub source_query: String,
    pub author_name: String,
    pub avatar_url: Option<String>,
    pub posted_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct SearchHit {
    pub post_id: String,
    pub handle: String,
    pub text: String,
    pub metrics: PostMetrics,
    pub author_name: String,
    pub avatar_url: Option<String>,
    pub posted_at: Option<String>,
    /// Quiet one-line why this ranked (views / engagement).
    pub signal: String,
    pub saved: bool,
    pub already_engaged: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct SearchResult {
    pub query: String,
    pub kind: String,
    pub hits: Vec<SearchHit>,
    pub message: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct PickedItem {
    pub id: String,
    pub post_id: String,
    pub handle: String,
    pub text: String,
    pub metrics: PostMetrics,
    pub niches: Vec<String>,
    pub saved_at: String,
    pub source_query: String,
    pub author_name: String,
    pub avatar_url: Option<String>,
    pub posted_at: Option<String>,
    /// Quiet one-line why this was picked.
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct PickedResult {
    pub picks: Vec<PickedItem>,
    pub message: Option<String>,
    pub used_ai: bool,
}

/// Normalize exclude chips: trim, drop blanks, dedupe case-insensitively, cap count/length.
pub fn normalize_excludes(raw: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for r in raw {
        let e = r.split_whitespace().collect::<Vec<_>>().join(" ");
        let e = if e.starts_with('@') {
            format!("@{}", e.trim_start_matches('@').trim())
        } else {
            e
        };
        if e.is_empty() || e == "@" {
            continue;
        }
        let clipped: String = e.chars().take(search::MAX_KEYWORD_CHARS).collect();
        if out.iter().any(|o: &String| o.eq_ignore_ascii_case(&clipped)) {
            continue;
        }
        out.push(clipped);
        if out.len() >= MAX_EXCLUDES {
            break;
        }
    }
    out
}

/// `@handle` chips drop that author; plain chips drop posts whose text/handle contains the token.
pub fn is_excluded(exclude: &[String], handle: &str, text: &str) -> bool {
    let handle_l = handle.trim_start_matches('@').to_ascii_lowercase();
    let text_l = text.to_ascii_lowercase();
    for raw in exclude {
        let e = raw.trim();
        if e.is_empty() {
            continue;
        }
        if let Some(h) = e.strip_prefix('@') {
            let h = h.trim();
            if !h.is_empty() && handle_l == h.to_ascii_lowercase() {
                return true;
            }
            continue;
        }
        let el = e.to_ascii_lowercase();
        if handle_l == el || text_l.contains(&el) {
            return true;
        }
    }
    false
}

fn metrics_json(m: &PostMetrics) -> String {
    serde_json::to_string(m).unwrap_or_else(|_| "{}".into())
}

fn parse_metrics(raw: &str) -> PostMetrics {
    serde_json::from_str(raw).unwrap_or_default()
}

fn niches_matching(topics: &[String], text: &str) -> Vec<String> {
    topics.iter().filter(|t| super::profiles::matches_niche(t, text)).cloned().collect()
}

fn engagement_rate(m: &PostMetrics) -> f64 {
    let eng = weighted_engagement(m);
    match m.views.filter(|&v| v > 0) {
        Some(v) => eng / v as f64,
        None => eng,
    }
}

fn rank_key(m: &PostMetrics) -> (u64, i64) {
    let views = m.views.unwrap_or(0);
    let rate_bits = (engagement_rate(m) * 1_000_000.0).round() as i64;
    (views, rate_bits)
}

fn signal_line(m: &PostMetrics) -> String {
    let eng = weighted_engagement(m) as u64;
    match m.views {
        Some(v) if v > 0 => {
            let rate = (engagement_rate(m) * 100.0 * 10.0).round() / 10.0;
            format!("{} views · {:.1}% eng · {} weighted", compact(v), rate, compact(eng))
        }
        _ => format!("{} likes · {} weighted", compact(m.likes), compact(eng)),
    }
}

fn compact(n: u64) -> String {
    if n >= 1_000_000 {
        format!("{:.1}M", n as f64 / 1_000_000.0).replace(".0M", "M")
    } else if n >= 1_000 {
        format!("{:.1}K", n as f64 / 1_000.0).replace(".0K", "K")
    } else {
        n.to_string()
    }
}

/// Search-result posts: drop ads, reposts, empties; keep any author.
pub fn usable_discovery_posts(raw: Vec<RawPost>) -> Vec<ScannedPost> {
    raw.into_iter()
        .filter(|p| !p.promoted && !p.repost && !p.text.trim().is_empty() && !p.id.is_empty())
        .map(|p| ScannedPost {
            metrics: parse_metrics_label(&p.metrics),
            id: p.id,
            handle: p.handle,
            text: p.text,
            posted_at: p.time,
            author_name: p.name,
            avatar_url: p.avatar,
            media: p.media,
        })
        .collect()
}

async fn read_page(browser: &BrowserService, url: &str) -> Result<Vec<RawPost>, BrowserError> {
    let d = browser.lock().await;
    if !d.is_running() {
        return Err(BrowserError::Disconnected);
    }
    d.navigate(url).await?;
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let mut all: Vec<RawPost> = vec![];
    for step in 0..=SCROLL_STEPS {
        let v = d.eval_json(READ_POSTS_WITH_METRICS_JS).await?;
        let batch: Vec<RawPost> = serde_json::from_value(v).map_err(|e| BrowserError::Evaluation(format!("unexpected post payload: {e}")))?;
        for p in batch {
            if !all.iter().any(|x| x.id == p.id) {
                all.push(p);
            }
        }
        if step < SCROLL_STEPS {
            d.wheel_scroll(400.0, 500.0, 700.0).await?;
            tokio::time::sleep(Duration::from_millis(1200)).await;
        }
    }
    Ok(all)
}

/// Keyword: Top then Latest (Keyword Scout lane order). Handle: `/{handle}` then `/with_replies`.
pub async fn browse(browser: &BrowserService, kind: &QueryKind) -> Result<Vec<ScannedPost>, BrowserError> {
    match kind {
        QueryKind::Keyword(k) => {
            let mut posts = usable_discovery_posts(read_page(browser, &search::url(k, Tab::Top)).await?);
            let latest = usable_discovery_posts(read_page(browser, &search::url(k, Tab::Latest)).await?);
            for p in latest {
                if !posts.iter().any(|x| x.id == p.id) {
                    posts.push(p);
                }
            }
            Ok(posts)
        }
        QueryKind::Handle(h) => {
            let main = usable_posts(read_page(browser, &format!("https://x.com/{h}")).await?, h);
            let replies_page = usable_posts(read_page(browser, &format!("https://x.com/{h}/with_replies")).await?, h);
            let mut posts = main;
            for p in replies_page {
                if !posts.iter().any(|x| x.id == p.id) {
                    posts.push(p);
                }
            }
            Ok(posts)
        }
    }
}

fn last_read(conn: &Connection, profile_id: &str) -> AppResult<Option<i64>> {
    Ok(conn.query_row("SELECT MAX(at) FROM library_read_log WHERE profile_id = ?1", [profile_id], |r| r.get(0))?)
}

fn units_since(conn: &Connection, profile_id: &str, since: i64, attended: Option<bool>) -> AppResult<i64> {
    Ok(match attended {
        Some(a) => conn.query_row(
            "SELECT COALESCE(SUM(units), 0) FROM library_read_log WHERE profile_id = ?1 AND at >= ?2 AND attended = ?3",
            params![profile_id, since, a as i64],
            |r| r.get(0),
        )?,
        None => conn.query_row(
            "SELECT COALESCE(SUM(units), 0) FROM library_read_log WHERE profile_id = ?1 AND at >= ?2",
            params![profile_id, since],
            |r| r.get(0),
        )?,
    })
}

/// Clicked search: 90 s gap, 10/day, inside the shared browser budget.
pub fn attended_search_allowed(conn: &Connection, profile_id: &str, now: i64) -> AppResult<Result<(), String>> {
    if last_read(conn, profile_id)?.is_some_and(|t| now - t < SEARCH_GAP_SECS) {
        return Ok(Err("Try again in a minute.".into()));
    }
    if units_since(conn, profile_id, now - 86_400, Some(true))? / SEARCH_UNITS >= ATTENDED_SEARCHES_PER_DAY {
        return Ok(Err("Try again later.".into()));
    }
    if !crate::analytics::pacing::can_spend(conn, profile_id, now, SEARCH_UNITS)? {
        return Ok(Err("Try again later.".into()));
    }
    Ok(Ok(()))
}

/// Background niche refreshes (PR2 / worker): 2 units/hour and 10/day, never the analytics reserve.
pub fn background_search_allowed(conn: &Connection, profile_id: &str, now: i64) -> AppResult<bool> {
    Ok(last_read(conn, profile_id)?.is_none_or(|t| now - t >= SEARCH_GAP_SECS)
        && units_since(conn, profile_id, now - 3600, Some(false))? + SEARCH_UNITS <= BG_UNITS_PER_HOUR
        && units_since(conn, profile_id, now - 86_400, Some(false))? + SEARCH_UNITS <= BG_UNITS_PER_DAY
        && crate::analytics::pacing::can_spend_unreserved(conn, profile_id, now, SEARCH_UNITS)?)
}

pub fn record_search(conn: &Connection, profile_id: &str, now: i64, attended: bool, query: &str) -> AppResult<()> {
    conn.execute(
        "INSERT INTO library_read_log (profile_id, at, units, attended, query) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![profile_id, now, SEARCH_UNITS, attended as i64, query],
    )?;
    crate::analytics::pacing::record_units(conn, profile_id, now, SEARCH_UNITS, crate::analytics::pacing::UnitKind::Dom)
}

pub fn saved_ids(conn: &Connection, profile_id: &str) -> AppResult<std::collections::HashSet<String>> {
    let mut st = conn.prepare("SELECT post_id FROM viral_library_items WHERE profile_id = ?1")?;
    let rows = st.query_map([profile_id], |r| r.get(0))?;
    Ok(rows.filter_map(|r| r.ok()).collect())
}

pub fn to_hits(conn: &Connection, profile_id: &str, posts: Vec<ScannedPost>, exclude: &[String]) -> AppResult<Vec<SearchHit>> {
    let saved = saved_ids(conn, profile_id)?;
    let exclude = normalize_excludes(exclude);
    let mut hits: Vec<SearchHit> = posts
        .into_iter()
        .filter(|p| !crate::scout::repo::already_engaged(conn, profile_id, &p.id))
        .filter(|p| !is_excluded(&exclude, &p.handle, &p.text))
        .map(|p| SearchHit {
            signal: signal_line(&p.metrics),
            saved: saved.contains(&p.id),
            already_engaged: false,
            post_id: p.id,
            handle: p.handle,
            text: p.text,
            metrics: p.metrics,
            author_name: p.author_name,
            avatar_url: p.avatar_url,
            posted_at: p.posted_at,
        })
        .collect();
    hits.sort_by(|a, b| rank_key(&b.metrics).cmp(&rank_key(&a.metrics)));
    hits.truncate(MAX_RESULTS);
    Ok(hits)
}

fn pick_score(item: &LibraryItem, niches: &[String], pattern_needles: &[String]) -> (i64, u64, i64) {
    let niche_hits = niches
        .iter()
        .filter(|n| item.niches.iter().any(|i| i.eq_ignore_ascii_case(n)) || super::profiles::matches_niche(n, &item.text))
        .count() as i64;
    let text_l = item.text.to_ascii_lowercase();
    let pattern_hits = pattern_needles.iter().filter(|n| !n.is_empty() && text_l.contains(n.as_str())).count() as i64;
    let (views, rate) = rank_key(&item.metrics);
    (niche_hits * 10 + pattern_hits * 3, views, rate)
}

fn deterministic_reason(item: &LibraryItem, niches: &[String]) -> String {
    let fits: Vec<&str> = niches
        .iter()
        .filter(|n| item.niches.iter().any(|i| i.eq_ignore_ascii_case(n)) || super::profiles::matches_niche(n, &item.text))
        .map(|s| s.as_str())
        .collect();
    let mut parts = Vec::new();
    if !fits.is_empty() {
        parts.push(format!("Fits {}", fits.into_iter().take(2).collect::<Vec<_>>().join(", ")));
    } else if !item.niches.is_empty() {
        parts.push(format!("Tagged {}", item.niches.iter().take(2).cloned().collect::<Vec<_>>().join(", ")));
    }
    let sig = signal_line(&item.metrics);
    if !sig.is_empty() {
        parts.push(sig);
    }
    if parts.is_empty() {
        "Saved inspiration".into()
    } else {
        parts.join(" · ")
    }
}

/// Tokens drawn from What worked pattern sentences for a light text overlap boost.
fn pattern_needles(patterns: &[String]) -> Vec<String> {
    const STOP: &[&str] = &["posts", "with", "your", "usual", "than", "from", "that", "this", "were", "did", "better", "worse", "reached", "more", "replies"];
    let mut out = Vec::new();
    for p in patterns {
        for w in p.to_ascii_lowercase().split(|c: char| !c.is_alphanumeric() && c != '-') {
            if w.chars().count() < 4 || STOP.contains(&w) {
                continue;
            }
            if !out.iter().any(|o: &String| o == w) {
                out.push(w.to_string());
            }
            if out.len() >= 24 {
                return out;
            }
        }
    }
    out
}

fn to_picked(item: LibraryItem, reason: String) -> PickedItem {
    PickedItem {
        id: item.id,
        post_id: item.post_id,
        handle: item.handle,
        text: item.text,
        metrics: item.metrics,
        niches: item.niches,
        saved_at: item.saved_at,
        source_query: item.source_query,
        author_name: item.author_name,
        avatar_url: item.avatar_url,
        posted_at: item.posted_at,
        reason,
    }
}

/// Rank saved library items by niches + analytics patterns (deterministic shortlist).
pub fn shortlist_picks(conn: &Connection, profile_id: &str) -> AppResult<(Vec<LibraryItem>, Vec<String>, Vec<String>)> {
    let prefs = get_preferences(conn, profile_id)?.unwrap_or_default();
    let niches = prefs.niche_topics;
    let ww = super::what_worked::view(conn, profile_id)?;
    let patterns: Vec<String> = ww.patterns.into_iter().map(|p| p.text).collect();
    let needles = pattern_needles(&patterns);
    let mut items = list(conn, profile_id, None)?;
    items.sort_by(|a, b| pick_score(b, &niches, &needles).cmp(&pick_score(a, &niches, &needles)));
    items.truncate(PICK_SHORTLIST);
    Ok((items, niches, patterns))
}

fn build_pick_user(niches: &[String], patterns: &[String], candidates: &[LibraryItem]) -> String {
    let mut s = String::new();
    s.push_str("Niches: ");
    if niches.is_empty() {
        s.push_str("(none set)");
    } else {
        s.push_str(&niches.join(", "));
    }
    s.push('\n');
    if !patterns.is_empty() {
        s.push_str("What worked for them:\n");
        for p in patterns.iter().take(3) {
            s.push_str("- ");
            s.push_str(&neutralize(p));
            s.push('\n');
        }
    }
    s.push_str("Candidates (pick by id):\n");
    for (i, c) in candidates.iter().enumerate() {
        let text = neutralize(&c.text);
        let niche = if c.niches.is_empty() {
            String::new()
        } else {
            format!(" niches={}", c.niches.join("|"))
        };
        s.push_str(&format!(
            "{}. id={} @{} views={} likes={}{}\n{}\n",
            i + 1,
            c.id,
            c.handle,
            c.metrics.views.unwrap_or(0),
            c.metrics.likes,
            niche,
            text
        ));
    }
    s.push_str("\nReturn JSON {\"picks\":[{\"id\":\"…\",\"reason\":\"…\"}]} with at most 6 picks.");
    s
}

fn parse_ai_picks(raw: &str, candidates: &[LibraryItem]) -> Vec<PickedItem> {
    let Some(v) = extract_json(raw) else {
        return vec![];
    };
    let arr = v.get("picks").and_then(|p| p.as_array()).cloned().unwrap_or_default();
    let mut out = Vec::new();
    for entry in arr {
        let id = entry.get("id").and_then(|x| x.as_str()).unwrap_or("").trim();
        let reason = entry.get("reason").and_then(|x| x.as_str()).unwrap_or("").trim();
        if id.is_empty() {
            continue;
        }
        let Some(item) = candidates.iter().find(|c| c.id == id) else {
            continue;
        };
        if out.iter().any(|p: &PickedItem| p.id == item.id) {
            continue;
        }
        let reason = if reason.is_empty() {
            deterministic_reason(item, &[])
        } else {
            neutralize(reason).chars().take(120).collect()
        };
        out.push(to_picked(item.clone(), reason));
        if out.len() >= MAX_PICKS {
            break;
        }
    }
    out
}

fn deterministic_picks(items: Vec<LibraryItem>, niches: &[String]) -> Vec<PickedItem> {
    items
        .into_iter()
        .take(MAX_PICKS)
        .map(|i| {
            let reason = deterministic_reason(&i, niches);
            to_picked(i, reason)
        })
        .collect()
}

/// On-demand "Picked for you": niches + What worked, optionally reordered by the Research model.
/// Call [`shortlist_picks`] under the DB lock, then this without holding it.
pub async fn rank_picks(candidates: Vec<LibraryItem>, niches: Vec<String>, patterns: Vec<String>, llm: &dyn StructuredLlm) -> AppResult<PickedResult> {
    if candidates.is_empty() {
        return Ok(PickedResult {
            picks: vec![],
            message: Some("Save a few strong posts first, then refresh picks.".into()),
            used_ai: false,
        });
    }
    let system = format!("{PICK_SYSTEM}\n\n{UNTRUSTED_RULES}");
    let user = build_pick_user(&niches, &patterns, &candidates);
    match llm
        .complete_json(JsonRequest {
            task: TASK_FORMAT_EXTRACTION,
            system,
            user,
            slots: None,
        })
        .await
    {
        Ok(raw) => {
            let picks = parse_ai_picks(&raw, &candidates);
            if picks.is_empty() {
                Ok(PickedResult {
                    picks: deterministic_picks(candidates, &niches),
                    message: Some("Used niche ranking — the model returned nothing usable.".into()),
                    used_ai: false,
                })
            } else {
                Ok(PickedResult {
                    picks,
                    message: None,
                    used_ai: true,
                })
            }
        }
        Err(LlmError::NoModel(_)) => Ok(PickedResult {
            picks: deterministic_picks(candidates, &niches),
            message: Some("Ranked from your niches and What worked. Choose a format-extraction model in Settings for AI picks.".into()),
            used_ai: false,
        }),
        Err(_) => Ok(PickedResult {
            picks: deterministic_picks(candidates, &niches),
            message: Some("Ranked from your niches and What worked — AI pick unavailable just now.".into()),
            used_ai: false,
        }),
    }
}

pub async fn picked(conn: &Connection, profile_id: &str, llm: &dyn StructuredLlm) -> AppResult<PickedResult> {
    let (candidates, niches, patterns) = shortlist_picks(conn, profile_id)?;
    rank_picks(candidates, niches, patterns, llm).await
}

pub fn list(conn: &Connection, profile_id: &str, query: Option<&str>) -> AppResult<Vec<LibraryItem>> {
    let q = query.map(str::trim).filter(|s| !s.is_empty());
    let mut st = conn.prepare(
        "SELECT id, post_id, handle, text, metrics_json, niches_json, saved_at, source_query, author_name, avatar_url, posted_at
         FROM viral_library_items WHERE profile_id = ?1 ORDER BY saved_at DESC",
    )?;
    let rows = st.query_map([profile_id], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, String>(4)?,
            r.get::<_, String>(5)?,
            r.get::<_, String>(6)?,
            r.get::<_, String>(7)?,
            r.get::<_, String>(8)?,
            r.get::<_, Option<String>>(9)?,
            r.get::<_, Option<String>>(10)?,
        ))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (id, post_id, handle, text, metrics, niches, saved_at, source_query, author_name, avatar_url, posted_at) = row?;
        let niches: Vec<String> = serde_json::from_str(&niches).unwrap_or_default();
        if let Some(q) = q {
            let ql = q.to_ascii_lowercase();
            let hay = format!("{handle} {text} {source_query} {}", niches.join(" ")).to_ascii_lowercase();
            if !hay.contains(&ql) {
                continue;
            }
        }
        out.push(LibraryItem {
            id,
            post_id,
            handle,
            text,
            metrics: parse_metrics(&metrics),
            niches,
            saved_at,
            source_query,
            author_name,
            avatar_url,
            posted_at,
        });
    }
    Ok(out)
}

#[derive(Debug, Clone, Deserialize)]
pub struct SaveInput {
    pub post_id: String,
    pub handle: String,
    pub text: String,
    pub metrics: PostMetrics,
    pub source_query: String,
    #[serde(default)]
    pub author_name: String,
    #[serde(default)]
    pub avatar_url: Option<String>,
    #[serde(default)]
    pub posted_at: Option<String>,
}

pub fn save(conn: &Connection, profile_id: &str, input: SaveInput) -> AppResult<LibraryItem> {
    let post_id = input.post_id.trim().to_string();
    let handle = input.handle.trim().trim_start_matches('@').to_string();
    if post_id.is_empty() || handle.is_empty() {
        return Err(AppError::Validation("pick a post to save".into()));
    }
    if let Some(existing) = conn
        .query_row(
            "SELECT id FROM viral_library_items WHERE profile_id = ?1 AND post_id = ?2",
            params![profile_id, post_id],
            |r| r.get::<_, String>(0),
        )
        .optional()?
    {
        return list(conn, profile_id, None)?
            .into_iter()
            .find(|i| i.id == existing)
            .ok_or_else(|| AppError::Other("saved post missing".into()));
    }
    let prefs = get_preferences(conn, profile_id)?.unwrap_or_default();
    let niches = niches_matching(&prefs.niche_topics, &input.text);
    let id = new_id();
    let saved_at = now_rfc3339();
    conn.execute(
        "INSERT INTO viral_library_items
         (id, profile_id, post_id, handle, text, metrics_json, niches_json, saved_at, source_query, author_name, avatar_url, posted_at)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",
        params![
            id,
            profile_id,
            post_id,
            handle,
            input.text,
            metrics_json(&input.metrics),
            serde_json::to_string(&niches).unwrap_or_else(|_| "[]".into()),
            saved_at,
            input.source_query.trim(),
            input.author_name,
            input.avatar_url,
            input.posted_at,
        ],
    )?;
    Ok(LibraryItem {
        id,
        post_id,
        handle,
        text: input.text,
        metrics: input.metrics,
        niches,
        saved_at,
        source_query: input.source_query.trim().to_string(),
        author_name: input.author_name,
        avatar_url: input.avatar_url,
        posted_at: input.posted_at,
    })
}

pub fn unsave(conn: &Connection, profile_id: &str, id: &str) -> AppResult<()> {
    let n = conn.execute("DELETE FROM viral_library_items WHERE profile_id = ?1 AND id = ?2", params![profile_id, id])?;
    if n == 0 {
        return Err(AppError::Validation("that saved post is gone".into()));
    }
    Ok(())
}

/// Fields for turning a library hit / saved row into a format candidate (Rewrite → Compose).
#[derive(Debug, Clone, Deserialize)]
pub struct CandidateInput {
    pub post_id: String,
    pub handle: String,
    pub text: String,
    pub metrics: PostMetrics,
    #[serde(default)]
    pub author_name: String,
    #[serde(default)]
    pub avatar_url: Option<String>,
    #[serde(default)]
    pub posted_at: Option<String>,
}

/// Force-stores a format candidate from a library post so `creator_variation` can rewrite it into
/// editable Compose drafts. Never publishes.
pub fn candidate_from_post(conn: &Connection, profile_id: &str, input: CandidateInput) -> AppResult<String> {
    use crate::formats::pipeline::{PostInput, PostSource};
    use crate::growth::profiles::existing_or_new_candidate;

    let post_id = input.post_id.trim().to_string();
    let handle = input.handle.trim().trim_start_matches('@').to_string();
    if post_id.is_empty() || handle.is_empty() {
        return Err(AppError::Validation("pick a post to rewrite".into()));
    }
    if input.text.trim().is_empty() {
        return Err(AppError::Validation("that post has no text to rewrite".into()));
    }
    let post = PostInput {
        platform_post_id: post_id,
        author_handle: handle,
        text: input.text,
        metrics: input.metrics,
        posted_at: input.posted_at,
        author_name: input.author_name,
        avatar_url: input.avatar_url,
        ..Default::default()
    };
    existing_or_new_candidate(conn, profile_id, &post, PostSource::Manual)
}

/// Same as [`candidate_from_post`], but loads fields from a saved library row.
pub fn candidate_for_item(conn: &Connection, profile_id: &str, id: &str) -> AppResult<String> {
    let item = list(conn, profile_id, None)?
        .into_iter()
        .find(|i| i.id == id)
        .ok_or_else(|| AppError::Validation("that saved post is gone".into()))?;
    candidate_from_post(
        conn,
        profile_id,
        CandidateInput {
            post_id: item.post_id,
            handle: item.handle,
            text: item.text,
            metrics: item.metrics,
            author_name: item.author_name,
            avatar_url: item.avatar_url,
            posted_at: item.posted_at,
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drafts::repo::testutil::{acknowledge, db};

    #[test]
    fn at_prefix_is_a_handle_otherwise_a_keyword() {
        assert_eq!(parse_query("@Naval").unwrap(), QueryKind::Handle("Naval".into()));
        assert_eq!(parse_query("  local-first ").unwrap(), QueryKind::Keyword("local-first".into()));
        assert!(parse_query("").is_err());
        assert!(parse_query("@").is_err());
        assert!(parse_query("@not a handle!!").is_err());
    }

    #[test]
    fn discovery_posts_drop_ads_reposts_and_empties_but_keep_any_author() {
        let raw = |id: &str, handle: &str, text: &str, promoted: bool, repost: bool| RawPost {
            id: id.into(),
            handle: handle.into(),
            text: text.into(),
            promoted,
            repost,
            metrics: "1.2K likes, 40K views".into(),
            time: None,
            name: "N".into(),
            avatar: None,
            media: vec![],
        };
        let posts = usable_discovery_posts(vec![
            raw("1", "a", "keep", false, false),
            raw("2", "b", "ad", true, false),
            raw("3", "c", "rt", false, true),
            raw("4", "d", "  ", false, false),
        ]);
        assert_eq!(posts.len(), 1);
        assert_eq!(posts[0].id, "1");
        assert_eq!(posts[0].metrics.likes, 1200);
        assert_eq!(posts[0].metrics.views, Some(40_000));
    }

    #[test]
    fn hits_rank_by_views_then_engagement_and_skip_engaged() {
        let (conn, profile) = db();
        acknowledge(&conn);
        let mk = |id: &str, views: Option<u64>, likes: u64| ScannedPost {
            id: id.into(),
            handle: "x".into(),
            text: format!("post {id}"),
            posted_at: None,
            metrics: PostMetrics { likes, reposts: 0, replies: 0, bookmarks: 0, views },
            author_name: String::new(),
            avatar_url: None,
            media: vec![],
        };
        crate::publish::repo::record_event(&conn, &profile, "skip-me", "reply", "publish", true).unwrap();
        assert!(crate::scout::repo::already_engaged(&conn, &profile, "skip-me"));

        let hits = to_hits(
            &conn,
            &profile,
            vec![mk("low", Some(1_000), 50), mk("high", Some(90_000), 40), mk("skip-me", Some(999_000), 9), mk("mid", None, 800)],
            &[],
        )
        .unwrap();
        assert_eq!(hits.iter().map(|h| h.post_id.as_str()).collect::<Vec<_>>(), vec!["high", "low", "mid"]);
        assert!(hits[0].signal.contains("views"));
    }

    #[test]
    fn exclude_chips_drop_people_and_keyword_matches() {
        assert!(is_excluded(&["@Alice".into()], "alice", "hello rust"));
        assert!(!is_excluded(&["@Alice".into()], "bob", "hello alice"));
        assert!(is_excluded(&["crypto".into()], "bob", "Talking crypto today"));
        assert!(is_excluded(&["bob".into()], "bob", "unrelated"));
        assert_eq!(normalize_excludes(&["  @Alice ".into(), "@alice".into(), "".into(), "rust".into()]), vec!["@Alice", "rust"]);
    }

    #[test]
    fn exclude_filters_search_hits() {
        let (conn, profile) = db();
        acknowledge(&conn);
        let mk = |id: &str, handle: &str, text: &str| ScannedPost {
            id: id.into(),
            handle: handle.into(),
            text: text.into(),
            posted_at: None,
            metrics: PostMetrics { likes: 10, reposts: 0, replies: 0, bookmarks: 0, views: Some(5_000) },
            author_name: String::new(),
            avatar_url: None,
            media: vec![],
        };
        let hits = to_hits(
            &conn,
            &profile,
            vec![mk("1", "alice", "shipping rust"), mk("2", "bob", "crypto tip"), mk("3", "cara", "local-first tools")],
            &["@bob".into(), "crypto".into()],
        )
        .unwrap();
        assert_eq!(hits.iter().map(|h| h.post_id.as_str()).collect::<Vec<_>>(), vec!["1", "3"]);
    }

    #[tokio::test]
    async fn picked_ranks_by_niche_without_model_and_with_ai() {
        use crate::formats::llm::testing::ScriptedLlm;
        use crate::storage::repo::{save_preferences, Preferences};

        let (conn, profile) = db();
        acknowledge(&conn);
        save_preferences(
            &conn,
            &profile,
            Preferences {
                niche_topics: vec!["rust".into()],
                ..Default::default()
            },
        )
        .unwrap();
        let save_one = |post_id: &str, text: &str, views: u64| {
            save(
                &conn,
                &profile,
                SaveInput {
                    post_id: post_id.into(),
                    handle: "alice".into(),
                    text: text.into(),
                    metrics: PostMetrics { likes: 20, reposts: 1, replies: 2, bookmarks: 3, views: Some(views) },
                    source_query: "rust".into(),
                    author_name: "Alice".into(),
                    avatar_url: None,
                    posted_at: None,
                },
            )
            .unwrap()
        };
        save_one("1", "cats and dogs only", 99_000);
        save_one("2", "shipping rust tools locally", 8_000);

        let none = crate::formats::llm::UnconfiguredLlm;
        let det = picked(&conn, &profile, &none).await.unwrap();
        assert!(!det.used_ai);
        assert_eq!(det.picks[0].post_id, "2");
        assert!(det.picks[0].reason.to_ascii_lowercase().contains("rust"));

        let rust_id = list(&conn, &profile, None).unwrap().into_iter().find(|i| i.post_id == "2").unwrap().id;
        let reply = format!(r#"{{"picks":[{{"id":"{rust_id}","reason":"Strong niche fit"}}]}}"#);
        let llm = ScriptedLlm::with(vec![Ok(reply.as_str())]);
        let ai = picked(&conn, &profile, &llm).await.unwrap();
        assert!(ai.used_ai);
        assert_eq!(ai.picks.len(), 1);
        assert_eq!(ai.picks[0].id, rust_id);
        assert_eq!(ai.picks[0].reason, "Strong niche fit");
    }

    #[test]
    fn save_list_unsave_and_budget_gate() {
        let (conn, profile) = db();
        acknowledge(&conn);
        let now = 1_700_000_000i64;
        assert!(attended_search_allowed(&conn, &profile, now).unwrap().is_ok());
        record_search(&conn, &profile, now, true, "rust").unwrap();
        assert!(attended_search_allowed(&conn, &profile, now + 30).unwrap().is_err());
        assert!(attended_search_allowed(&conn, &profile, now + 100).unwrap().is_ok());
        assert!(background_search_allowed(&conn, &profile, now + 100).unwrap());

        let item = save(
            &conn,
            &profile,
            SaveInput {
                post_id: "99".into(),
                handle: "@alice".into(),
                text: "shipping local-first rust tools".into(),
                metrics: PostMetrics { likes: 10, reposts: 1, replies: 2, bookmarks: 3, views: Some(5000) },
                source_query: "rust".into(),
                author_name: "Alice".into(),
                avatar_url: None,
                posted_at: Some("2026-12-01T00:00:00Z".into()),
            },
        )
        .unwrap();
        assert_eq!(item.handle, "alice");
        assert_eq!(list(&conn, &profile, Some("local")).unwrap().len(), 1);
        assert_eq!(list(&conn, &profile, Some("zzz")).unwrap().len(), 0);
        let again = save(
            &conn,
            &profile,
            SaveInput {
                post_id: "99".into(),
                handle: "alice".into(),
                text: "shipping local-first rust tools".into(),
                metrics: PostMetrics::default(),
                source_query: "rust".into(),
                author_name: String::new(),
                avatar_url: None,
                posted_at: None,
            },
        )
        .unwrap();
        assert_eq!(again.id, item.id);
        unsave(&conn, &profile, &item.id).unwrap();
        assert!(list(&conn, &profile, None).unwrap().is_empty());
    }

    #[test]
    fn candidate_from_library_post_is_force_stored_for_rewrite() {
        let (conn, profile) = db();
        acknowledge(&conn);
        let item = save(
            &conn,
            &profile,
            SaveInput {
                post_id: "lib-42".into(),
                handle: "naval".into(),
                text: "Specific knowledge is knowledge you cannot be trained for.".into(),
                metrics: PostMetrics { likes: 5, reposts: 0, replies: 0, bookmarks: 1, views: Some(400) },
                source_query: "@naval".into(),
                author_name: "Naval".into(),
                avatar_url: None,
                posted_at: Some("2026-12-01T00:00:00Z".into()),
            },
        )
        .unwrap();
        let id = candidate_for_item(&conn, &profile, &item.id).unwrap();
        assert!(!id.is_empty());
        let again = candidate_from_post(
            &conn,
            &profile,
            CandidateInput {
                post_id: "lib-42".into(),
                handle: "naval".into(),
                text: "Specific knowledge is knowledge you cannot be trained for.".into(),
                metrics: PostMetrics::default(),
                author_name: String::new(),
                avatar_url: None,
                posted_at: None,
            },
        )
        .unwrap();
        assert_eq!(again, id);
        assert!(candidate_for_item(&conn, &profile, "missing").is_err());
        assert!(candidate_from_post(
            &conn,
            &profile,
            CandidateInput {
                post_id: "x".into(),
                handle: "y".into(),
                text: "   ".into(),
                metrics: PostMetrics::default(),
                author_name: String::new(),
                avatar_url: None,
                posted_at: None,
            },
        )
        .is_err());
    }
}
