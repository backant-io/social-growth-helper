use super::links::post_url;
use crate::creator::drafts::extract_status_id_from_url;
use crate::error::{AppError, AppResult};
use crate::learning::outcomes::parse_ts;
use crate::util::{fold_text, format_unix, new_id, now_epoch_secs};
use icu_normalizer::ComposingNormalizer;
use rusqlite::{params, Connection};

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
    NotOnX,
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
        "INSERT INTO publish_attempts (id, profile_id, draft_id, kind, target_handle, target_post_id, body, account, clicked_at, outcome) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 'on_x')",
        params![attempt.id, profile_id, s.draft_id, s.kind.as_str(), s.target_handle, s.target_post_id, s.text, account, format_unix(attempt.clicked_at)],
    );
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    written?;
    Ok(attempt)
}

pub fn refusal(conn: &Connection, profile_id: &str, draft_id: &str, text: &str) -> AppResult<Option<String>> {
    if let Standing::OnX(_) = standing(conn, draft_id)? {
        return Ok(Some("This draft is already on X.".into()));
    }
    let recent = now_epoch_secs() - REPEAT_WINDOW_SECS;
    let posted = on_x(conn, profile_id)?.into_iter().find(|a| a.text_known && a.clicked_at >= recent && same_text(&a.submission.text, text));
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

const COLS: &str = "id, draft_id, kind, target_handle, target_post_id, body, account, clicked_at, url, text_known";

fn on_x(conn: &Connection, profile_id: &str) -> AppResult<Vec<Attempt>> {
    let mut stmt = conn.prepare(&format!("SELECT {COLS} FROM publish_attempts WHERE profile_id = ?1 AND outcome = 'on_x' ORDER BY clicked_at"))?;
    let rows = stmt.query([profile_id])?;
    read(rows)
}

fn read(mut rows: rusqlite::Rows<'_>) -> AppResult<Vec<Attempt>> {
    let mut found = vec![];
    while let Some(r) = rows.next()? {
        let (id, kind, clicked_at): (String, String, String) = (r.get(0)?, r.get(2)?, r.get(7)?);
        let clicked_at = parse_ts(&clicked_at).ok_or_else(|| AppError::Other(format!("publish attempt {id} has no valid time: {clicked_at}")))?;
        let submission = Submission { draft_id: r.get(1)?, kind: TextKind::parse(&kind)?, target_handle: r.get(3)?, target_post_id: r.get(4)?, text: r.get(5)? };
        found.push(Attempt { id, submission, account: r.get(6)?, text_known: r.get(9)?, clicked_at, url: r.get(8)? });
    }
    Ok(found)
}

pub fn on_x_without_link(conn: &Connection, profile_id: &str) -> AppResult<Vec<Attempt>> {
    let since = now_epoch_secs() - LINK_SEARCH_SECS;
    Ok(on_x(conn, profile_id)?.into_iter().filter(|a| a.url.is_none() && a.text_known && a.account.is_some() && a.clicked_at >= since).collect())
}

pub fn known_post_ids(conn: &Connection, profile_id: &str) -> AppResult<Vec<String>> {
    Ok(on_x(conn, profile_id)?.iter().filter_map(Attempt::post_id).collect())
}

pub fn standing(conn: &Connection, draft_id: &str) -> AppResult<Standing> {
    let mut stmt = conn.prepare(&format!("SELECT {COLS} FROM publish_attempts WHERE draft_id = ?1 AND outcome = 'on_x' ORDER BY clicked_at"))?;
    let rows = stmt.query([draft_id])?;
    Ok(read(rows)?.into_iter().next().map_or(Standing::NotOnX, Standing::OnX))
}

pub fn set_url(conn: &Connection, attempt_id: &str, url: &str) -> AppResult<()> {
    conn.execute("UPDATE publish_attempts SET url = ?2 WHERE id = ?1", [attempt_id, url])?;
    Ok(())
}

pub fn mark_no_click(conn: &Connection, attempt_id: &str) -> AppResult<()> {
    conn.execute("UPDATE publish_attempts SET outcome = 'no_click' WHERE id = ?1", [attempt_id])?;
    Ok(())
}

pub fn add_from_import(conn: &Connection) -> AppResult<i64> {
    let added = conn.execute(
        "INSERT INTO main.publish_attempts (id, profile_id, draft_id, kind, target_handle, target_post_id, body, text_known, account, clicked_at, outcome, url)
         SELECT id, profile_id, draft_id, kind, target_handle, target_post_id, body, text_known, account, clicked_at, outcome, url FROM imp.publish_attempts WHERE true
         ON CONFLICT (id) DO NOTHING",
        [],
    )?;
    Ok(added as i64)
}

pub fn drafts_on_x(conn: &Connection, profile_id: &str) -> AppResult<Vec<String>> {
    let mut stmt = conn.prepare("SELECT DISTINCT draft_id FROM publish_attempts WHERE profile_id = ?1 AND outcome = 'on_x'")?;
    let ids = stmt.query_map([profile_id], |r| r.get(0))?;
    Ok(ids.collect::<Result<_, _>>()?)
}
