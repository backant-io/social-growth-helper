//! Creator compose saves: pin a draft to resume later.
//!
//! Saving never claims a draft, builds an [`crate::publish::gate::Approval`], or talks to X.
//! Posting still goes through `approve_top_level` after the user confirms.

use super::drafts::{self, OgcDraft};
use super::queue;
use crate::error::{AppError, AppResult};
use crate::util::{new_id, now_rfc3339};
use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct SavedDraft {
    pub id: String,
    pub draft_id: String,
    /// Template to restore when resuming, if known.
    pub format_id: Option<String>,
    pub topic: String,
    pub updated_at: String,
    pub created_at: String,
    pub draft: OgcDraft,
}

const COLS: &str = "s.id, s.draft_id, s.format_id, s.topic, s.updated_at, s.created_at";

fn row(r: &Row) -> rusqlite::Result<(String, String, Option<String>, String, String, String)> {
    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?))
}

fn saveable(status: &str) -> bool {
    matches!(status, "variant" | "draft" | "failed")
}

fn load_item(conn: &Connection, profile_id: &str, save_id: &str) -> AppResult<SavedDraft> {
    let (id, draft_id, format_id, topic, updated_at, created_at): (String, String, Option<String>, String, String, String) = conn
        .query_row(
            &format!("SELECT {COLS} FROM ogc_compose_saves s WHERE s.id = ?1 AND s.profile_id = ?2"),
            params![save_id, profile_id],
            row,
        )
        .map_err(|_| AppError::Validation("saved draft not found".into()))?;
    let draft = drafts::get(conn, profile_id, &draft_id)?.ok_or_else(|| AppError::Validation("draft not found".into()))?;
    Ok(SavedDraft { id, draft_id, format_id, topic, updated_at, created_at, draft })
}

fn find_by_draft(conn: &Connection, profile_id: &str, draft_id: &str) -> AppResult<Option<SavedDraft>> {
    let id: Option<String> = conn
        .query_row(
            "SELECT id FROM ogc_compose_saves WHERE profile_id = ?1 AND draft_id = ?2",
            params![profile_id, draft_id],
            |r| r.get(0),
        )
        .optional()?;
    match id {
        Some(id) => Ok(Some(load_item(conn, profile_id, &id)?)),
        None => Ok(None),
    }
}

/// Pins a draft for later. Does not claim or publish it.
pub fn save(
    conn: &Connection,
    profile_id: &str,
    draft_id: &str,
    format_id: Option<&str>,
    topic: &str,
) -> AppResult<SavedDraft> {
    let draft = drafts::get(conn, profile_id, draft_id)?.ok_or_else(|| AppError::Validation("draft not found".into()))?;
    if !saveable(&draft.status) {
        return Err(AppError::Validation(format!("a {} draft cannot be saved", draft.status)));
    }
    if draft.edited_text.trim().is_empty() && draft.media_paths.is_empty() {
        return Err(AppError::Validation("write something before saving".into()));
    }
    queue::take_out(conn, profile_id, draft_id)?;
    let format_id = format_id.or(draft.viral_format_id.as_deref());
    let topic = topic.trim();
    let now = now_rfc3339();
    if let Some(existing) = find_by_draft(conn, profile_id, draft_id)? {
        conn.execute(
            "UPDATE ogc_compose_saves SET format_id = ?1, topic = ?2, updated_at = ?3 WHERE id = ?4 AND profile_id = ?5",
            params![format_id, topic, now, existing.id, profile_id],
        )?;
        return load_item(conn, profile_id, &existing.id);
    }
    let id = new_id();
    conn.execute(
        "INSERT INTO ogc_compose_saves (id, profile_id, draft_id, format_id, topic, updated_at, created_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)",
        params![id, profile_id, draft_id, format_id, topic, now],
    )?;
    load_item(conn, profile_id, &id)
}

