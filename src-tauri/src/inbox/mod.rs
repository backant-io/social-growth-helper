pub mod commands;
pub mod pace;

use crate::browser::health::BrowserState;
use crate::browser::service::BrowserService;
use crate::control::KillSwitch;
use crate::error::{AppError, AppResult};
use crate::learning::outcomes::parse_ts;
use crate::phase3::Phase3;
use crate::scout::model::{parse_metrics_label, FeedRead, MediaItem, ScrapedPost};
use crate::scout::session::BrowserRelauncher;
use crate::selectors::extract_feed_js;
use crate::util::{format_unix, now_rfc3339};
use pace::{Reader, Turn};
use rusqlite::types::Type;
use rusqlite::{params, Connection, Error::FromSqlConversionFailure};
use serde::Serialize;
use std::future::Future;
use std::sync::Mutex;
use std::time::Duration;

pub const FEED_SOURCE: &str = "mentions";
pub const MENTIONS_URL: &str = "https://x.com/notifications/mentions";
const OUT_OF_BUDGET: &str = "The app opened X often in the last hour. It looks for new replies again later.";
const MAX_AGE_SECS: i64 = 7 * 86_400;
const SHOWN_DAYS: i64 = 30;
const SHOWN: usize = 200;
const SCROLLS: usize = 2;
const LOOKS: usize = 12;
const TURN_WAIT: Duration = Duration::from_millis(300);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum InboxStatus {
    Waiting,
    Replied,
    Dismissed,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct InboxItem {
    pub id: String,
    pub draft_id: Option<String>,
    pub handle: String,
    pub author_name: Option<String>,
    pub avatar_url: Option<String>,
    pub text: String,
    pub media: Vec<MediaItem>,
    pub posted_at: Option<String>,
    pub url: String,
    pub your_text: Option<String>,
    pub status: InboxStatus,
}

pub fn list(conn: &Connection, profile_id: &str, now: i64) -> AppResult<Vec<InboxItem>> {
    let mut st = conn.prepare(
        "WITH items AS (
             SELECT r.observed_post_id AS id, w.text AS your_text, r.skipped AS dismissed, r.first_seen_at AS seen
             FROM first_hour_replies r JOIN own_watched_posts w ON w.id = r.watched_post_id WHERE r.profile_id = ?1
             UNION ALL
             SELECT i.observed_post_id, i.your_text, i.dismissed, i.first_seen_at FROM inbox_items i
             WHERE i.profile_id = ?1 AND NOT EXISTS (SELECT 1 FROM first_hour_replies r WHERE r.observed_post_id = i.observed_post_id)
         )
         SELECT o.id, o.platform_post_id, o.author_handle, o.author_display_name, o.author_avatar_url, o.text, o.posted_at,
                NULLIF(trim(items.your_text), ''), items.dismissed,
                (SELECT d.id FROM reply_drafts d WHERE d.observed_post_id = o.id AND d.status <> 'discarded' ORDER BY d.created_at DESC LIMIT 1),
                o.media_json
         FROM items JOIN observed_posts o ON o.id = items.id
         WHERE items.seen >= ?2
         GROUP BY o.id
         ORDER BY COALESCE(o.posted_at, items.seen) DESC LIMIT ?3",
    )?;
    let rows = st.query_map(params![profile_id, format_unix(now - SHOWN_DAYS * 86_400), SHOWN as i64], |r| {
        let (post_id, handle): (String, String) = (r.get(1)?, r.get(2)?);
        let dismissed: bool = r.get(8)?;
        let media: String = r.get(10)?;
        let replied = crate::scout::repo::already_engaged(conn, profile_id, &post_id);
        Ok(InboxItem {
            id: r.get(0)?,
            url: crate::drafts::links::post_url(&handle, &post_id),
            handle,
            author_name: r.get::<_, Option<String>>(3)?.filter(|n| !n.trim().is_empty()),
            avatar_url: r.get(4)?,
            text: r.get(5)?,
            media: serde_json::from_str(&media).map_err(|e| FromSqlConversionFailure(10, Type::Text, e.into()))?,
            posted_at: r.get(6)?,
            your_text: r.get(7)?,
            status: match (replied, dismissed) {
                (true, _) => InboxStatus::Replied,
                (false, true) => InboxStatus::Dismissed,
                (false, false) => InboxStatus::Waiting,
            },
            draft_id: r.get(9)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub fn dismiss(conn: &Connection, profile_id: &str, id: &str) -> AppResult<()> {
    set_dismissed(conn, profile_id, id, true)
}

pub fn restore(conn: &Connection, profile_id: &str, id: &str) -> AppResult<()> {
    set_dismissed(conn, profile_id, id, false)
}

fn set_dismissed(conn: &Connection, profile_id: &str, id: &str, dismissed: bool) -> AppResult<()> {
    let n = conn.execute("UPDATE inbox_items SET dismissed = ?3 WHERE profile_id = ?1 AND observed_post_id = ?2", params![profile_id, id, dismissed])?
        + conn.execute("UPDATE first_hour_replies SET skipped = ?3 WHERE profile_id = ?1 AND observed_post_id = ?2", params![profile_id, id, dismissed])?;
    if n == 0 {
        return Err(AppError::Validation("That message is not in the Inbox.".into()));
    }
    Ok(())
}

pub fn contains(conn: &Connection, profile_id: &str, id: &str) -> AppResult<bool> {
    Ok(conn.query_row("SELECT EXISTS (SELECT 1 FROM inbox_items WHERE profile_id = ?1 AND observed_post_id = ?2)", [profile_id, id], |r| r.get(0))?)
}

fn our_reply_to(conn: &Connection, profile_id: &str, handle: &str, before: i64) -> AppResult<Option<String>> {
    let mut st = conn.prepare(
        "SELECT d.edited_text FROM reply_drafts d JOIN observed_posts o ON o.id = d.observed_post_id
         WHERE d.profile_id = ?1 AND d.status = 'published' AND d.edited_text <> '' AND o.author_handle = ?2 COLLATE NOCASE
           AND d.published_at <= ?3 AND d.published_at >= ?4
         ORDER BY d.published_at DESC LIMIT 1",
    )?;
    let mut rows = st.query(params![profile_id, handle, format_unix(before), format_unix(before - MAX_AGE_SECS)])?;
    Ok(rows.next()?.map(|r| r.get(0)).transpose()?)
}

fn shown_media(post: &ScrapedPost) -> Vec<MediaItem> {
    let media = post.resolved_media();
    if media.is_empty() && post.has_media {
        return vec![MediaItem { kind: "video".into(), ..Default::default() }];
    }
    media
}

pub fn store(conn: &Connection, profile_id: &str, me: Option<&str>, posts: &[ScrapedPost], now: i64) -> AppResult<usize> {
    if let Some(me) = me {
        crate::analytics::ingest::update_profile_handle_if_empty(conn, profile_id, me);
    }
    let me = crate::analytics::ingest::profile_handle(conn, profile_id)?.or_else(|| me.map(str::to_string)).unwrap_or_default();
    let mut waiting = 0;
    for p in posts {
        let (Some(id), Some(handle)) = (p.id.as_deref(), p.handle.as_deref()) else { continue };
        let written_at = p.time.as_deref().and_then(parse_ts).unwrap_or(now);
        let media = shown_media(p);
        let is_blank = p.text.trim().is_empty() && media.is_empty();
        if p.promoted || p.is_repost || is_blank || handle.eq_ignore_ascii_case(&me) || !crate::drafts::links::is_status_id(id) || now - written_at > MAX_AGE_SECS {
            continue;
        }
        let to_us = p.replying_to.as_deref().is_some_and(|h| h.eq_ignore_ascii_case(&me));
        let your_text = match &p.parent {
            Some(parent) if to_us => Some(parent.clone()),
            _ if to_us => our_reply_to(conn, profile_id, handle, written_at)?,
            _ => None,
        };
        let post = ScrapedPost { parent: your_text.clone().or_else(|| p.parent.clone()), media, ..p.clone() };
        let metrics = parse_metrics_label(p.metrics_label.as_deref().unwrap_or(""));
        let observed = crate::scout::repo::upsert_observed(conn, profile_id, &post, &metrics, 0.0, FEED_SOURCE, None)?;
        let new = conn.execute(
            "INSERT OR IGNORE INTO inbox_items (observed_post_id, profile_id, your_text, first_seen_at)
             SELECT ?1, ?2, ?3, ?4 WHERE NOT EXISTS (SELECT 1 FROM first_hour_replies WHERE observed_post_id = ?1)",
            params![observed, profile_id, your_text, now_rfc3339()],
        )?;
        if new > 0 && !crate::scout::repo::already_engaged(conn, profile_id, id) {
            waiting += 1;
        }
    }
    Ok(waiting)
}

pub async fn check(db: &Mutex<Connection>, profile_id: &str, now: i64, reader: Reader, read: impl Future<Output = AppResult<FeedRead>>) -> AppResult<usize> {
    static ONE_AT_A_TIME: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _turn = ONE_AT_A_TIME.lock().await;
    let turn = pace::turn(&db.lock().unwrap(), profile_id, now, reader)?;
    match turn {
        Turn::Read => {}
        Turn::StillFresh => return Ok(0),
        Turn::OutOfBudget => return Err(AppError::Validation(OUT_OF_BUDGET.into())),
    }
    let feed = read.await;
    let conn = db.lock().unwrap();
    pace::record_read(&conn, profile_id, now)?;
    let feed = feed?;
    let new = store(&conn, profile_id, feed.me.as_deref(), &feed.posts, now)?;
    pace::record_done(&conn, now)?;
    Ok(new)
}

pub fn is_due(conn: &Connection, profile_id: &str, now: i64) -> AppResult<bool> {
    let may_read = crate::onboarding::require_acknowledged(conn).is_ok();
    Ok(may_read && pace::turn(conn, profile_id, now, Reader::Background)? == Turn::Read)
}

pub async fn when_x_is_free<T, R: Future<Output = T>>(p3: &Phase3, look: impl Fn() -> R) -> T {
    loop {
        p3.publish.wait_idle().await;
        if let Some(turn) = p3.try_search_turn() {
            if let Some(found) = turn.until_a_click_waits(look()).await {
                return found;
            }
        }
        tokio::time::sleep(TURN_WAIT).await;
    }
}

pub async fn read_mentions(browser: &BrowserService, kill: &KillSwitch, relaunch: Option<&dyn BrowserRelauncher>, wait: Duration) -> AppResult<FeedRead> {
    crate::publish::nav_heal::open_url(browser, MENTIONS_URL, kill, relaunch).await.map_err(AppError::Other)?;
    let d = browser.lock().await;
    let mut all: Vec<ScrapedPost> = vec![];
    let mut scrolls = 0;
    let mut feed = FeedRead { state: "ok".into(), me: None, posts: vec![], empty: false };
    for _ in 0..LOOKS {
        if kill.is_engaged() {
            return Err(AppError::Validation("Everything is paused. Resume it to check the Inbox.".into()));
        }
        tokio::time::sleep(wait).await;
        let page = d.eval_json(&extract_feed_js()).await?;
        let elsewhere = !page["url"].as_str().unwrap_or_default().contains("/notifications");
        feed = serde_json::from_value(page).map_err(|e| AppError::Other(format!("X gave an unexpected mentions page: {e}")))?;
        if let Some(halt) = BrowserState::from_page_state(&feed.state) {
            return Err(AppError::Validation(halt.message().into()));
        }
        if elsewhere {
            feed.empty = false;
            continue;
        }
        let before = all.len();
        for p in std::mem::take(&mut feed.posts) {
            if !all.iter().any(|known| known.id == p.id) {
                all.push(p);
            }
        }
        if feed.empty || scrolls == SCROLLS || (scrolls > 0 && all.len() == before) {
            break;
        }
        if !all.is_empty() {
            d.wheel_scroll(400.0, 500.0, 900.0).await?;
            scrolls += 1;
        }
    }
    if all.is_empty() && !feed.empty {
        return Err(AppError::Other("X did not show your mentions. Try again in a minute.".into()));
    }
    feed.posts = all;
    Ok(feed)
}

#[cfg(test)]
mod tests;
