use super::links::post_url;
use crate::creator::drafts::extract_status_id_from_url;
use crate::error::{AppError, AppResult};
use crate::learning::outcomes::parse_ts;
use crate::util::{format_unix, new_id, now_epoch_secs};
use icu_normalizer::ComposingNormalizer;
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;

const REPEAT_WINDOW_SECS: i64 = 86_400;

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
    pub account: Option<String>,
    pub text_known: bool,
    pub clicked_at: i64,
    pub url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Standing {
    OnX(Attempt),
    Unknown,
    NotOnX,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UnknownResult {
    pub draft_id: String,
    pub what: String,
    pub look_url: String,
    pub text_known: bool,
    pub can_deny: bool,
}

impl Attempt {
    pub fn post_id(&self) -> Option<String> {
        self.url.as_deref().and_then(extract_status_id_from_url)
    }

    fn what(&self) -> String {
        let s = &self.submission;
        let sort = match s.kind {
            TextKind::Reply => format!("your reply to @{}", s.target_handle),
            TextKind::Quote => format!("your quote of a post by @{}", s.target_handle),
            TextKind::Post => "your own post".to_string(),
        };
        let at = format_unix(self.clicked_at);
        format!("{sort} of {} {} UTC", &at[..10], &at[11..16])
    }

    pub(crate) fn look_url(&self) -> String {
        let s = &self.submission;
        match (s.kind, &self.account) {
            (TextKind::Reply, _) => post_url(&s.target_handle, &s.target_post_id),
            (TextKind::Quote | TextKind::Post, Some(account)) => format!("https://x.com/{account}"),
            (TextKind::Quote, None) => format!("{}/quotes", post_url(&s.target_handle, &s.target_post_id)),
            (TextKind::Post, None) => "https://x.com/home".to_string(),
        }
    }
}

pub fn nfc(text: &str) -> String {
    ComposingNormalizer::new_nfc().normalize(text).into_owned()
}

fn same_text(a: &str, b: &str) -> bool {
    nfc(a.trim()) == nfc(b.trim())
}

pub fn record_click(conn: &Connection, profile_id: &str, submission: &Submission, account: Option<&str>) -> AppResult<Attempt> {
    if let Some(why) = refusal(conn, profile_id, &submission.draft_id, &submission.text)? {
        return Err(AppError::Validation(why));
    }
    let attempt = Attempt { id: new_id(), submission: submission.clone(), account: account.map(str::to_string), text_known: true, clicked_at: now_epoch_secs(), url: None };
    conn.pragma_update(None, "synchronous", "FULL")?;
    let s = submission;
    let written = conn.execute(
        "INSERT INTO publish_attempts (id, profile_id, draft_id, kind, target_handle, target_post_id, body, account, clicked_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![attempt.id, profile_id, s.draft_id, s.kind.as_str(), s.target_handle, s.target_post_id, s.text, account, format_unix(attempt.clicked_at)],
    );
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    written?;
    Ok(attempt)
}

pub fn refusal(conn: &Connection, profile_id: &str, draft_id: &str, text: &str) -> AppResult<Option<String>> {
    match standing(conn, draft_id)? {
        Standing::OnX(_) => return Ok(Some("This draft is already on X.".into())),
        Standing::Unknown => return Ok(Some("Not confirmed yet. Say first if it is on X.".into())),
        Standing::NotOnX => {}
    }
    if let Some(open) = with_outcome(conn, profile_id, "unknown")?.iter().find(|a| same_text(&a.submission.text, text)) {
        return Ok(Some(format!("The same text in {} is not confirmed yet. Say first if it is on X.", open.what())));
    }
    let recent = now_epoch_secs() - REPEAT_WINDOW_SECS;
    let posted = with_outcome(conn, profile_id, "on_x")?.into_iter().find(|a| a.text_known && a.clicked_at >= recent && same_text(&a.submission.text, text));
    Ok(posted.map(|a| format!("You already posted exactly this text less than 24 hours ago: {}.", a.what())))
}

pub fn unknown_result(conn: &Connection, profile_id: &str, draft_id: &str, status: &str, text: &str) -> AppResult<Option<UnknownResult>> {
    let own = status == "unconfirmed";
    let open = match status {
        "unconfirmed" => of_draft(conn, draft_id)?.into_iter().find(|(outcome, _)| outcome == "unknown").map(|(_, a)| a),
        "variant" | "draft" | "failed" => with_outcome(conn, profile_id, "unknown")?.into_iter().find(|a| same_text(&a.submission.text, text)),
        _ => None,
    };
    let Some(a) = open else { return Ok(None) };
    let can_deny = a.text_known || (!own && !is_unconfirmed(conn, &a.submission.draft_id)?);
    Ok(Some(UnknownResult { what: a.what(), look_url: a.look_url(), text_known: a.text_known, can_deny, draft_id: a.submission.draft_id }))
}

fn is_unconfirmed(conn: &Connection, draft_id: &str) -> AppResult<bool> {
    Ok(conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM reply_drafts WHERE id = ?1 AND status = 'unconfirmed') OR EXISTS (SELECT 1 FROM ogc_drafts WHERE id = ?1 AND status = 'unconfirmed')",
        [draft_id],
        |r| r.get(0),
    )?)
}