pub fn list(conn: &Connection, profile_id: &str) -> AppResult<Vec<SavedDraft>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {COLS} FROM ogc_compose_saves s \
         WHERE s.profile_id = ?1 \
         ORDER BY s.updated_at DESC, s.created_at DESC"
    ))?;
    let rows = stmt.query_map([profile_id], row)?;
    let mut out = Vec::new();
    for row in rows {
        let (id, draft_id, format_id, topic, updated_at, created_at) = row?;
        let Some(draft) = drafts::get(conn, profile_id, &draft_id)? else { continue };
        if matches!(draft.status.as_str(), "published" | "discarded" | "publishing" | "unconfirmed") {
            continue;
        }
        out.push(SavedDraft { id, draft_id, format_id, topic, updated_at, created_at, draft });
    }
    Ok(out)
}

/// Returns the save so Compose can reopen it. Does not publish and does not delete the pin.
pub fn resume(conn: &Connection, profile_id: &str, save_id: &str) -> AppResult<SavedDraft> {
    let item = load_item(conn, profile_id, save_id)?;
    if !saveable(&item.draft.status) {
        return Err(AppError::Validation(format!("a {} draft cannot be resumed", item.draft.status)));
    }
    // Touch updated_at so a resumed draft floats to the top of the list.
    let now = now_rfc3339();
    conn.execute(
        "UPDATE ogc_compose_saves SET updated_at = ?1 WHERE id = ?2 AND profile_id = ?3",
        params![now, save_id, profile_id],
    )?;
    load_item(conn, profile_id, save_id)
}

/// Removes the pin only. The underlying draft stays until the user discards or posts it.
pub fn remove(conn: &Connection, profile_id: &str, save_id: &str) -> AppResult<()> {
    let n = conn.execute(
        "DELETE FROM ogc_compose_saves WHERE id = ?1 AND profile_id = ?2",
        params![save_id, profile_id],
    )?;
    if n == 0 {
        return Err(AppError::Validation("saved draft not found".into()));
    }
    Ok(())
}

