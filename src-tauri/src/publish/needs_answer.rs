use crate::drafts::attempts::{unknown_result, UnknownResult};
use crate::drafts::links::post_url;
use crate::error::{AppError, AppResult};
use rusqlite::Connection;
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct NeedsAnswer {
    pub draft_id: String,
    pub kind: String,
    pub handle: Option<String>,
    pub post_url: Option<String>,
    pub text: String,
    pub media_paths: Vec<String>,
    pub status: String,
    pub reason: Option<String>,
    pub unknown_result: Option<UnknownResult>,
}

pub fn list(conn: &Connection, profile_id: &str) -> AppResult<Vec<NeedsAnswer>> {
    let mut stmt = conn.prepare(
        "SELECT d.id, d.draft_kind, o.author_handle, o.platform_post_id, d.edited_text, d.status, d.error_message, d.created_at, NULL
         FROM reply_drafts d JOIN observed_posts o ON o.id = d.observed_post_id
         WHERE d.profile_id = ?1 AND d.draft_kind IN ('reply', 'quote') AND d.status IN ('failed', 'unconfirmed')
         UNION ALL
         SELECT id, 'post', NULL, NULL, edited_text, status, error_message, created_at, media_paths_json
         FROM ogc_drafts WHERE profile_id = ?1 AND status IN ('failed', 'unconfirmed')
         ORDER BY 8 DESC",
    )?;
    let mut rows = stmt.query([profile_id])?;
    let mut items = vec![];
    while let Some(r) = rows.next()? {
        let (handle, post_id): (Option<String>, Option<String>) = (r.get(2)?, r.get(3)?);
        let media: Option<String> = r.get(8)?;
        let mut item = NeedsAnswer {
            draft_id: r.get(0)?,
            kind: r.get(1)?,
            post_url: handle.as_deref().zip(post_id.as_deref()).map(|(h, id)| post_url(h, id)),
            handle,
            text: r.get(4)?,
            media_paths: media.map(|raw| serde_json::from_str(&raw)).transpose().map_err(|e| AppError::Other(format!("the media of a draft cannot be read: {e}")))?.unwrap_or_default(),
            status: r.get(5)?,
            reason: r.get(6)?,
            unknown_result: None,
        };
        item.unknown_result = unknown_result(conn, profile_id, &item.draft_id, &item.status, &item.text)?;
        items.push(item);
    }
    Ok(items)
}