const COLS: &str = "outcome, id, draft_id, kind, target_handle, target_post_id, body, account, clicked_at, url, text_known";

fn with_outcome(conn: &Connection, profile_id: &str, outcome: &str) -> AppResult<Vec<Attempt>> {
    let mut stmt = conn.prepare(&format!("SELECT {COLS} FROM publish_attempts WHERE profile_id = ?1 AND outcome = ?2 ORDER BY clicked_at"))?;
    let rows = read(stmt.query(params![profile_id, outcome])?)?;
    Ok(rows.into_iter().map(|(_, a)| a).collect())
}

fn of_draft(conn: &Connection, draft_id: &str) -> AppResult<Vec<(String, Attempt)>> {
    let mut stmt = conn.prepare(&format!("SELECT {COLS} FROM publish_attempts WHERE draft_id = ?1 ORDER BY clicked_at"))?;
    let rows = stmt.query([draft_id])?;
    read(rows)
}

fn read(mut rows: rusqlite::Rows<'_>) -> AppResult<Vec<(String, Attempt)>> {
    let mut found = vec![];
    while let Some(r) = rows.next()? {
        let (id, kind, clicked_at): (String, String, String) = (r.get(1)?, r.get(3)?, r.get(8)?);
        let clicked_at = parse_ts(&clicked_at).ok_or_else(|| AppError::Other(format!("publish attempt {id} has no valid time: {clicked_at}")))?;
        let submission = Submission { draft_id: r.get(2)?, kind: TextKind::parse(&kind)?, target_handle: r.get(4)?, target_post_id: r.get(5)?, text: r.get(6)? };
        found.push((r.get(0)?, Attempt { id, submission, account: r.get(7)?, text_known: r.get(10)?, clicked_at, url: r.get(9)? }));
    }
    Ok(found)
}

pub fn unknown_open(conn: &Connection, profile_id: &str) -> AppResult<Vec<Attempt>> {
    let mut open = vec![];
    for attempt in with_outcome(conn, profile_id, "unknown")? {
        if !attempt.text_known {
            continue;
        }
        let status: Option<String> = conn
            .query_row(
                "SELECT status FROM reply_drafts WHERE id = ?1 UNION ALL SELECT status FROM ogc_drafts WHERE id = ?1",
                [&attempt.submission.draft_id],
                |r| r.get(0),
            )
            .optional()?;
        if status.as_deref() == Some("unconfirmed") {
            open.push(attempt);
        }
    }
    Ok(open)
}

pub fn standing(conn: &Connection, draft_id: &str) -> AppResult<Standing> {
    let attempts = of_draft(conn, draft_id)?;
    if let Some((_, seen)) = attempts.iter().find(|(outcome, _)| outcome == "on_x") {
        return Ok(Standing::OnX(seen.clone()));
    }
    Ok(if attempts.iter().any(|(outcome, _)| outcome == "unknown") { Standing::Unknown } else { Standing::NotOnX })
}

pub fn mark_on_x(conn: &Connection, attempt_id: &str, url: Option<&str>) -> AppResult<()> {
    conn.execute("UPDATE publish_attempts SET outcome = 'on_x', url = ?2 WHERE id = ?1", params![attempt_id, url])?;
    Ok(())
}

pub fn mark_no_click(conn: &Connection, attempt_id: &str) -> AppResult<()> {
    conn.execute("UPDATE publish_attempts SET outcome = 'no_click' WHERE id = ?1 AND outcome = 'unknown'", [attempt_id])?;
    Ok(())
}

pub fn owner_says_on_x(conn: &Connection, draft_id: &str, url: Option<&str>) -> AppResult<()> {
    let open = of_draft(conn, draft_id)?.into_iter().find(|(outcome, _)| outcome == "unknown");
    let (_, attempt) = open.ok_or_else(already_known)?;
    if url.is_some() && url.and_then(extract_status_id_from_url).as_deref() == Some(attempt.submission.target_post_id.as_str()) {
        return Err(AppError::Validation("This is the link of the original post. Use the link of your own post.".into()));
    }
    mark_on_x(conn, &attempt.id, url)
}

pub fn owner_says_not_on_x(conn: &Connection, draft_id: &str) -> AppResult<()> {
    let old = of_draft(conn, draft_id)?.iter().any(|(outcome, a)| outcome == "unknown" && !a.text_known);
    if old && is_unconfirmed(conn, draft_id)? {
        return Err(AppError::Validation("The text on X can be different from this text. Discard this draft and write a new one.".into()));
    }
    let changed = conn.execute("UPDATE publish_attempts SET outcome = 'not_on_x' WHERE draft_id = ?1 AND outcome = 'unknown'", [draft_id])?;
    if changed == 0 {
        return Err(already_known());
    }
    Ok(())
}

fn already_known() -> AppError {
    AppError::Validation("The result of this post is already known.".into())
}