pub fn remove_for_draft(conn: &Connection, profile_id: &str, draft_id: &str) -> AppResult<()> {
    conn.execute(
        "DELETE FROM ogc_compose_saves WHERE profile_id = ?1 AND draft_id = ?2",
        params![profile_id, draft_id],
    )?;
    Ok(())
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
    fn save_lists_and_never_claims() {
        let (conn, pid, _d) = db();
        let a = draft(&conn, &pid, "first");
        let b = draft(&conn, &pid, "second");
        save(&conn, &pid, &a.id, None, "topic a").unwrap();
        save(&conn, &pid, &b.id, Some("fmt-1"), "topic b").unwrap();
        let items = list(&conn, &pid).unwrap();
        assert_eq!(items.len(), 2);
        let by_id: std::collections::HashMap<_, _> = items.iter().map(|i| (i.draft_id.as_str(), i)).collect();
        assert_eq!(by_id[&*b.id].format_id.as_deref(), Some("fmt-1"));
        assert_eq!(by_id[&*b.id].topic, "topic b");
        assert_eq!(by_id[&*a.id].topic, "topic a");
        assert!(items.iter().all(|i| i.draft.status == "draft"));
        assert!(items.iter().all(|i| i.draft.user_approved_at.is_none()));
        assert!(items.iter().all(|i| i.draft.published_at.is_none()));
    }

    #[test]
    fn resume_returns_context_without_publishing() {
        let (conn, pid, _d) = db();
        let d = draft(&conn, &pid, "parked words");
        let saved = save(&conn, &pid, &d.id, Some("fmt"), "shipping").unwrap();
        let resumed = resume(&conn, &pid, &saved.id).unwrap();
        assert_eq!(resumed.draft_id, d.id);
        assert_eq!(resumed.format_id.as_deref(), Some("fmt"));
        assert_eq!(resumed.topic, "shipping");
        assert_eq!(resumed.draft.edited_text, "parked words");
        assert_eq!(drafts::get(&conn, &pid, &d.id).unwrap().unwrap().status, "draft");
        assert!(list(&conn, &pid).unwrap().iter().any(|i| i.id == saved.id));
    }

    #[test]
    fn saves_cannot_post_without_publish_gate() {
        let (conn, pid, _d) = db();
        let d = draft(&conn, &pid, "saved words");
        let _ = save(&conn, &pid, &d.id, None, "").unwrap();

        assert!(matches!(
            gate::approve_top_level(&conn, &pid, &d.id, "saved words", &[], 280, false),
            Err(crate::error::AppError::RulesNotAcknowledged)
        ));
        assert_eq!(drafts::get(&conn, &pid, &d.id).unwrap().unwrap().status, "draft");

        acknowledge(&conn);
        let approval = gate::approve_top_level(&conn, &pid, &d.id, "saved words", &[], 280, false).unwrap();
        assert_eq!(approval.source(), "ogc_publish");
        assert_eq!(drafts::get(&conn, &pid, &d.id).unwrap().unwrap().status, "publishing");
        mark_published(&conn, &pid, &d.id, Some("https://x.com/a/status/1")).unwrap();
        remove_for_draft(&conn, &pid, &d.id).unwrap();
        assert!(list(&conn, &pid).unwrap().is_empty());
    }

    #[test]
    fn remove_and_reject_empty_or_published() {
        let (conn, pid, _d) = db();
        let d = draft(&conn, &pid, "hello");
        let item = save(&conn, &pid, &d.id, None, "t").unwrap();
        remove(&conn, &pid, &item.id).unwrap();
        assert!(list(&conn, &pid).unwrap().is_empty());
        // Draft remains after unpinning.
        assert_eq!(drafts::get(&conn, &pid, &d.id).unwrap().unwrap().status, "draft");

        let empty = draft(&conn, &pid, "   ");
        assert!(save(&conn, &pid, &empty.id, None, "").unwrap_err().to_string().contains("write something"));

        let done = draft(&conn, &pid, "gone");
        mark_published(&conn, &pid, &done.id, None).unwrap();
        assert!(save(&conn, &pid, &done.id, None, "").is_err());
    }

    #[test]
    fn a_post_is_in_the_queue_or_in_the_drafts_and_never_in_both() {
        let (conn, pid, _d) = db();
        let parts = [draft(&conn, &pid, "one").id, draft(&conn, &pid, "two").id];
        let places = || {
            let queued: Vec<_> = queue::list(&conn, &pid).unwrap().into_iter().map(|i| i.draft_id).collect();
            let saved: std::collections::BTreeSet<_> = list(&conn, &pid).unwrap().into_iter().map(|i| i.draft_id).collect();
            (queued, saved)
        };
        let both = std::collections::BTreeSet::from(parts.clone());
        let in_drafts = |ids: &[String]| ids.iter().for_each(|id| drop(save(&conn, &pid, id, None, "").unwrap()));

        in_drafts(&parts);
        assert_eq!(places(), (vec![], both.clone()));
        queue::enqueue(&conn, &pid, &parts[0], None).unwrap();
        assert_eq!(places(), (vec![parts[0].clone()], [parts[1].clone()].into()));
        in_drafts(&parts[..1]);
        queue::enqueue_thread(&conn, &pid, &parts, 0).unwrap();
        assert_eq!(places(), (parts.to_vec(), Default::default()));
        in_drafts(&parts);
        assert_eq!(places(), (vec![], both));
    }

    #[test]
    fn a_post_with_only_an_image_can_be_saved() {
        let (conn, pid, dir) = db();
        let image = dir.path().join("a.png");
        std::fs::write(&image, b"png").unwrap();
        let d = draft(&conn, &pid, "");
        assert!(save(&conn, &pid, &d.id, None, "").is_err());
        drafts::set_media(&conn, &pid, &d.id, &[image]).unwrap();
        save(&conn, &pid, &d.id, None, "").unwrap();
        assert_eq!(list(&conn, &pid).unwrap().len(), 1);
    }

    #[test]
    fn re_save_updates_context_instead_of_duplicating() {
        let (conn, pid, _d) = db();
        let d = draft(&conn, &pid, "once");
        save(&conn, &pid, &d.id, None, "old").unwrap();
        save(&conn, &pid, &d.id, Some("fmt-2"), "new topic").unwrap();
        let items = list(&conn, &pid).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].format_id.as_deref(), Some("fmt-2"));
        assert_eq!(items[0].topic, "new topic");
    }

    #[test]
    fn list_drops_published_or_discarded_pins() {
        let (conn, pid, _d) = db();
        let d = draft(&conn, &pid, "bye");
        save(&conn, &pid, &d.id, None, "").unwrap();
        mark_published(&conn, &pid, &d.id, None).unwrap();
        assert!(list(&conn, &pid).unwrap().is_empty());
    }
}
