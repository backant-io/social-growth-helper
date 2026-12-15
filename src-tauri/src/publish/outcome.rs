use super::attempts::{self, Standing, Submission, TextKind};
use super::gate::Approval;
use super::repo as prepo;
use crate::creator::drafts as ogc;
use crate::drafts::bundle::{text_action, ActionKind};
use crate::drafts::repo as drepo;
use crate::error::AppResult;
use rusqlite::{params, Connection};

pub const NOT_CONFIRMED: &str = "Not confirmed yet";
const CLOSED_BEFORE_POST: &str = "The app closed before anything was posted.";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Shown {
    Posted { post_id: Option<String> },
    NotConfirmed,
    DidntPost(String),
}

impl Submission {
    pub fn of(a: &Approval) -> Option<Self> {
        if let Some((draft_id, text, _)) = a.top_level() {
            return Some(Self { draft_id: draft_id.into(), kind: TextKind::Post, target_handle: String::new(), target_post_id: String::new(), text: text.into() });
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
        (Shown::Posted { post_id }, Standing::OnX { url, text }) => {
            prepo::mark_published(conn, draft_id, post_id.as_deref(), url.as_deref())?;
            conn.execute("UPDATE reply_drafts SET edited_text = ?2 WHERE id = ?1", params![draft_id, text])?;
        }
        (Shown::Posted { .. }, _) => prepo::mark_published(conn, draft_id, None, None)?,
        (Shown::NotConfirmed, _) => drepo::set_status(conn, draft_id, "failed", Some(NOT_CONFIRMED))?,
        (Shown::DidntPost(why), _) => drepo::set_status(conn, draft_id, "failed", Some(why))?,
    }
    Ok(shown)
}

pub fn close_own_post(conn: &Connection, profile_id: &str, draft_id: &str, problem: Option<&str>) -> AppResult<Shown> {
    let standing = attempts::standing(conn, draft_id)?;
    let shown = shown(&standing, problem);
    match (&shown, &standing) {
        (Shown::Posted { .. }, Standing::OnX { url, text }) => {
            ogc::mark_published(conn, profile_id, draft_id, url.as_deref())?;
            conn.execute("UPDATE ogc_drafts SET edited_text = ?2 WHERE id = ?1", params![draft_id, text])?;
        }
        (Shown::Posted { .. }, _) => ogc::mark_published(conn, profile_id, draft_id, None)?,
        (Shown::NotConfirmed, _) => ogc::mark_failed(conn, profile_id, draft_id, NOT_CONFIRMED, true)?,
        (Shown::DidntPost(why), _) => ogc::mark_failed(conn, profile_id, draft_id, why, false)?,
    }
    Ok(shown)
}

fn shown(standing: &Standing, problem: Option<&str>) -> Shown {
    match (standing, problem) {
        (Standing::OnX { .. }, _) => Shown::Posted { post_id: standing.post_id() },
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

pub fn recover_interrupted(conn: &Connection) -> AppResult<usize> {
    let engagements = ids(conn, "SELECT id, profile_id FROM reply_drafts WHERE status IN ('queued_for_publish', 'publishing')")?;
    let own_posts = ids(conn, "SELECT id, profile_id FROM ogc_drafts WHERE status = 'publishing'")?;
    close_all(conn, &engagements, &own_posts)?;
    settle_known(conn)?;
    Ok(engagements.len() + own_posts.len() + crate::auto_dm::drafts::recover_interrupted(conn)?)
}

pub fn settle_known(conn: &Connection) -> AppResult<()> {
    let engagements = ids(
        conn,
        "SELECT id, profile_id FROM reply_drafts WHERE status = 'failed' AND id IN (SELECT draft_id FROM publish_attempts WHERE outcome = 'on_x')",
    )?;
    let own_posts = ids(
        conn,
        "SELECT id, profile_id FROM ogc_drafts WHERE status IN ('draft', 'failed', 'unconfirmed') AND id IN (SELECT draft_id FROM publish_attempts WHERE outcome = 'on_x')",
    )?;
    close_all(conn, &engagements, &own_posts)
}

fn close_all(conn: &Connection, engagements: &[(String, String)], own_posts: &[(String, String)]) -> AppResult<()> {
    for (draft_id, _) in engagements {
        close_engagement(conn, draft_id, Some(CLOSED_BEFORE_POST))?;
    }
    for (draft_id, profile_id) in own_posts {
        close_own_post(conn, profile_id, draft_id, Some(CLOSED_BEFORE_POST))?;
    }
    Ok(())
}

fn ids(conn: &Connection, sql: &str) -> AppResult<Vec<(String, String)>> {
    let mut stmt = conn.prepare(sql)?;
    let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}
