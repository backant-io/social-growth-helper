//! First hour: watches our own fresh posts and lists other people's replies under them so we can answer fast.
//! Replies are stored as `observed_posts` (feed_source `own_thread`) and answered through the normal reply draft
//! and publish pipeline. They never get a `scout_evaluations` row, so they never enter the Scout queue.

use crate::browser::service::BrowserService;
use crate::browser::BrowserError;
use crate::drafts::repo as drepo;
use crate::error::{AppError, AppResult};
use crate::formats::scan::{parse_metrics_label, RawPost, READ_POSTS_WITH_METRICS_JS};
use crate::learning::outcomes::parse_ts;
use crate::scout::model::MediaItem;
use crate::util::{format_unix, new_id, now_rfc3339};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use std::time::Duration;

pub const FEED_SOURCE: &str = "own_thread";
/// The first hour is hot; after that the post cools until it retires at 24 hours.
pub const HOT_SECS: i64 = 3600;
pub const RETIRE_SECS: i64 = 24 * 3600;
/// Check cadence. Attended checks (the view is open) are the 60-90 s envelope; background checks are slower.
pub const ATTENDED_HOT_GAP: i64 = 60;
pub const BACKGROUND_HOT_GAP: i64 = 180;
pub const COOLING_GAP: i64 = 15 * 60;
/// How many unanswered replies get a draft written automatically while the post is hot.
pub const PRE_DRAFT: usize = 3;
const SCROLL_ROUNDS: usize = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Phase {
    Hot,
    Cooling,
    Retired,
}

