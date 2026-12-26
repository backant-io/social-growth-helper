//! Auto DM draft storage. Suggest / edit / discard never claim or send.
//! Only [`claim`] (called from the publish gate after a user confirm) flips toward send.

use super::{get_settings, AutoDmSettings};
use crate::error::{AppError, AppResult};
use crate::util::{new_id, now_epoch_secs, now_rfc3339};
use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::{Deserialize, Serialize};

pub const MAX_CHARS: usize = 1000;
const SENT_SHOWN: u32 = 50;
const NOT_CONFIRMED: &str = "X did not show this message yet. Select Send again: the app looks in the chat first and sends it only if it is not there.";
const STOPPED: &str = "The app stopped before it sent this message.";
const NO_QUESTION: &str = "Write what this person asked you. The app drafts messages only to people who wrote first.";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AutoDmDraft {
    pub id: String,
    pub recipient_handle: String,
    pub trigger_kind: String,
    pub trigger_note: String,
    pub initial_text: String,
    pub edited_text: String,
    pub status: String,
    pub user_approved_at: Option<String>,
    pub sent_at: Option<String>,
    pub error_message: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SuggestInput {
    pub recipient_handle: String,
    pub trigger_kind: String,
    pub trigger_note: String,
    pub text: Option<String>,
}

fn row(r: &Row<'_>) -> rusqlite::Result<AutoDmDraft> {
    Ok(AutoDmDraft {
        id: r.get(0)?,
        recipient_handle: r.get(1)?,
        trigger_kind: r.get(2)?,
        trigger_note: r.get(3)?,
        initial_text: r.get(4)?,
        edited_text: r.get(5)?,
        status: r.get(6)?,
        user_approved_at: r.get(7)?,
        sent_at: r.get(8)?,
        error_message: r.get(9)?,
        created_at: r.get(10)?,
    })
}

const COLS: &str = "id, recipient_handle, trigger_kind, trigger_note, initial_text, edited_text, status, \
    user_approved_at, sent_at, error_message, created_at";

fn normalize_handle(raw: &str) -> AppResult<String> {
    let h = raw.trim().trim_start_matches('@').trim();
    if h.is_empty() || h.len() > 15 || !h.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return Err(AppError::Validation("enter a valid @handle".into()));
    }
    Ok(h.to_string())
}

fn editable(status: &str) -> bool {
    matches!(status, "draft" | "failed")
}

fn require_enabled(conn: &Connection) -> AppResult<AutoDmSettings> {
    let s = get_settings(conn);
    if !s.enabled {
        return Err(AppError::Validation("Auto DM is off. Turn it on in Settings.".into()));
    }
    Ok(s)
}

pub fn get(conn: &Connection, profile_id: &str, id: &str) -> AppResult<Option<AutoDmDraft>> {
    conn.query_row(
        &format!("SELECT {COLS} FROM auto_dm_drafts WHERE id = ?1 AND profile_id = ?2"),
        params![id, profile_id],
        row,
    )
    .optional()
    .map_err(Into::into)
}

fn must_get(conn: &Connection, profile_id: &str, id: &str) -> AppResult<AutoDmDraft> {
    get(conn, profile_id, id)?.ok_or_else(|| AppError::Validation("DM draft not found".into()))
}

