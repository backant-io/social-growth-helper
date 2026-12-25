use super::gate::Approval;
use super::repo as prepo;
use crate::creator::drafts as ogc;
use crate::drafts::bundle::{text_action, ActionKind};
use crate::drafts::attempts::{self, Attempt, Standing, Submission, TextKind};
use crate::drafts::repo as drepo;
use crate::error::AppResult;
use crate::util::format_unix;
use rusqlite::{params, Connection, OptionalExtension};

pub const NOT_CONFIRMED: &str = "Not confirmed yet";
const OWNER_SAID_NO: &str = "You said that it is not on X.";
const TEXT_NOT_KNOWN: &str = "The text can be different from the text on X.";
const STOPPED_BEFORE_POST: &str = "The app stopped before anything was posted.";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Shown {
    Posted { post_id: Option<String> },
    NotConfirmed,
    DidntPost(String),
}

impl Submission {
    pub fn of(a: &Approval) -> Option<Self> {
        if let Some((draft_id, text, _)) = a.top_level() {
            return Some(Self { draft_id: draft_id.into(), kind: TextKind::Post, target_handle: a.handle().into(), target_post_id: a.platform_post_id().into(), text: text.into() });
        }
        let kind = match text_action(&a.bundle())? {
            ActionKind::Reply => TextKind::Reply,
            _ => TextKind::Quote,
        };
        Some(Self { draft_id: a.draft_id()?.into(), kind, target_handle: a.handle().into(), target_post_id: a.platform_post_id().into(), text: a.text().into() })
    }
}

pub fn close_engagement(conn: &Connection, draft_id: &str, problem: Option<&str>) -> AppResult<Shown> {
    let standing = attempts::standing(conn, draft_id)?;
    let shown = shown(&standing, problem);
    match (&shown, &standing) {
        (Shown::Posted { post_id }, Standing::OnX(seen)) => {
            prepo::mark_published(conn, draft_id, post_id.as_deref(), seen.url.as_deref())?;
            conn.execute(
                "UPDATE reply_drafts SET published_at = ?2, error_message = ?3 WHERE id = ?1",
                params![draft_id, format_unix(seen.clicked_at), note_beside_posted(conn, seen)?],
            )?;
        }
        (Shown::Posted { .. }, _) => prepo::mark_published(conn, draft_id, None, None)?,
        (Shown::NotConfirmed, _) => drepo::set_status(conn, draft_id, "unconfirmed", None)?,
        (Shown::DidntPost(why), _) => drepo::set_status(conn, draft_id, "failed", Some(why))?,
    }
    Ok(shown)
}

fn note_beside_posted(conn: &Connection, seen: &Attempt) -> AppResult<Option<String>> {
    let missing = steps_not_done(conn, &seen.submission.draft_id)?;
    let notes: Vec<String> = missing.into_iter().chain((!seen.text_known).then(|| TEXT_NOT_KNOWN.to_string())).collect();
    Ok((!notes.is_empty()).then(|| notes.join(" ")))
}

fn steps_not_done(conn: &Connection, draft_id: &str) -> AppResult<Option<String>> {
    let wanted = drepo::bundle_of(conn, draft_id)?;
    let missing: Vec<String> = drepo::steps(conn, draft_id)?
        .into_iter()
        .filter(|s| matches!(s.status.as_str(), "failed" | "pending") && wanted.iter().any(|a| !a.is_text() && a.as_str() == s.action))
        .map(|s| s.action)
        .collect();
    Ok((!missing.is_empty()).then(|| format!("Not done: {}.", missing.join(", "))))
}

pub fn close_own_post(conn: &Connection, profile_id: &str, draft_id: &str, problem: Option<&str>) -> AppResult<Shown> {
    let standing = attempts::standing(conn, draft_id)?;
    let shown = shown(&standing, problem);
    match (&shown, &standing) {
        (Shown::Posted { .. }, Standing::OnX(seen)) => {
            ogc::mark_published(conn, profile_id, draft_id, seen.url.as_deref())?;
            conn.execute("UPDATE ogc_drafts SET published_at = ?2, error_message = ?3 WHERE id = ?1", params![draft_id, format_unix(seen.clicked_at), (!seen.text_known).then_some(TEXT_NOT_KNOWN)])?;
        }
        (Shown::Posted { .. }, _) => ogc::mark_published(conn, profile_id, draft_id, None)?,
        (Shown::NotConfirmed, _) => ogc::mark_failed(conn, profile_id, draft_id, NOT_CONFIRMED, true)?,
        (Shown::DidntPost(why), _) => ogc::mark_failed(conn, profile_id, draft_id, why, false)?,
    }
    Ok(shown)
}

fn shown(standing: &Standing, problem: Option<&str>) -> Shown {
    match (standing, problem) {
        (Standing::OnX(seen), _) => Shown::Posted { post_id: Attempt::post_id(seen) },
        (Standing::Unknown, _) => Shown::NotConfirmed,
        (Standing::NotOnX, None) => Shown::Posted { post_id: None },
        (Standing::NotOnX, Some(why)) => Shown::DidntPost(why.to_string()),
    }
}

pub fn close_approval(conn: &Connection, profile_id: &str, a: &Approval, problem: &str) -> AppResult<()> {
    if let Some((draft_id, _, _)) = a.top_level() {
        close_own_post(conn, profile_id, draft_id, Some(problem))?;
    } else if let Some(draft_id) = a.draft_id() {
        close_engagement(conn, draft_id, Some(problem))?;
    }
    Ok(())
}