pub fn phase(published_at: &str, now: i64) -> Phase {
    let age = parse_ts(published_at).map(|t| now - t).unwrap_or(i64::MAX);
    if age < HOT_SECS {
        Phase::Hot
    } else if age < RETIRE_SECS {
        Phase::Cooling
    } else {
        Phase::Retired
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct WatchedPost {
    pub id: String,
    pub platform_post_id: String,
    pub handle: String,
    pub text: String,
    pub published_at: String,
    pub source: String,
    pub last_checked_at: Option<String>,
    pub check_error: Option<String>,
}

fn row_to_watched(r: &rusqlite::Row) -> rusqlite::Result<WatchedPost> {
    Ok(WatchedPost {
        id: r.get(0)?,
        platform_post_id: r.get(1)?,
        handle: r.get(2)?,
        text: r.get(3)?,
        published_at: r.get(4)?,
        source: r.get(5)?,
        last_checked_at: r.get(6)?,
        check_error: r.get(7)?,
    })
}

const WATCHED_COLS: &str = "id, platform_post_id, handle, text, published_at, source, last_checked_at, check_error";

fn clean_handle(h: &str) -> Option<String> {
    let h = h.trim().trim_start_matches('@');
    ((1..=15).contains(&h.len()) && h.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')).then(|| h.to_string())
}

/// Registers a post to watch. Registering the same post twice keeps the first entry.
pub fn register(conn: &Connection, profile_id: &str, post_id: &str, handle: &str, text: &str, published_at: &str, source: &str) -> AppResult<WatchedPost> {
    let handle = clean_handle(handle).ok_or_else(|| AppError::Validation("that post has no valid author handle".into()))?;
    if post_id.is_empty() || !post_id.chars().all(|c| c.is_ascii_digit()) {
        return Err(AppError::Validation("that post id is not valid".into()));
    }
    conn.execute(
        "INSERT OR IGNORE INTO own_watched_posts (id, profile_id, platform_post_id, handle, text, published_at, source, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![new_id(), profile_id, post_id, handle, text, published_at, source, now_rfc3339()],
    )?;
    Ok(conn.query_row(
        &format!("SELECT {WATCHED_COLS} FROM own_watched_posts WHERE profile_id = ?1 AND platform_post_id = ?2"),
        params![profile_id, post_id],
        row_to_watched,
    )?)
}

/// After a Creator post publishes: watch it if X gave us its id. Our handle comes from the permalink.
pub fn register_from_ogc(conn: &Connection, profile_id: &str, draft_id: &str) -> AppResult<Option<WatchedPost>> {
    type DraftRow = (String, Option<String>, Option<String>, Option<String>, String);
    let row: Option<DraftRow> = conn
        .query_row(
            "SELECT status, published_post_id, published_url, published_at, edited_text FROM ogc_drafts WHERE id = ?1 AND profile_id = ?2",
            params![draft_id, profile_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .optional()?;
    let Some((status, Some(post_id), url, published_at, text)) = row else { return Ok(None) };
    if status != "published" {
        return Ok(None);
    }
    let handle = url
        .as_deref()
        .and_then(|u| crate::publish::checklist::parse_post_url(u).ok())
        .map(|(h, _)| h)
        .filter(|h| h != "i")
        .or(crate::analytics::ingest::profile_handle(conn, profile_id)?);
    let Some(handle) = handle else { return Ok(None) };
    register(conn, profile_id, &post_id, &handle, &text, &published_at.unwrap_or_else(now_rfc3339), "creator").map(Some)
}

/// `Watch a post` by link, for posts made outside the app. The clock starts now.
pub fn watch_link(conn: &Connection, profile_id: &str, url: &str) -> AppResult<WatchedPost> {
    let (handle, id) = crate::publish::checklist::parse_post_url(url)?;
    if let Some(own) = crate::analytics::ingest::profile_handle(conn, profile_id)? {
        if !own.eq_ignore_ascii_case(&handle) {
            return Err(AppError::Validation(format!("First hour watches your own posts. That link is by @{handle}.")));
        }
    }
    register(conn, profile_id, &id, &handle, "", &now_rfc3339(), "manual")
}

pub fn watched(conn: &Connection, profile_id: &str, now: i64) -> AppResult<Vec<WatchedPost>> {
    let since = format_unix(now - RETIRE_SECS);
    let mut st = conn.prepare(&format!(
        "SELECT {WATCHED_COLS} FROM own_watched_posts WHERE profile_id = ?1 AND published_at >= ?2 ORDER BY published_at DESC"
    ))?;
    let rows = st.query_map(params![profile_id, since], row_to_watched)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Posts that are due for a read now. `attended` means the First hour view is open.
pub fn due(conn: &Connection, profile_id: &str, now: i64, attended: bool) -> AppResult<Vec<WatchedPost>> {
    Ok(watched(conn, profile_id, now)?
        .into_iter()
        .filter(|w| {
            let gap = match phase(&w.published_at, now) {
                Phase::Hot if attended => ATTENDED_HOT_GAP,
                Phase::Hot => BACKGROUND_HOT_GAP,
                Phase::Cooling => COOLING_GAP,
                Phase::Retired => return false,
            };
            w.last_checked_at.as_deref().and_then(parse_ts).map(|t| now - t >= gap).unwrap_or(true)
        })
        .collect())
}

/// Stores replies by other people under `w`. Returns how many are new.
pub fn store_replies(conn: &Connection, profile_id: &str, w: &WatchedPost, raw: &[RawPost]) -> AppResult<usize> {
    let mut fresh = 0;
    for p in raw {
        if p.promoted || p.id == w.platform_post_id || p.handle.eq_ignore_ascii_case(&w.handle) || p.text.trim().is_empty() {
            continue;
        }
        if !p.id.chars().all(|c| c.is_ascii_digit()) || clean_handle(&p.handle).is_none() {
            continue;
        }
        let m = parse_metrics_label(&p.metrics);
        let metrics = serde_json::json!({ "replies": m.replies, "reposts": m.reposts, "likes": m.likes, "bookmarks": m.bookmarks, "views": m.views.unwrap_or(0) });
        let media = serde_json::to_string(&p.media).unwrap_or_else(|_| "[]".into());
        let existing: Option<String> = conn
            .query_row("SELECT id FROM observed_posts WHERE profile_id = ?1 AND platform_post_id = ?2", params![profile_id, p.id], |r| r.get(0))
            .optional()?;
        let observed = match existing {
            Some(id) => {
                conn.execute("UPDATE observed_posts SET metrics_at_capture_json = ?2 WHERE id = ?1", params![id, metrics.to_string()])?;
                id
            }
            None => {
                let id = new_id();
                conn.execute(
                    "INSERT INTO observed_posts (id, profile_id, platform_post_id, author_handle, author_display_name, text, has_media, media_json,
                        feed_source, posted_at, first_seen_at, metrics_at_capture_json, author_avatar_url)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
                    params![
                        id,
                        profile_id,
                        p.id,
                        p.handle,
                        (!p.name.is_empty()).then_some(&p.name),
                        p.text,
                        (!p.media.is_empty()) as i64,
                        media,
                        FEED_SOURCE,
                        p.time,
                        now_rfc3339(),
                        metrics.to_string(),
                        p.avatar
                    ],
                )?;
                id
            }
        };
        fresh += conn.execute(
            "INSERT OR IGNORE INTO first_hour_replies (id, profile_id, watched_post_id, observed_post_id, first_seen_at) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![new_id(), profile_id, w.id, observed, now_rfc3339()],
        )?;
    }
    Ok(fresh)
}

pub fn mark_checked(conn: &Connection, watched_id: &str, error: Option<&str>) -> AppResult<()> {
    conn.execute("UPDATE own_watched_posts SET last_checked_at = ?2, check_error = ?3 WHERE id = ?1", params![watched_id, now_rfc3339(), error])?;
    Ok(())
}

/// Read-only: opens the post and reads the replies it renders.
pub async fn read_thread(browser: &BrowserService, handle: &str, post_id: &str) -> Result<Vec<RawPost>, BrowserError> {
    let d = browser.lock().await;
    if !d.is_running() {
        return Err(BrowserError::Disconnected);
    }
    d.navigate(&format!("https://x.com/{handle}/status/{post_id}")).await?;
    tokio::time::sleep(Duration::from_millis(1800)).await;
    let mut all: Vec<RawPost> = vec![];
    for round in 0..=SCROLL_ROUNDS {
        let v = d.eval_json(READ_POSTS_WITH_METRICS_JS).await?;
        let batch: Vec<RawPost> = serde_json::from_value(v).map_err(|e| BrowserError::Evaluation(format!("unexpected reply payload: {e}")))?;
        for p in batch {
            if !all.iter().any(|x| x.id == p.id) {
                all.push(p);
            }
        }
        if round < SCROLL_ROUNDS {
            d.wheel_scroll(400.0, 500.0, 700.0).await?;
            tokio::time::sleep(Duration::from_millis(1200)).await;
        }
    }
    Ok(all)
}

#[derive(Debug, Clone, Serialize)]
pub struct ReplyRow {
    pub reply_id: String,
    pub observed_id: String,
    pub platform_post_id: String,
    pub handle: String,
    pub author_name: String,
    pub avatar_url: Option<String>,
    pub text: String,
    pub posted_at: Option<String>,
    pub likes: u64,
    pub media: Vec<MediaItem>,
    pub question: bool,
    pub skipped: bool,
    pub draft_id: Option<String>,
    pub draft_text: Option<String>,
    pub draft_status: Option<String>,
    pub draft_error: Option<String>,
    pub draft_published_url: Option<String>,
    /// Pre-draft this reply automatically (one of the top unanswered replies while the post is hot).
    pub auto_draft: bool,
}

impl ReplyRow {
    pub fn answered(&self) -> bool {
        self.draft_status.as_deref() == Some("published")
    }
    pub fn sending(&self) -> bool {
        matches!(self.draft_status.as_deref(), Some("queued_for_publish" | "publishing"))
    }
    fn waiting(&self) -> bool {
        !self.skipped && !self.answered() && !self.sending()
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct FirstHourPost {
    pub post: WatchedPost,
    pub phase: Phase,
    pub replies: Vec<ReplyRow>,
    pub waiting: usize,
}

pub fn is_question(text: &str) -> bool {
    text.contains('?')
}

/// Order: waiting replies first, questions first among them, then the most liked, then the oldest (it has waited
/// longest). Answered and skipped replies sink to the bottom.
pub fn rank(rows: &mut [ReplyRow]) {
    rows.sort_by(|a, b| {
        b.waiting()
            .cmp(&a.waiting())
            .then(b.question.cmp(&a.question))
            .then(b.likes.cmp(&a.likes))
            .then(a.posted_at.cmp(&b.posted_at))
    });
}

fn replies_for(conn: &Connection, watched_id: &str) -> AppResult<Vec<ReplyRow>> {
    let mut st = conn.prepare(
        "SELECT r.id, o.id, o.platform_post_id, o.author_handle, COALESCE(o.author_display_name, ''), o.author_avatar_url, o.text, o.posted_at,
                o.metrics_at_capture_json, o.media_json, r.skipped,
                d.id, d.edited_text, d.status, d.error_message, d.published_url
         FROM first_hour_replies r
         JOIN observed_posts o ON o.id = r.observed_post_id
         LEFT JOIN reply_drafts d ON d.id = (SELECT id FROM reply_drafts WHERE observed_post_id = o.id AND status <> 'discarded' ORDER BY created_at DESC LIMIT 1)
         WHERE r.watched_post_id = ?1",
    )?;
    let rows = st.query_map([watched_id], |r| {
        let metrics: serde_json::Value = serde_json::from_str(&r.get::<_, String>(8)?).unwrap_or_default();
        let media: Vec<MediaItem> = serde_json::from_str(&r.get::<_, Option<String>>(9)?.unwrap_or_else(|| "[]".into())).unwrap_or_default();
        let text: String = r.get(6)?;
        Ok(ReplyRow {
            reply_id: r.get(0)?,
            observed_id: r.get(1)?,
            platform_post_id: r.get(2)?,
            handle: r.get(3)?,
            author_name: r.get(4)?,
            avatar_url: r.get(5)?,
            question: is_question(&text),
            text,
            posted_at: r.get(7)?,
            likes: metrics.get("likes").and_then(|v| v.as_u64()).unwrap_or(0),
            media,
            skipped: r.get::<_, i64>(10)? != 0,
            draft_id: r.get(11)?,
            draft_text: r.get(12)?,
            draft_status: r.get(13)?,
            draft_error: r.get(14)?,
            draft_published_url: r.get(15)?,
            auto_draft: false,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Every watched post of the last 24 hours with its replies, ranked. Reads SQLite only.
pub fn list(conn: &Connection, profile_id: &str, now: i64) -> AppResult<Vec<FirstHourPost>> {
    let mut out = vec![];
    for w in watched(conn, profile_id, now)? {
        let ph = phase(&w.published_at, now);
        let mut replies = replies_for(conn, &w.id)?;
        rank(&mut replies);
        if ph == Phase::Hot {
            for r in replies.iter_mut().filter(|r| r.waiting()).take(PRE_DRAFT) {
                r.auto_draft = true;
            }
        }
        let waiting = replies.iter().filter(|r| r.waiting()).count();
        out.push(FirstHourPost { post: w, phase: ph, replies, waiting });
    }
    Ok(out)
}

/// The reply draft for a reply under our post, created on first use. No evaluation, so Scout never sees it.
pub fn open_draft(conn: &Connection, profile_id: &str, observed_id: &str) -> AppResult<String> {
    let known: i64 = conn.query_row(
        "SELECT count(*) FROM first_hour_replies WHERE profile_id = ?1 AND observed_post_id = ?2",
        params![profile_id, observed_id],
        |r| r.get(0),
    )?;
    if known == 0 {
        return Err(AppError::Validation("that reply is not under one of your watched posts".into()));
    }
    if let Some(id) = conn
        .query_row(
            "SELECT id FROM reply_drafts WHERE observed_post_id = ?1 AND status <> 'discarded' ORDER BY created_at DESC LIMIT 1",
            [observed_id],
            |r| r.get::<_, String>(0),
        )
        .optional()?
    {
        return Ok(id);
    }
    drepo::create(conn, profile_id, observed_id, None)
}

pub fn skip(conn: &Connection, profile_id: &str, observed_id: &str, skipped: bool) -> AppResult<()> {
    conn.execute(
        "UPDATE first_hour_replies SET skipped = ?3 WHERE profile_id = ?1 AND observed_post_id = ?2",
        params![profile_id, observed_id, skipped as i64],
    )?;
    Ok(())
}

pub fn unwatch(conn: &Connection, profile_id: &str, watched_id: &str) -> AppResult<()> {
    conn.execute("DELETE FROM first_hour_replies WHERE profile_id = ?1 AND watched_post_id = ?2", params![profile_id, watched_id])?;
    conn.execute("DELETE FROM own_watched_posts WHERE profile_id = ?1 AND id = ?2", params![profile_id, watched_id])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drafts::repo::testutil::db;

    fn raw(id: &str, handle: &str, text: &str, likes: u64) -> RawPost {
        RawPost {
            id: id.into(),
            handle: handle.into(),
            text: text.into(),
            promoted: false,
            repost: false,
            metrics: format!("0 replies, 0 reposts, {likes} likes"),
            time: Some("2026-12-11T10:05:00.000Z".into()),
            name: "Sara".into(),
            avatar: None,
            media: vec![],
        }
    }

    fn ts(s: &str) -> i64 {
        parse_ts(s).unwrap()
    }

    #[test]
    fn phases_follow_the_clock() {
        let p = "2026-12-11T10:00:00Z";
        assert_eq!(phase(p, ts("2026-12-11T10:59:00Z")), Phase::Hot);
        assert_eq!(phase(p, ts("2026-12-11T11:01:00Z")), Phase::Cooling);
        assert_eq!(phase(p, ts("2026-12-12T10:01:00Z")), Phase::Retired);
    }

    #[test]
    fn stores_only_other_peoples_replies_and_never_queues_them_for_scout() {
        let (conn, profile) = db();
        let w = register(&conn, &profile, "100", "me", "my post", "2026-12-11T10:00:00Z", "creator").unwrap();
        let n = store_replies(
            &conn,
            &profile,
            &w,
            &[raw("100", "me", "my post", 0), raw("101", "sara", "What's your data?", 2), raw("102", "ME", "my own reply", 1), raw("103", "marc", "This.", 9), raw("104", "x", "  ", 0)],
        )
        .unwrap();
        assert_eq!(n, 2);
        assert_eq!(store_replies(&conn, &profile, &w, &[raw("101", "sara", "What's your data?", 4)]).unwrap(), 0, "seen once");
        let evals: i64 = conn.query_row("SELECT count(*) FROM scout_evaluations", [], |r| r.get(0)).unwrap();
        assert_eq!(evals, 0);
        let src: String = conn.query_row("SELECT feed_source FROM observed_posts WHERE platform_post_id='101'", [], |r| r.get(0)).unwrap();
        assert_eq!(src, FEED_SOURCE);

        let now = ts("2026-12-11T10:14:00Z");
        let posts = list(&conn, &profile, now).unwrap();
        assert_eq!(posts.len(), 1);
        let p = &posts[0];
        assert_eq!((p.phase, p.waiting), (Phase::Hot, 2));
        assert_eq!(p.replies[0].handle, "sara", "questions first");
        assert_eq!(p.replies[0].likes, 4, "metrics refresh on re-read");
        assert!(p.replies.iter().all(|r| r.auto_draft));

        let d = open_draft(&conn, &profile, &p.replies[0].observed_id).unwrap();
        assert_eq!(open_draft(&conn, &profile, &p.replies[0].observed_id).unwrap(), d, "one draft per reply");
        let view = drepo::get_view(&conn, &d).unwrap();
        assert!(view.evaluation_id.is_none());
        skip(&conn, &profile, &p.replies[1].observed_id, true).unwrap();
        assert_eq!(list(&conn, &profile, now).unwrap()[0].waiting, 1);
        assert!(open_draft(&conn, &profile, "unknown").is_err());
    }

    #[test]
    fn due_respects_attended_and_background_gaps() {
        let (conn, profile) = db();
        let w = register(&conn, &profile, "100", "me", "", "2026-12-11T10:00:00Z", "creator").unwrap();
        let now = ts("2026-12-11T10:10:00Z");
        assert_eq!(due(&conn, &profile, now, false).unwrap().len(), 1, "never checked");
        conn.execute("UPDATE own_watched_posts SET last_checked_at = ?2 WHERE id = ?1", params![w.id, "2026-12-11T10:08:30Z"]).unwrap();
        assert_eq!(due(&conn, &profile, now, true).unwrap().len(), 1, "90 s ago, attended");
        assert_eq!(due(&conn, &profile, now, false).unwrap().len(), 0, "background waits 3 minutes");
        assert!(due(&conn, &profile, ts("2026-12-12T11:00:00Z"), true).unwrap().is_empty(), "retired");
    }

    #[test]
    fn registers_published_creator_posts_and_rejects_foreign_links() {
        let (conn, profile) = db();
        conn.execute(
            "INSERT INTO ogc_drafts (id, profile_id, topic_seed, initial_text, edited_text, model_used, status, published_at, published_post_id, published_url, created_at)
             VALUES ('d1', ?1, '', 't', 'shipped', 'm', 'published', '2026-12-11T10:00:00Z', '555', 'https://x.com/pavel/status/555', 'now')",
            [&profile],
        )
        .unwrap();
        let w = register_from_ogc(&conn, &profile, "d1").unwrap().unwrap();
        assert_eq!((w.handle.as_str(), w.text.as_str(), w.source.as_str()), ("pavel", "shipped", "creator"));
        conn.execute("UPDATE profiles SET handle = 'pavel' WHERE id = ?1", [&profile]).unwrap();
        assert!(watch_link(&conn, &profile, "https://x.com/bob/status/9").is_err());
        assert_eq!(watch_link(&conn, &profile, "https://x.com/pavel/status/9").unwrap().source, "manual");
    }
}