/// Open review items (draft + failed), newest first. Confirmed/sent stay out of the active queue.
pub fn list_queue(conn: &Connection, profile_id: &str) -> AppResult<Vec<AutoDmDraft>> {
    let mut st = conn.prepare(&format!(
        "SELECT {COLS} FROM auto_dm_drafts \
         WHERE profile_id = ?1 AND status IN ('draft', 'failed') \
         ORDER BY created_at DESC"
    ))?;
    let rows = st.query_map([profile_id], row)?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

pub fn list_sent(conn: &Connection, profile_id: &str) -> AppResult<Vec<AutoDmDraft>> {
    let mut st = conn.prepare(&format!("SELECT {COLS} FROM auto_dm_drafts WHERE profile_id = ?1 AND status = 'sent' ORDER BY sent_at DESC LIMIT ?2"))?;
    let rows = st.query_map(params![profile_id, SENT_SHOWN], row)?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

pub struct Asked {
    pub handle: String,
    pub kind: &'static str,
    pub question: String,
}

pub fn who_asked(conn: &Connection, input: &SuggestInput) -> AppResult<Asked> {
    require_enabled(conn)?;
    let handle = normalize_handle(&input.recipient_handle)?;
    let kind = match input.trigger_kind.trim() {
        "keyword_reply" => "keyword_reply",
        "prior_ask" | "" => "prior_ask",
        _ => return Err(AppError::Validation("pick a consent reason: they messaged first, or a keyword reply".into())),
    };
    let question = input.trigger_note.trim().to_string();
    if question.is_empty() {
        return Err(AppError::Validation(NO_QUESTION.into()));
    }
    Ok(Asked { handle, kind, question })
}

pub fn insert(conn: &Connection, profile_id: &str, asked: &Asked, text: &str) -> AppResult<AutoDmDraft> {
    let text = text.trim();
    if text.chars().count() > MAX_CHARS {
        return Err(AppError::Validation(format!("keep the DM under {MAX_CHARS} characters")));
    }
    let id = new_id();
    let created = now_rfc3339();
    conn.execute(
        "INSERT INTO auto_dm_drafts \
         (id, profile_id, recipient_handle, trigger_kind, trigger_note, initial_text, edited_text, status, created_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6, 'draft', ?7)",
        params![id, profile_id, asked.handle, asked.kind, asked.question, text, created],
    )?;
    must_get(conn, profile_id, &id)
}

pub fn edit(conn: &Connection, profile_id: &str, id: &str, text: &str) -> AppResult<AutoDmDraft> {
    let d = must_get(conn, profile_id, id)?;
    if !editable(&d.status) {
        return Err(AppError::Validation(format!("a {} DM cannot be edited", d.status)));
    }
    let text = text.trim();
    if text.is_empty() {
        return Err(AppError::Validation("write something before saving".into()));
    }
    if text == d.edited_text {
        return Ok(d);
    }
    if last_click(conn, id)?.is_some() {
        return Err(AppError::Validation("This text is possibly on X already. Select Send first: the app looks in the chat.".into()));
    }
    if text.chars().count() > MAX_CHARS {
        return Err(AppError::Validation(format!("keep the DM under {MAX_CHARS} characters")));
    }
    conn.execute(
        "UPDATE auto_dm_drafts SET edited_text = ?1, error_message = NULL WHERE id = ?2 AND profile_id = ?3",
        params![text, id, profile_id],
    )?;
    must_get(conn, profile_id, id)
}

pub fn discard(conn: &Connection, profile_id: &str, id: &str) -> AppResult<()> {
    let d = must_get(conn, profile_id, id)?;
    if !editable(&d.status) {
        return Err(AppError::Validation(format!("a {} DM cannot be discarded", d.status)));
    }
    conn.execute(
        "UPDATE auto_dm_drafts SET status = 'discarded', error_message = NULL WHERE id = ?1 AND profile_id = ?2",
        params![id, profile_id],
    )?;
    Ok(())
}

/// Confirmed sends today (UTC day), for the daily cap.
pub fn confirmed_today(conn: &Connection, profile_id: &str) -> AppResult<u32> {
    confirmed_today_without(conn, profile_id, "")
}

fn confirmed_today_without(conn: &Connection, profile_id: &str, draft_id: &str) -> AppResult<u32> {
    let now = now_epoch_secs();
    let day_start = now - now.rem_euclid(86_400);
    let start = crate::util::format_unix(day_start);
    let n: i64 = conn.query_row(
        "SELECT COUNT(*) FROM auto_dm_drafts \
         WHERE profile_id = ?1 AND id <> ?3 AND user_approved_at >= ?2 \
           AND (status IN ('sending', 'sent') OR (status IN ('failed', 'discarded') AND clicked_at IS NOT NULL))",
        params![profile_id, start, draft_id],
        |r| r.get(0),
    )?;
    Ok(n as u32)
}

pub fn require_under_cap(conn: &Connection, profile_id: &str, draft_id: &str) -> AppResult<()> {
    let s = get_settings(conn);
    let used = confirmed_today_without(conn, profile_id, draft_id)?;
    if used >= s.daily_cap {
        return Err(AppError::Validation(format!(
            "Daily DM cap reached ({used}/{}). Nothing else sends today.",
            s.daily_cap
        )));
    }
    Ok(())
}

/// A draft claimed for send. Built only by [`claim`], which the publish gate calls after confirm.
#[derive(Debug)]
pub struct ClaimedDm {
    draft_id: String,
    handle: String,
    text: String,
}

impl ClaimedDm {
    pub fn draft_id(&self) -> &str {
        &self.draft_id
    }
    pub fn handle(&self) -> &str {
        &self.handle
    }
    pub fn text(&self) -> &str {
        &self.text
    }
}

/// Records approval and claims the draft atomically. Exact `expected_text` must match stored text.
pub(crate) fn claim(conn: &Connection, profile_id: &str, id: &str, expected_text: &str) -> AppResult<ClaimedDm> {
    let d = must_get(conn, profile_id, id)?;
    if d.edited_text != expected_text {
        return Err(AppError::Validation(
            "The text changed after the confirmation opened. Review it and confirm again.".into(),
        ));
    }
    let text = d.edited_text.trim().to_string();
    if text.is_empty() {
        return Err(AppError::Validation("the DM is empty".into()));
    }
    if text.chars().count() > MAX_CHARS {
        return Err(AppError::Validation(format!(
            "the DM is {} characters; the limit is {MAX_CHARS}",
            text.chars().count()
        )));
    }
    let claimed = conn.execute(
        "UPDATE auto_dm_drafts SET status = 'sending', user_approved_at = ?1, error_message = NULL \
         WHERE id = ?2 AND profile_id = ?3 AND status IN ('draft', 'failed')",
        params![now_rfc3339(), id, profile_id],
    )?;
    if claimed == 0 {
        return Err(AppError::Validation(format!("a {} DM cannot be sent", d.status)));
    }
    Ok(ClaimedDm {
        draft_id: id.to_string(),
        handle: d.recipient_handle,
        text,
    })
}

pub(super) struct Click {
    pub seen_before: Option<u32>,
}

pub(super) fn last_click(conn: &Connection, id: &str) -> AppResult<Option<Click>> {
    let mut st = conn.prepare("SELECT seen_before_click FROM auto_dm_drafts WHERE id = ?1 AND clicked_at IS NOT NULL")?;
    Ok(st.query_row([id], |r| Ok(Click { seen_before: r.get(0)? })).optional()?)
}

pub(super) fn record_click(conn: &Connection, id: &str, seen_before: Option<u32>) -> AppResult<()> {
    conn.pragma_update(None, "synchronous", "FULL")?;
    let written = conn.execute("UPDATE auto_dm_drafts SET clicked_at = ?1, seen_before_click = ?2 WHERE id = ?3 AND status = 'sending'", params![now_rfc3339(), seen_before, id]);
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    if written? == 0 {
        return Err(AppError::Validation("This message is not ready to send.".into()));
    }
    Ok(())
}

pub(super) fn forget_click(conn: &Connection, id: &str) -> AppResult<()> {
    conn.execute("UPDATE auto_dm_drafts SET clicked_at = NULL, seen_before_click = NULL WHERE id = ?1 AND status = 'sending'", [id])?;
    Ok(())
}

pub(super) fn mark_sent(conn: &Connection, profile_id: &str, id: &str) -> AppResult<AutoDmDraft> {
    conn.execute(
        "UPDATE auto_dm_drafts SET status = 'sent', sent_at = clicked_at, error_message = NULL WHERE id = ?1 AND profile_id = ?2 AND status = 'sending'",
        params![id, profile_id],
    )?;
    must_get(conn, profile_id, id)
}

pub fn close(conn: &Connection, profile_id: &str, id: &str, problem: &str) -> AppResult<AutoDmDraft> {
    let clicked = last_click(conn, id)?.is_some();
    refuse(conn, profile_id, id, if clicked { NOT_CONFIRMED } else { problem })
}

pub(super) fn refuse(conn: &Connection, profile_id: &str, id: &str, why: &str) -> AppResult<AutoDmDraft> {
    conn.execute(
        "UPDATE auto_dm_drafts SET status = 'failed', error_message = ?1, \
             user_approved_at = CASE WHEN clicked_at IS NULL THEN NULL ELSE user_approved_at END \
         WHERE id = ?2 AND profile_id = ?3 AND status = 'sending'",
        params![why, id, profile_id],
    )?;
    must_get(conn, profile_id, id)
}

pub fn recover_interrupted(conn: &Connection) -> AppResult<()> {
    let mut st = conn.prepare("SELECT id, profile_id FROM auto_dm_drafts WHERE status = 'sending'")?;
    let open: Vec<(String, String)> = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
    for (id, profile_id) in open {
        close(conn, &profile_id, &id, STOPPED)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auto_dm::{save_settings, AutoDmSettings};
    use crate::drafts::repo::testutil::{acknowledge, db};
    use crate::publish::gate;

    fn on(conn: &Connection) {
        save_settings(conn, &AutoDmSettings { enabled: true, daily_cap: 5 }).unwrap();
    }

    fn input(handle: &str) -> SuggestInput {
        SuggestInput { recipient_handle: handle.into(), trigger_kind: "prior_ask".into(), trigger_note: "they asked for the list".into(), text: None }
    }

    fn suggest(conn: &Connection, profile_id: &str, input: &SuggestInput) -> AppResult<AutoDmDraft> {
        insert(conn, profile_id, &who_asked(conn, input)?, "Here is the list.")
    }

    #[test]
    fn nobody_gets_a_draft_without_a_question() {
        let (conn, _) = db();
        on(&conn);
        for note in ["", "  "] {
            let why = who_asked(&conn, &SuggestInput { trigger_note: note.into(), ..input("alice") }).err().unwrap().to_string();
            assert!(why.contains("what this person asked"), "{why}");
        }
    }

    #[test]
    fn a_sent_message_stays_in_the_history() {
        let (conn, pid) = db();
        on(&conn);
        acknowledge(&conn);
        let d = suggest(&conn, &pid, &input("alice")).unwrap();
        gate::approve_dm(&conn, &pid, &d.id, &d.edited_text, false).unwrap();
        record_click(&conn, &d.id, Some(0)).unwrap();
        assert!(list_sent(&conn, &pid).unwrap().is_empty());
        mark_sent(&conn, &pid, &d.id).unwrap();
        assert!(list_queue(&conn, &pid).unwrap().is_empty());
        assert_eq!(list_sent(&conn, &pid).unwrap()[0].recipient_handle, "alice");
    }

    #[test]
    fn suggest_refuses_when_off_and_never_approves() {
        let (conn, pid) = db();
        let err = suggest(&conn, &pid, &input("alice")).unwrap_err().to_string();
        assert!(err.contains("Auto DM is off"), "{err}");
        on(&conn);
        let d = suggest(&conn, &pid, &input("alice")).unwrap();
        assert_eq!(d.status, "draft");
        assert!(d.user_approved_at.is_none());
        assert!(d.sent_at.is_none());
        assert_eq!(d.recipient_handle, "alice");
        assert!(!d.edited_text.is_empty());
    }

    #[test]
    fn edit_discard_and_queue_list() {
        let (conn, pid) = db();
        on(&conn);
        let d = suggest(&conn, &pid, &input("bob")).unwrap();
        let edited = edit(&conn, &pid, &d.id, "Hi Bob — thanks for the note.").unwrap();
        assert_eq!(edited.edited_text, "Hi Bob — thanks for the note.");
        assert_eq!(list_queue(&conn, &pid).unwrap().len(), 1);
        discard(&conn, &pid, &d.id).unwrap();
        assert!(list_queue(&conn, &pid).unwrap().is_empty());
    }

    #[test]
    fn drafts_cannot_send_without_confirm_gate() {
        let (conn, pid) = db();
        on(&conn);
        let d = suggest(&conn, &pid, &input("cara")).unwrap();

        // Queue alone never claims.
        assert_eq!(must_get(&conn, &pid, &d.id).unwrap().status, "draft");
        assert!(must_get(&conn, &pid, &d.id).unwrap().user_approved_at.is_none());

        // Without acknowledgement / confirm, the ownership gate refuses.
        assert!(matches!(
            gate::approve_dm(&conn, &pid, &d.id, &d.edited_text, false),
            Err(AppError::RulesNotAcknowledged)
        ));
        assert_eq!(must_get(&conn, &pid, &d.id).unwrap().status, "draft");

        acknowledge(&conn);
        let wrong = gate::approve_dm(&conn, &pid, &d.id, "other text", false).unwrap_err().to_string();
        assert!(wrong.contains("changed"), "{wrong}");
        assert_eq!(must_get(&conn, &pid, &d.id).unwrap().status, "draft");

        let a = gate::approve_dm(&conn, &pid, &d.id, &d.edited_text, false).unwrap();
        assert_eq!(a.source(), "auto_dm");
        assert_eq!(a.kind(), "dm");
        assert_eq!(a.text(), d.edited_text);
        assert_eq!(must_get(&conn, &pid, &d.id).unwrap().status, "sending");
        assert!(must_get(&conn, &pid, &d.id).unwrap().user_approved_at.is_some());

        // Second click cannot claim again.
        assert!(gate::approve_dm(&conn, &pid, &d.id, &d.edited_text, false).is_err());
    }

    #[test]
    fn daily_cap_blocks_further_confirms() {
        let (conn, pid) = db();
        save_settings(&conn, &AutoDmSettings { enabled: true, daily_cap: 1 }).unwrap();
        acknowledge(&conn);
        let a = suggest(&conn, &pid, &input("one")).unwrap();
        gate::approve_dm(&conn, &pid, &a.id, &a.edited_text, false).unwrap();
        record_click(&conn, &a.id, Some(0)).unwrap();
        assert_eq!(mark_sent(&conn, &pid, &a.id).unwrap().status, "sent");
        let b = suggest(&conn, &pid, &input("two")).unwrap();
        let err = gate::approve_dm(&conn, &pid, &b.id, &b.edited_text, false).unwrap_err().to_string();
        assert!(err.contains("Daily DM cap"), "{err}");
        assert_eq!(must_get(&conn, &pid, &b.id).unwrap().status, "draft");
    }

    #[test]
    fn a_message_is_back_in_the_review_list_after_a_crash_during_send() {
        let dir = tempfile::tempdir().unwrap();
        let (path, backups) = (dir.path().join("app.db"), dir.path().join("backups"));
        let (pid, id) = {
            let (conn, _) = crate::storage::open(&path, &backups).unwrap();
            let pid = crate::storage::repo::ensure_default_profile(&conn, "/tmp/p").unwrap();
            on(&conn);
            acknowledge(&conn);
            let d = suggest(&conn, &pid, &input("alice")).unwrap();
            gate::approve_dm(&conn, &pid, &d.id, &d.edited_text, false).unwrap();
            (pid, d.id)
        };
        let (conn, _) = crate::storage::open(&path, &backups).unwrap();
        crate::publish::outcome::recover_interrupted(&conn).unwrap();

        let listed = list_queue(&conn, &pid).unwrap();
        assert_eq!(listed.iter().map(|d| d.id.as_str()).collect::<Vec<_>>(), [id.as_str()], "the owner sees the message again");
        assert_eq!((listed[0].status.as_str(), listed[0].error_message.as_deref()), ("failed", Some(STOPPED)), "nothing was sent");
        assert_eq!(confirmed_today(&conn, &pid).unwrap(), 0, "a message that was not sent does not use the daily limit");
        discard(&conn, &pid, &id).unwrap();
    }
}
