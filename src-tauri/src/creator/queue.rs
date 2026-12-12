//! Creator post queue: drafts waiting for an explicit Publish click.
//!
//! Items may be "next to post" (`scheduled_for = None`) or timed. The time is a reminder only —
//! nothing here claims a draft, builds an [`crate::publish::gate::Approval`], or talks to X.
//! Posting still goes through `approve_top_level` after the user confirms.

use super::drafts::{self, OgcDraft};
use crate::error::{AppError, AppResult};
use crate::util::{new_id, now_rfc3339};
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
    pub draft: OgcDraft,
}

const COLS: &str = "q.id, q.draft_id, q.scheduled_for, q.position, q.created_at";

fn row(r: &Row) -> rusqlite::Result<(String, String, Option<String>, i64, String)> {
    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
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

fn load_item(conn: &Connection, profile_id: &str, queue_id: &str) -> AppResult<QueueItem> {
    let (id, draft_id, scheduled_for, position, created_at): (String, String, Option<String>, i64, String) = conn
        .query_row(
            &format!("SELECT {COLS} FROM ogc_post_queue q WHERE q.id = ?1 AND q.profile_id = ?2"),
            params![queue_id, profile_id],
            row,
        )
        .map_err(|_| AppError::Validation("queue item not found".into()))?;
    let draft = drafts::get(conn, profile_id, &draft_id)?
        .ok_or_else(|| AppError::Validation("draft not found".into()))?;
    Ok(QueueItem { id, draft_id, scheduled_for, position, created_at, draft })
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
        "INSERT INTO ogc_post_queue (id, profile_id, draft_id, scheduled_for, position, created_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![id, profile_id, draft_id, scheduled_for, position, created],
    )?;
    load_item(conn, profile_id, &id)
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

/// Next-to-post first (null schedule), then soonest time, then position.
pub fn list(conn: &Connection, profile_id: &str) -> AppResult<Vec<QueueItem>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {COLS} FROM ogc_post_queue q \
         WHERE q.profile_id = ?1 \
         ORDER BY (q.scheduled_for IS NOT NULL), q.scheduled_for ASC, q.position ASC, q.created_at ASC"
    ))?;
    let rows = stmt.query_map([profile_id], row)?;
    let mut out = Vec::new();
    for row in rows {
        let (id, draft_id, scheduled_for, position, created_at) = row?;
        let Some(draft) = drafts::get(conn, profile_id, &draft_id)? else { continue };
        // Drop queue rows whose draft was published or discarded elsewhere.
        if matches!(draft.status.as_str(), "published" | "discarded" | "publishing" | "unconfirmed") {
            let _ = conn.execute("DELETE FROM ogc_post_queue WHERE id = ?1", [&id]);
            continue;
        }
        out.push(QueueItem { id, draft_id, scheduled_for, position, created_at, draft });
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

        // The queue itself never flips status toward publishing.
        let after = drafts::get(&conn, &pid, &d.id).unwrap().unwrap();
        assert_eq!(after.status, "draft");
        assert!(after.user_approved_at.is_none());
        assert!(after.published_at.is_none());

        // Without acknowledgement / Publish confirm, the ownership gate refuses.
        assert!(matches!(
            gate::approve_top_level(&conn, &pid, &d.id, "queued words", 280, false),
            Err(crate::error::AppError::RulesNotAcknowledged)
        ));
        assert_eq!(drafts::get(&conn, &pid, &d.id).unwrap().unwrap().status, "draft");

        acknowledge(&conn);
        let approval = gate::approve_top_level(&conn, &pid, &d.id, "queued words", 280, false).unwrap();
        assert_eq!(approval.source(), "ogc_publish");
        assert_eq!(approval.text(), "queued words");
        assert_eq!(drafts::get(&conn, &pid, &d.id).unwrap().unwrap().status, "publishing");

        // Still only the gate claimed it — remove the queue row after a successful publish mark.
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
}
