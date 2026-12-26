use super::links::post_url;
use crate::creator::drafts::extract_status_id_from_url;
use crate::error::{AppError, AppResult};
use crate::learning::outcomes::parse_ts;
use crate::util::{fold_text, format_unix, new_id, now_epoch_secs};
use icu_normalizer::ComposingNormalizer;
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;

const REPEAT_WINDOW_SECS: i64 = 86_400;
const LINK_SEARCH_SECS: i64 = 7 * 86_400;
pub const LATER_THREAD_PARTS: &str = "SELECT draft_id FROM publish_attempts WHERE kind = 'post' AND target_post_id <> '' AND outcome = 'on_x'";
pub const REPLIES_TAB: &str = "/with_replies";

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

impl Submission {
    pub fn answers_a_post(&self) -> bool {
        match self.kind {
            TextKind::Reply => true,
            TextKind::Quote => false,
            TextKind::Post => !self.target_post_id.is_empty(),
        }
    }

    pub fn target_url(&self) -> String {
        post_url(&self.target_handle, &self.target_post_id)
    }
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

fn described(kind: TextKind, handle: &str, at: Option<i64>) -> String {
    let sort = match kind {
        TextKind::Reply => format!("your reply to @{handle}"),
        TextKind::Quote => format!("your quote of a post by @{handle}"),
        TextKind::Post => "your own post".to_string(),
    };
    let Some(at) = at.map(format_unix) else { return sort };
    format!("{sort} of {} {} UTC", &at[..10], &at[11..16])
}

impl Attempt {
    pub fn post_id(&self) -> Option<String> {
        self.url.as_deref().and_then(extract_status_id_from_url)
    }

    fn what(&self) -> String {
        described(self.submission.kind, &self.submission.target_handle, Some(self.clicked_at))
    }

    pub(crate) fn look_url(&self) -> String {
        let s = &self.submission;
        match (s.kind, &self.account) {
            _ if s.answers_a_post() => s.target_url(),
            (_, Some(account)) => format!("https://x.com/{account}"),
            (TextKind::Quote, None) => format!("{}/quotes", s.target_url()),
            (TextKind::Reply | TextKind::Post, None) => "https://x.com/home".to_string(),
        }
    }
}

impl Attempt {
    pub fn pages_with_the_link(&self) -> Vec<String> {
        let s = &self.submission;
        let own = |tab: &str| self.account.as_ref().map(|account| format!("https://x.com/{account}{tab}"));
        if s.answers_a_post() {
            std::iter::once(s.target_url()).chain(own(REPLIES_TAB)).collect()
        } else {
            own("").into_iter().collect()
        }
    }
}

pub fn nfc(text: &str) -> String {
    ComposingNormalizer::new_nfc().normalize(text).into_owned()
}

pub fn same_text(a: &str, b: &str) -> bool {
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

pub fn posted_earlier(conn: &Connection, profile_id: &str, text: &str) -> AppResult<Option<String>> {
    let mut stmt = conn.prepare(
        "SELECT d.edited_text, d.draft_kind, o.author_handle, d.published_at FROM reply_drafts d JOIN observed_posts o ON o.id = d.observed_post_id
         WHERE d.profile_id = ?1 AND d.status = 'published' AND d.draft_kind IN ('reply', 'quote') AND d.id NOT IN (SELECT draft_id FROM publish_attempts WHERE outcome = 'on_x' AND text_known = 0)
         UNION ALL
         SELECT edited_text, 'post', '', published_at FROM ogc_drafts
         WHERE profile_id = ?1 AND status = 'published' AND id NOT IN (SELECT draft_id FROM publish_attempts WHERE outcome = 'on_x' AND text_known = 0)
         ORDER BY 4 DESC",
    )?;
    let mut rows = stmt.query([profile_id])?;
    while let Some(r) = rows.next()? {
        if fold_text(&r.get::<_, String>(0)?) == fold_text(text) {
            let (kind, handle, at): (String, String, Option<String>) = (r.get(1)?, r.get(2)?, r.get(3)?);
            return Ok(Some(described(TextKind::parse(&kind)?, &handle, at.as_deref().and_then(parse_ts))));
        }
    }
    Ok(None)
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
        if !attempt.text_known || attempt.account.is_none() {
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

pub fn on_x_without_link(conn: &Connection, profile_id: &str) -> AppResult<Vec<Attempt>> {
    let since = now_epoch_secs() - LINK_SEARCH_SECS;
    Ok(with_outcome(conn, profile_id, "on_x")?.into_iter().filter(|a| a.url.is_none() && a.text_known && a.account.is_some() && a.clicked_at >= since).collect())
}

pub fn known_post_ids(conn: &Connection, profile_id: &str) -> AppResult<Vec<String>> {
    Ok(with_outcome(conn, profile_id, "on_x")?.iter().filter_map(Attempt::post_id).collect())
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

pub fn add_from_import(conn: &Connection) -> AppResult<i64> {
    let added = conn.execute(
        "INSERT INTO main.publish_attempts (id, profile_id, draft_id, kind, target_handle, target_post_id, body, text_known, account, clicked_at, outcome, url)
         SELECT id, profile_id, draft_id, kind, target_handle, target_post_id, body, text_known, account, clicked_at, outcome, url FROM imp.publish_attempts WHERE true
         ON CONFLICT (id) DO UPDATE SET outcome = excluded.outcome, url = excluded.url WHERE publish_attempts.outcome = 'unknown'",
        [],
    )?;
    Ok(added as i64)
}

pub fn drafts_on_x_or_unknown(conn: &Connection, profile_id: &str) -> AppResult<Vec<String>> {
    let mut stmt = conn.prepare("SELECT DISTINCT draft_id FROM publish_attempts WHERE profile_id = ?1 AND outcome IN ('on_x', 'unknown')")?;
    let ids = stmt.query_map([profile_id], |r| r.get(0))?;
    Ok(ids.collect::<Result<_, _>>()?)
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
