use super::wording::same_message;
use crate::creator::drafts::extract_status_id_from_url;
use crate::error::{AppError, AppResult};
use crate::learning::outcomes::parse_ts;
use crate::util::{format_unix, new_id, now_epoch_secs};
use rusqlite::{params, Connection, OptionalExtension};

const OTHER_TARGET_WINDOW_SECS: i64 = 86_400;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextKind {
    Reply,
    Quote,
    Post,
}

impl TextKind {
    pub fn as_str(self) -> &'static str {
        match self {
            TextKind::Reply => "reply",
            TextKind::Quote => "quote",
            TextKind::Post => "post",
        }
    }

    fn parse(raw: &str) -> AppResult<Self> {
        match raw {
            "reply" => Ok(TextKind::Reply),
            "quote" => Ok(TextKind::Quote),
            "post" => Ok(TextKind::Post),
            other => Err(AppError::Other(format!("unknown kind of publish attempt: {other}"))),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Submission {
    pub draft_id: String,
    pub kind: TextKind,
    pub target_handle: String,
    pub target_post_id: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attempt {
    pub id: String,
    pub submission: Submission,
    pub clicked_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Standing {
    OnX { url: Option<String>, text: String },
    Unknown,
    NotOnX,
}

impl Standing {
    pub fn post_id(&self) -> Option<String> {
        match self {
            Standing::OnX { url, .. } => url.as_deref().and_then(extract_status_id_from_url),
            Standing::Unknown | Standing::NotOnX => None,
        }
    }
}

pub fn record_click(conn: &Connection, profile_id: &str, submission: &Submission) -> AppResult<Attempt> {
    let attempt = Attempt { id: new_id(), submission: submission.clone(), clicked_at: now_epoch_secs() };
    conn.pragma_update(None, "synchronous", "FULL")?;
    let written = insert(conn, profile_id, &attempt);
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    written?;
    Ok(attempt)
}

fn insert(conn: &Connection, profile_id: &str, a: &Attempt) -> AppResult<()> {
    let s = &a.submission;
    conn.execute(
        "INSERT INTO publish_attempts (id, profile_id, draft_id, kind, target_handle, target_post_id, body, clicked_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![a.id, profile_id, s.draft_id, s.kind.as_str(), s.target_handle, s.target_post_id, s.text, format_unix(a.clicked_at)],
    )?;
    Ok(())
}

pub fn unresolved(conn: &Connection, profile_id: &str, wanted: &Submission) -> AppResult<Vec<Attempt>> {
    let mut open = with_outcome(conn, profile_id, "unknown")?;
    open.retain(|a| a.submission.draft_id == wanted.draft_id || same_message(&a.submission.text, &wanted.text));
    Ok(open)
}

pub fn posted_by_another_draft(conn: &Connection, profile_id: &str, wanted: &Submission) -> AppResult<bool> {
    let recent = now_epoch_secs() - OTHER_TARGET_WINDOW_SECS;
    Ok(with_outcome(conn, profile_id, "on_x")?.iter().any(|a| {
        a.submission.draft_id != wanted.draft_id
            && (a.submission.target_post_id == wanted.target_post_id || a.clicked_at >= recent)
            && same_message(&a.submission.text, &wanted.text)
    }))
}

fn with_outcome(conn: &Connection, profile_id: &str, outcome: &str) -> AppResult<Vec<Attempt>> {
    let mut stmt = conn.prepare(
        "SELECT id, draft_id, kind, target_handle, target_post_id, body, clicked_at FROM publish_attempts
         WHERE profile_id = ?1 AND outcome = ?2 ORDER BY clicked_at",
    )?;
    let mut rows = stmt.query(params![profile_id, outcome])?;
    let mut attempts = vec![];
    while let Some(r) = rows.next()? {
        let (id, kind, clicked_at): (String, String, String) = (r.get(0)?, r.get(2)?, r.get(6)?);
        let clicked_at = parse_ts(&clicked_at).ok_or_else(|| AppError::Other(format!("publish attempt {id} has no valid time: {clicked_at}")))?;
        let submission = Submission { draft_id: r.get(1)?, kind: TextKind::parse(&kind)?, target_handle: r.get(3)?, target_post_id: r.get(4)?, text: r.get(5)? };
        attempts.push(Attempt { id, submission, clicked_at });
    }
    Ok(attempts)
}

pub fn mark_on_x(conn: &Connection, attempt: &Attempt, url: Option<&str>) -> AppResult<()> {
    conn.execute("UPDATE publish_attempts SET outcome = 'on_x', url = ?2 WHERE id = ?1", params![attempt.id, url])?;
    Ok(())
}

pub fn mark_not_on_x(conn: &Connection, attempt: &Attempt) -> AppResult<()> {
    conn.execute("UPDATE publish_attempts SET outcome = 'not_on_x' WHERE id = ?1", [&attempt.id])?;
    Ok(())
}

pub fn standing(conn: &Connection, draft_id: &str) -> AppResult<Standing> {
    let decisive: Option<(String, Option<String>, String)> = conn
        .query_row(
            "SELECT outcome, url, body FROM publish_attempts WHERE draft_id = ?1 AND outcome <> 'not_on_x' ORDER BY outcome = 'on_x' DESC, clicked_at LIMIT 1",
            [draft_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    Ok(match decisive {
        None => Standing::NotOnX,
        Some((outcome, url, text)) if outcome == "on_x" => Standing::OnX { url, text },
        Some(_) => Standing::Unknown,
    })
}
