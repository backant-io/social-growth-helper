//! Creator post queue: drafts waiting for an explicit Publish click.
//!
//! Items may be "next to post" (`scheduled_for = None`) or timed. The time is a reminder only —
//! nothing here claims a draft, builds an [`crate::publish::gate::Approval`], or talks to X.
//! Posting still goes through `approve_top_level` after the user confirms.
//!
//! Thread Delay (roadmap P2): when several drafts are queued as one thread, later slots are spaced
//! by the user-set gap, and publishing a later part waits that gap after the previous part posted.

use super::drafts::{self, OgcDraft};
use crate::drafts::attempts::{self, Standing};
use crate::error::{AppError, AppResult};
use crate::learning::outcomes::parse_ts;
use crate::util::{format_unix, new_id, now_epoch_secs, now_rfc3339};
use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct QueueItem {
    pub id: String,
    pub draft_id: String,
    /// RFC3339 UTC, or null for "next to post".
    pub scheduled_for: Option<String>,
    pub position: i64,
    pub created_at: String,
    /// Shared id when several drafts were queued as one thread; null for a lone hold.
    pub thread_id: Option<String>,
    /// 0-based index inside the thread; null when not part of a thread.
    pub thread_index: Option<i64>,
    pub draft: OgcDraft,
    pub earlier_parts: Vec<OgcDraft>,
}

const COLS: &str = "q.id, q.draft_id, q.scheduled_for, q.position, q.created_at, q.thread_id, q.thread_index";

type QueueRow = (String, String, Option<String>, i64, String, Option<String>, Option<i64>);

fn row(r: &Row) -> rusqlite::Result<QueueRow> {
    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?))
}

fn queueable(status: &str) -> bool {
    matches!(status, "variant" | "draft" | "failed")
}

fn next_position(conn: &Connection, profile_id: &str) -> AppResult<i64> {
    let max: Option<i64> = conn
        .query_row(
            "SELECT MAX(position) FROM ogc_post_queue WHERE profile_id = ?1",
            [profile_id],
            |r| r.get(0),
        )
        .optional()?
        .flatten();
    Ok(max.unwrap_or(0) + 1)
}