pub fn owner_says_on_x(conn: &Connection, profile_id: &str, draft_id: &str, url: Option<&str>) -> AppResult<()> {
    let tx = conn.unchecked_transaction()?;
    attempts::owner_says_on_x(&tx, draft_id, url)?;
    let Standing::OnX(seen) = attempts::standing(&tx, draft_id)? else { return Ok(()) };
    let post_id = seen.post_id();
    match seen.submission.kind {
        TextKind::Post => {
            if status_of(&tx, "SELECT status FROM ogc_drafts WHERE id = ?1", draft_id)?.is_some_and(|s| s != "discarded") {
                close_own_post(&tx, profile_id, draft_id, None)?;
            }
            ogc::write_audit(&tx, profile_id, draft_id, "owner", true, None, None)?;
            prepo::record_event(&tx, profile_id, post_id.as_deref().unwrap_or(draft_id), "ogc", "publish", true)?;
        }
        kind => {
            if status_of(&tx, "SELECT status FROM reply_drafts WHERE id = ?1", draft_id)?.is_some_and(|s| s != "discarded") {
                tx.execute("UPDATE draft_steps SET status = 'done', detail = NULL WHERE draft_id = ?1 AND action = ?2", params![draft_id, kind.as_str()])?;
                close_engagement(&tx, draft_id, None)?;
            }
            prepo::record_event(&tx, profile_id, &seen.submission.target_post_id, kind.as_str(), "publish", true)?;
        }
    }
    tx.commit()?;
    Ok(())
}

pub fn store_link(conn: &Connection, profile_id: &str, attempt: &Attempt, url: &str) -> AppResult<()> {
    let tx = conn.unchecked_transaction()?;
    let draft_id = &attempt.submission.draft_id;
    attempts::mark_on_x(&tx, &attempt.id, Some(url))?;
    show_link(&tx, profile_id, draft_id, url)?;
    tx.commit()?;
    crate::creator::commands::after_own_post(conn, profile_id, draft_id)
}

fn show_link(conn: &Connection, profile_id: &str, draft_id: &str, url: &str) -> AppResult<()> {
    let post_id = ogc::extract_status_id_from_url(url);
    for draft in [
        "UPDATE reply_drafts SET published_url = ?1, published_post_id = ?2 WHERE id = ?3 AND profile_id = ?4 AND status = 'published'",
        "UPDATE ogc_drafts SET published_url = ?1, published_post_id = ?2 WHERE id = ?3 AND profile_id = ?4 AND status = 'published'",
    ] {
        conn.execute(draft, params![url, post_id, draft_id, profile_id])?;
    }
    Ok(())
}

pub fn owner_says_not_on_x(conn: &Connection, draft_id: &str) -> AppResult<()> {
    let tx = conn.unchecked_transaction()?;
    attempts::owner_says_not_on_x(&tx, draft_id)?;
    tx.execute("UPDATE ogc_drafts SET status = 'failed', error_message = ?2 WHERE id = ?1 AND status = 'unconfirmed'", [draft_id, OWNER_SAID_NO])?;
    tx.execute("UPDATE reply_drafts SET status = 'failed', error_message = ?2 WHERE id = ?1 AND status = 'unconfirmed'", [draft_id, OWNER_SAID_NO])?;
    tx.commit()?;
    Ok(())
}

fn status_of(conn: &Connection, sql: &str, draft_id: &str) -> AppResult<Option<String>> {
    Ok(conn.query_row(sql, [draft_id], |r| r.get(0)).optional()?)
}

pub fn close_drafts_with_a_known_result(conn: &Connection, profile_id: &str) -> AppResult<()> {
    let is_open = |status: Option<String>| status.is_some_and(|s| !matches!(s.as_str(), "published" | "discarded"));
    for draft_id in attempts::drafts_on_x_or_unknown(conn, profile_id)? {
        if is_open(status_of(conn, "SELECT status FROM reply_drafts WHERE id = ?1", &draft_id)?) {
            close_engagement(conn, &draft_id, None)?;
        } else if is_open(status_of(conn, "SELECT status FROM ogc_drafts WHERE id = ?1", &draft_id)?) {
            close_own_post(conn, profile_id, &draft_id, None)?;
        } else if let Standing::OnX(Attempt { url: Some(url), .. }) = attempts::standing(conn, &draft_id)? {
            show_link(conn, profile_id, &draft_id, &url)?;
        }
    }
    Ok(())
}

pub fn close_dead_jobs(conn: &Connection, is_alive: impl Fn(&str) -> bool) -> AppResult<()> {
    for (draft_id, _) in ids(conn, "SELECT id, profile_id FROM reply_drafts WHERE status IN ('queued_for_publish', 'publishing')")? {
        if !is_alive(&draft_id) {
            close_engagement(conn, &draft_id, Some(STOPPED_BEFORE_POST))?;
        }
    }
    for (draft_id, profile_id) in ids(conn, "SELECT id, profile_id FROM ogc_drafts WHERE status = 'publishing'")? {
        if !is_alive(&draft_id) {
            close_own_post(conn, &profile_id, &draft_id, Some(STOPPED_BEFORE_POST))?;
        }
    }
    Ok(())
}

pub fn recover_interrupted(conn: &Connection) -> AppResult<()> {
    close_dead_jobs(conn, |_| false)?;
    crate::auto_dm::drafts::recover_interrupted(conn)?;
    Ok(())
}

fn ids(conn: &Connection, sql: &str) -> AppResult<Vec<(String, String)>> {
    let mut stmt = conn.prepare(sql)?;
    let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}