fn earlier_parts(conn: &Connection, profile_id: &str, thread_id: Option<&str>, thread_index: Option<i64>) -> AppResult<Vec<OgcDraft>> {
    let mut stmt = conn.prepare("SELECT draft_id FROM ogc_post_queue WHERE profile_id = ?1 AND thread_id = ?2 AND thread_index < ?3 ORDER BY thread_index")?;
    let ids = stmt.query_map(params![profile_id, thread_id, thread_index], |r| r.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?;
    let parts = ids.iter().map(|id| drafts::get(conn, profile_id, id)).collect::<AppResult<Vec<_>>>()?;
    Ok(parts.into_iter().flatten().filter(|d| matches!(d.status.as_str(), "published" | "publishing" | "unconfirmed")).collect())
}

fn load_item(conn: &Connection, profile_id: &str, queue_id: &str) -> AppResult<QueueItem> {
    let (id, draft_id, scheduled_for, position, created_at, thread_id, thread_index) = conn
        .query_row(
            &format!("SELECT {COLS} FROM ogc_post_queue q WHERE q.id = ?1 AND q.profile_id = ?2"),
            params![queue_id, profile_id],
            row,
        )
        .map_err(|_| AppError::Validation("queue item not found".into()))?;
    let draft = drafts::get(conn, profile_id, &draft_id)?.ok_or_else(|| AppError::Validation("draft not found".into()))?;
    let earlier_parts = earlier_parts(conn, profile_id, thread_id.as_deref(), thread_index)?;
    Ok(QueueItem { id, draft_id, scheduled_for, position, created_at, thread_id, thread_index, draft, earlier_parts })
}

/// Spaced `scheduled_for` values for a thread of `count` posts.
/// The first slot is "next" (`None`); later slots are `now + index * delay_sec`.
/// A delay of 0 keeps every slot as "next" (order only).
pub fn spaced_thread_schedules(now_unix: i64, count: usize, delay_sec: u32) -> Vec<Option<String>> {
    (0..count)
        .map(|i| {
            if i == 0 || delay_sec == 0 {
                None
            } else {
                Some(format_unix(now_unix + (i as i64) * (delay_sec as i64)))
            }
        })
        .collect()
}

/// Seconds still to wait before the next thread part may be confirmed. 0 means ready.
pub fn thread_wait_remaining(previous_published_at: Option<&str>, now_unix: i64, delay_sec: u32) -> u32 {
    if delay_sec == 0 {
        return 0;
    }
    let Some(prev) = previous_published_at.and_then(parse_ts) else {
        return 0;
    };
    let ready_at = prev + delay_sec as i64;
    if now_unix >= ready_at {
        0
    } else {
        (ready_at - now_unix) as u32
    }
}

/// Adds a draft to the queue. Does not claim or publish it.
pub fn enqueue(conn: &Connection, profile_id: &str, draft_id: &str, scheduled_for: Option<&str>) -> AppResult<QueueItem> {
    let draft = drafts::get(conn, profile_id, draft_id)?.ok_or_else(|| AppError::Validation("draft not found".into()))?;
    if !queueable(&draft.status) {
        return Err(AppError::Validation(format!("a {} draft cannot be queued", draft.status)));
    }
    if draft.edited_text.trim().is_empty() {
        return Err(AppError::Validation("write something before adding it to the queue".into()));
    }
    if let Some(existing) = find_by_draft(conn, profile_id, draft_id)? {
        return reschedule(conn, profile_id, &existing.id, scheduled_for);
    }
    let id = new_id();
    let position = next_position(conn, profile_id)?;
    let created = now_rfc3339();
    conn.execute(
        "INSERT INTO ogc_post_queue (id, profile_id, draft_id, scheduled_for, position, created_at, thread_id, thread_index) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, NULL, NULL)",
        params![id, profile_id, draft_id, scheduled_for, position, created],
    )?;
    load_item(conn, profile_id, &id)
}

/// Queues several drafts as one thread. Spaces later `scheduled_for` slots by `delay_sec`.
/// Does not claim or publish — each part still needs Post + confirm.
pub fn enqueue_thread(conn: &Connection, profile_id: &str, draft_ids: &[String], delay_sec: u32) -> AppResult<Vec<QueueItem>> {
    if draft_ids.len() < 2 {
        return Err(AppError::Validation("a thread needs at least two drafts".into()));
    }
    let mut seen = std::collections::BTreeSet::new();
    for id in draft_ids {
        if !seen.insert(id.as_str()) {
            return Err(AppError::Validation("the same draft cannot appear twice in a thread".into()));
        }
    }
    let tx = conn.unchecked_transaction()?;
    for id in draft_ids {
        conn.execute(
            "DELETE FROM ogc_post_queue WHERE profile_id = ?1 AND draft_id = ?2",
            params![profile_id, id],
        )?;
    }
    let thread_id = new_id();
    let now = now_epoch_secs();
    let schedules = spaced_thread_schedules(now, draft_ids.len(), delay_sec);
    let mut out = Vec::with_capacity(draft_ids.len());
    for (i, draft_id) in draft_ids.iter().enumerate() {
        let draft = drafts::get(conn, profile_id, draft_id)?.ok_or_else(|| AppError::Validation("draft not found".into()))?;
        if draft.status == "published" {
            require_answer_to(conn, &draft, out.last().map(|item: &QueueItem| &item.draft))?;
        } else if !queueable(&draft.status) {
            return Err(AppError::Validation(format!("a {} draft cannot be queued", draft.status)));
        }
        if draft.edited_text.trim().is_empty() {
            return Err(AppError::Validation("write something before adding it to the queue".into()));
        }
        let id = new_id();
        let position = next_position(conn, profile_id)?;
        let created = now_rfc3339();
        let scheduled = schedules[i].as_deref();
        let index = i as i64;
        conn.execute(
            "INSERT INTO ogc_post_queue (id, profile_id, draft_id, scheduled_for, position, created_at, thread_id, thread_index) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![id, profile_id, draft_id, scheduled, position, created, thread_id, index],
        )?;
        out.push(load_item(conn, profile_id, &id)?);
    }
    tx.commit()?;
    Ok(out)
}

pub fn require_answer_to(conn: &Connection, posted: &OgcDraft, before: Option<&OgcDraft>) -> AppResult<()> {
    let Some(before) = before else { return Ok(()) };
    let before_id = before.published_url.as_deref().and_then(drafts::extract_status_id_from_url);
    match attempts::standing(conn, &posted.id)? {
        Standing::OnX(on_x) if before_id.is_some_and(|id| id == on_x.submission.target_post_id) => Ok(()),
        _ => Err(AppError::Validation("It is already on X as a separate post. Take it out of the thread.".into())),
    }
}

pub fn keep_as_thread(conn: &Connection, profile_id: &str, draft_ids: &[String]) -> AppResult<()> {
    let mut stored = conn.prepare(
        "SELECT draft_id FROM ogc_post_queue WHERE profile_id = ?1 AND thread_id = (SELECT thread_id FROM ogc_post_queue WHERE profile_id = ?1 AND draft_id = ?2) ORDER BY thread_index",
    )?;
    let same = stored.query_map(params![profile_id, draft_ids.first()], |r| r.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?;
    if same != draft_ids {
        enqueue_thread(conn, profile_id, draft_ids, 0)?;
    }
    Ok(())
}

fn find_by_draft(conn: &Connection, profile_id: &str, draft_id: &str) -> AppResult<Option<QueueItem>> {
    let id: Option<String> = conn
        .query_row(
            "SELECT id FROM ogc_post_queue WHERE profile_id = ?1 AND draft_id = ?2",
            params![profile_id, draft_id],
            |r| r.get(0),
        )
        .optional()?;
    match id {
        Some(id) => Ok(Some(load_item(conn, profile_id, &id)?)),
        None => Ok(None),
    }
}

fn thread_has_open_parts(conn: &Connection, profile_id: &str, thread_id: &str) -> AppResult<bool> {
    let mut stmt = conn.prepare(
        "SELECT q.draft_id FROM ogc_post_queue q WHERE q.profile_id = ?1 AND q.thread_id = ?2",
    )?;
    let ids = stmt.query_map(params![profile_id, thread_id], |r| r.get::<_, String>(0))?;
    for id in ids {
        let id = id?;
        if let Some(d) = drafts::get(conn, profile_id, &id)? {
            if matches!(d.status.as_str(), "variant" | "draft" | "failed" | "unconfirmed" | "publishing") {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

pub fn previous_part(conn: &Connection, profile_id: &str, draft_id: &str) -> AppResult<Option<OgcDraft>> {
    let Some(item) = find_by_draft(conn, profile_id, draft_id)? else {
        return Ok(None);
    };
    let (Some(thread_id), Some(index)) = (item.thread_id.as_deref(), item.thread_index) else {
        return Ok(None);
    };
    let prev_id: Option<String> = conn
        .query_row(
            "SELECT q.draft_id FROM ogc_post_queue q JOIN ogc_drafts d ON d.id = q.draft_id
             WHERE q.profile_id = ?1 AND q.thread_id = ?2 AND q.thread_index < ?3 AND d.status <> 'discarded'
             ORDER BY q.thread_index DESC LIMIT 1",
            params![profile_id, thread_id, index],
            |r| r.get(0),
        )
        .optional()?;
    prev_id.map_or(Ok(None), |id| drafts::get(conn, profile_id, &id))
}

pub fn ensure_thread_gap(conn: &Connection, profile_id: &str, draft_id: &str, delay_sec: u32, now_unix: i64) -> AppResult<()> {
    let Some(prev) = previous_part(conn, profile_id, draft_id)? else {
        return Ok(());
    };
    if prev.published_at.is_none() {
        return Err(AppError::Validation("post the earlier thread part first".into()));
    }
    let wait = thread_wait_remaining(prev.published_at.as_deref(), now_unix, delay_sec);
    if wait > 0 {
        return Err(AppError::Validation(format!("Wait {wait}s between thread posts.")));
    }
    Ok(())
}

pub fn list(conn: &Connection, profile_id: &str) -> AppResult<Vec<QueueItem>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {COLS} FROM ogc_post_queue q \
         WHERE q.profile_id = ?1 \
         ORDER BY (q.scheduled_for IS NOT NULL), q.scheduled_for ASC, q.position ASC, q.created_at ASC"
    ))?;
    let rows = stmt.query_map([profile_id], row)?;
    let mut out = Vec::new();
    for row in rows {
        let (id, draft_id, scheduled_for, position, created_at, thread_id, thread_index) = row?;
        let Some(draft) = drafts::get(conn, profile_id, &draft_id)? else { continue };
        if !queueable(&draft.status) {
            continue;
        }
        let earlier_parts = earlier_parts(conn, profile_id, thread_id.as_deref(), thread_index)?;
        out.push(QueueItem { id, draft_id, scheduled_for, position, created_at, thread_id, thread_index, draft, earlier_parts });
    }
    Ok(out)
}

pub fn remove(conn: &Connection, profile_id: &str, queue_id: &str) -> AppResult<()> {
    let n = conn.execute(
        "DELETE FROM ogc_post_queue WHERE id = ?1 AND profile_id = ?2",
        params![queue_id, profile_id],
    )?;
    if n == 0 {
        return Err(AppError::Validation("queue item not found".into()));
    }
    Ok(())
}

pub fn remove_for_draft(conn: &Connection, profile_id: &str, draft_id: &str) -> AppResult<()> {
    if let Some(tid) = find_by_draft(conn, profile_id, draft_id)?.and_then(|item| item.thread_id) {
        if !thread_has_open_parts(conn, profile_id, &tid)? {
            conn.execute("DELETE FROM ogc_post_queue WHERE profile_id = ?1 AND thread_id = ?2", params![profile_id, tid])?;
        }
        return Ok(());
    }
    conn.execute(
        "DELETE FROM ogc_post_queue WHERE profile_id = ?1 AND draft_id = ?2",
        params![profile_id, draft_id],
    )?;
    Ok(())
}

pub fn reschedule(conn: &Connection, profile_id: &str, queue_id: &str, scheduled_for: Option<&str>) -> AppResult<QueueItem> {
    let n = conn.execute(
        "UPDATE ogc_post_queue SET scheduled_for = ?1 WHERE id = ?2 AND profile_id = ?3",
        params![scheduled_for, queue_id, profile_id],
    )?;
    if n == 0 {
        return Err(AppError::Validation("queue item not found".into()));
    }
    load_item(conn, profile_id, queue_id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::creator::drafts::{insert, mark_published, NewDraft};
    use crate::creator::{get_settings, save_settings, CreatorSettings, DEFAULT_THREAD_DELAY_SEC};
    use crate::drafts::repo::testutil::acknowledge;
    use crate::formats::repo::testing::db;
    use crate::publish::gate;

    fn draft(conn: &Connection, pid: &str, text: &str) -> OgcDraft {
        insert(
            conn,
            pid,
            &NewDraft {
                format_id: None,
                batch_id: None,
                topic_seed: "t",
                text,
                model_used: "m",
                status: "draft",
                similarity: None,
            },
        )
        .unwrap()
    }

    #[test]
    fn spaced_schedules_put_gap_between_later_thread_parts() {
        let slots = spaced_thread_schedules(1_700_000_000, 3, 90);
        assert_eq!(slots[0], None);
        assert_eq!(slots[1].as_deref(), Some("2023-11-14T22:14:50Z"));
        assert_eq!(slots[2].as_deref(), Some("2023-11-14T22:16:20Z"));
        assert!(spaced_thread_schedules(1_700_000_000, 3, 0).iter().all(|s| s.is_none()));
    }

    #[test]
    fn thread_wait_counts_down_until_delay_elapsed() {
        assert_eq!(thread_wait_remaining(None, 100, 60), 0);
        assert_eq!(thread_wait_remaining(Some("1970-01-01T00:01:00Z"), 90, 60), 30);
        assert_eq!(thread_wait_remaining(Some("1970-01-01T00:01:00Z"), 120, 60), 0);
        assert_eq!(thread_wait_remaining(Some("1970-01-01T00:01:00Z"), 100, 0), 0);
    }

    #[test]
    fn enqueue_thread_spaces_schedules_and_never_claims() {
        let (conn, pid, _d) = db();
        let a = draft(&conn, &pid, "part one");
        let b = draft(&conn, &pid, "part two");
        let c = draft(&conn, &pid, "part three");
        let items = enqueue_thread(&conn, &pid, &[a.id.clone(), b.id.clone(), c.id.clone()], 60).unwrap();
        assert_eq!(items.len(), 3);
        assert!(items[0].scheduled_for.is_none());
        assert!(items[1].scheduled_for.is_some());
        assert!(items[2].scheduled_for.is_some());
        let t0 = parse_ts(items[1].scheduled_for.as_deref().unwrap()).unwrap();
        let t1 = parse_ts(items[2].scheduled_for.as_deref().unwrap()).unwrap();
        assert_eq!(t1 - t0, 60);
        assert_eq!(items[0].thread_id, items[1].thread_id);
        assert_eq!(items[0].thread_index, Some(0));
        assert_eq!(items[1].thread_index, Some(1));
        assert!(items.iter().all(|i| i.draft.user_approved_at.is_none()));
        assert!(items.iter().all(|i| i.draft.status == "draft"));
    }

    #[test]
    fn ensure_thread_gap_blocks_until_previous_posted_and_delay_passes() {
        let (conn, pid, _d) = db();
        let a = draft(&conn, &pid, "first");
        let b = draft(&conn, &pid, "second");
        enqueue_thread(&conn, &pid, &[a.id.clone(), b.id.clone()], 90).unwrap();

        let err = ensure_thread_gap(&conn, &pid, &b.id, 90, 1_700_000_000).unwrap_err().to_string();
        assert!(err.contains("earlier thread part"), "{err}");

        mark_published(&conn, &pid, &a.id, Some("https://x.com/a/status/1")).unwrap();
        // Keep the published row for gap checks (siblings still open).
        remove_for_draft(&conn, &pid, &a.id).unwrap();
        let published_at = drafts::get(&conn, &pid, &a.id).unwrap().unwrap().published_at.unwrap();
        let published_unix = parse_ts(&published_at).unwrap();
        let err = ensure_thread_gap(&conn, &pid, &b.id, 90, published_unix + 30).unwrap_err().to_string();
        assert!(err.contains("Wait 60s"), "{err}");

        ensure_thread_gap(&conn, &pid, &b.id, 90, published_unix + 90).unwrap();
        ensure_thread_gap(&conn, &pid, &a.id, 90, published_unix).unwrap();
        let lone = draft(&conn, &pid, "alone");
        enqueue(&conn, &pid, &lone.id, None).unwrap();
        ensure_thread_gap(&conn, &pid, &lone.id, 90, published_unix).unwrap();
    }

    #[test]
    fn thread_delay_setting_persists_and_feeds_enqueue() {
        let (conn, pid, _d) = db();
        assert_eq!(get_settings(&conn).unwrap().thread_delay_sec, DEFAULT_THREAD_DELAY_SEC);
        save_settings(
            &conn,
            &CreatorSettings { similarity_threshold: 0.5, max_chars: 280, thread_delay_sec: 45 },
        )
        .unwrap();
        let delay = get_settings(&conn).unwrap().thread_delay_sec;
        assert_eq!(delay, 45);
        let a = draft(&conn, &pid, "one");
        let b = draft(&conn, &pid, "two");
        let items = enqueue_thread(&conn, &pid, &[a.id, b.id], delay).unwrap();
        assert!(items[0].scheduled_for.is_none());
        assert!(items[1].scheduled_for.is_some());
        let gap = parse_ts(items[1].scheduled_for.as_deref().unwrap()).unwrap()
            - parse_ts(&items[0].created_at).unwrap();
        assert!((44..=46).contains(&gap), "expected ~45s gap, got {gap}");
    }

    #[test]
    fn enqueue_lists_next_before_timed_and_never_claims_the_draft() {
        let (conn, pid, _d) = db();
        let a = draft(&conn, &pid, "first");
        let b = draft(&conn, &pid, "later");
        let timed = enqueue(&conn, &pid, &b.id, Some("2099-01-01T12:00:00Z")).unwrap();
        let next = enqueue(&conn, &pid, &a.id, None).unwrap();
        assert!(timed.scheduled_for.is_some());
        assert!(next.scheduled_for.is_none());
        let items = list(&conn, &pid).unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].draft_id, a.id, "next-to-post comes first");
        assert_eq!(items[1].draft_id, b.id);
        assert_eq!(items[0].draft.status, "draft");
        assert_eq!(items[1].draft.status, "draft");
        assert!(items.iter().all(|i| i.draft.user_approved_at.is_none()));
    }

    #[test]
    fn queue_cannot_post_without_publish_gate() {
        let (conn, pid, _d) = db();
        let d = draft(&conn, &pid, "queued words");
        let item = enqueue(&conn, &pid, &d.id, None).unwrap();

        let after = drafts::get(&conn, &pid, &d.id).unwrap().unwrap();
        assert_eq!(after.status, "draft");
        assert!(after.user_approved_at.is_none());
        assert!(after.published_at.is_none());

        assert!(matches!(
            gate::approve_top_level(&conn, &pid, &d.id, "queued words", &[], 280, false),
            Err(crate::error::AppError::RulesNotAcknowledged)
        ));
        assert_eq!(drafts::get(&conn, &pid, &d.id).unwrap().unwrap().status, "draft");

        acknowledge(&conn);
        let approval = gate::approve_top_level(&conn, &pid, &d.id, "queued words", &[], 280, false).unwrap();
        assert_eq!(approval.source(), "ogc_publish");
        assert_eq!(approval.text(), "queued words");
        assert_eq!(drafts::get(&conn, &pid, &d.id).unwrap().unwrap().status, "publishing");

        mark_published(&conn, &pid, &d.id, Some("https://x.com/a/status/1")).unwrap();
        remove_for_draft(&conn, &pid, &d.id).unwrap();
        assert!(list(&conn, &pid).unwrap().is_empty());
        assert_eq!(item.draft_id, d.id);
    }

    #[test]
    fn reschedule_remove_and_reject_empty_or_published() {
        let (conn, pid, _d) = db();
        let d = draft(&conn, &pid, "hello");
        let item = enqueue(&conn, &pid, &d.id, None).unwrap();
        let moved = reschedule(&conn, &pid, &item.id, Some("2099-06-01T09:00:00Z")).unwrap();
        assert_eq!(moved.scheduled_for.as_deref(), Some("2099-06-01T09:00:00Z"));
        remove(&conn, &pid, &item.id).unwrap();
        assert!(list(&conn, &pid).unwrap().is_empty());

        let empty = draft(&conn, &pid, "   ");
        assert!(enqueue(&conn, &pid, &empty.id, None).unwrap_err().to_string().contains("write something"));

        let done = draft(&conn, &pid, "gone");
        mark_published(&conn, &pid, &done.id, None).unwrap();
        assert!(enqueue(&conn, &pid, &done.id, None).is_err());
    }

    #[test]
    fn re_enqueue_updates_schedule_instead_of_duplicating() {
        let (conn, pid, _d) = db();
        let d = draft(&conn, &pid, "once");
        enqueue(&conn, &pid, &d.id, None).unwrap();
        enqueue(&conn, &pid, &d.id, Some("2099-02-02T00:00:00Z")).unwrap();
        let items = list(&conn, &pid).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].scheduled_for.as_deref(), Some("2099-02-02T00:00:00Z"));
    }

    #[test]
    fn a_thread_goes_on_when_the_queue_is_listed_while_part_one_is_publishing() {
        let (conn, pid, _d) = db();
        acknowledge(&conn);
        let (a, b) = (draft(&conn, &pid, "part one"), draft(&conn, &pid, "part two"));
        enqueue_thread(&conn, &pid, &[a.id.clone(), b.id.clone()], 0).unwrap();
        gate::approve_top_level(&conn, &pid, &a.id, "part one", &[], 280, false).unwrap();
        assert_eq!(list(&conn, &pid).unwrap().len(), 1, "only part two waits for the owner");
        mark_published(&conn, &pid, &a.id, Some("https://x.com/a/status/1")).unwrap();
        remove_for_draft(&conn, &pid, &a.id).unwrap();
        ensure_thread_gap(&conn, &pid, &b.id, 0, now_epoch_secs()).expect("part one is on X, so part two can go out");
    }

    #[test]
    fn a_thread_goes_on_after_the_owner_discards_part_one() {
        let (conn, pid, _d) = db();
        let parts = ["one", "two", "three"].map(|t| draft(&conn, &pid, t).id);
        enqueue_thread(&conn, &pid, &parts, 0).unwrap();
        drafts::discard(&conn, &pid, &parts[0]).unwrap();
        remove_for_draft(&conn, &pid, &parts[0]).unwrap();
        ensure_thread_gap(&conn, &pid, &parts[1], 0, now_epoch_secs()).expect("part two is now the first part");
        assert!(ensure_thread_gap(&conn, &pid, &parts[2], 0, now_epoch_secs()).is_err(), "part three still waits for part two");
    }

    #[test]
    fn a_thread_that_started_tells_which_parts_are_on_x_also_after_it_goes_into_the_queue_again() {
        let (conn, pid, _d) = db();
        let parts = ["one", "two", "three"].map(|t| draft(&conn, &pid, t).id);
        enqueue_thread(&conn, &pid, &parts, 0).unwrap();
        mark_published(&conn, &pid, &parts[0], Some("https://x.com/a/status/1")).unwrap();
        remove_for_draft(&conn, &pid, &parts[0]).unwrap();
        let complete = || {
            let items = list(&conn, &pid).unwrap();
            assert_eq!(items.len(), 2, "only two parts wait for the owner");
            items[0].earlier_parts.iter().map(|d| d.id.clone()).chain(items.iter().map(|i| i.draft_id.clone())).collect::<Vec<_>>()
        };
        assert_eq!(complete(), parts);
        enqueue_thread(&conn, &pid, &complete(), 0).unwrap();
        assert_eq!(complete(), parts);
    }

    #[test]
    fn a_thread_that_cannot_go_into_the_queue_keeps_the_place_it_has() {
        let (conn, pid, _d) = db();
        let parts = ["one", "two"].map(|t| draft(&conn, &pid, t).id);
        enqueue_thread(&conn, &pid, &parts, 0).unwrap();
        conn.execute("UPDATE ogc_drafts SET status = 'unconfirmed' WHERE id = ?1", [&parts[0]]).unwrap();
        assert!(enqueue_thread(&conn, &pid, &parts, 0).is_err());
        let items = list(&conn, &pid).unwrap();
        assert_eq!(items.iter().map(|i| i.draft_id.as_str()).collect::<Vec<_>>(), [parts[1].as_str()]);
        assert_eq!(items[0].earlier_parts[0].status, "unconfirmed");
    }

    #[test]
    fn a_finished_thread_leaves_no_rows_behind() {
        let (conn, pid, _d) = db();
        let (a, b) = (draft(&conn, &pid, "part one"), draft(&conn, &pid, "part two"));
        enqueue_thread(&conn, &pid, &[a.id.clone(), b.id.clone()], 0).unwrap();
        for id in [&a.id, &b.id] {
            mark_published(&conn, &pid, id, None).unwrap();
            remove_for_draft(&conn, &pid, id).unwrap();
        }
        let rows: i64 = conn.query_row("SELECT COUNT(*) FROM ogc_post_queue", [], |r| r.get(0)).unwrap();
        assert_eq!(rows, 0);
    }
}
