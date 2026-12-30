use super::empty::EmptyReason;
use crate::error::AppResult;
use rusqlite::{params, Connection};
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct SessionView {
    pub id: String,
    pub started_at: String,
    pub ended_at: Option<String>,
    pub ended_reason: Option<String>,
    pub max_duration_sec: i64,
    pub max_posts: i64,
    pub stop_after_queued: Option<i64>,
    pub threshold: f64,
    pub posts_scanned: i64,
    pub posts_queued: i64,
    pub summary: Option<serde_json::Value>,
    pub why: Option<EmptyReason>,
}

fn why_empty(queued: i64, reason: Option<&str>, summary: Option<&serde_json::Value>) -> Option<EmptyReason> {
    if queued > 0 {
        return None;
    }
    let stored = summary.and_then(|s| serde_json::from_value(s["why"].clone()).ok());
    stored.or_else(|| (reason == Some("interrupted")).then(EmptyReason::interrupted))
}

pub fn recent_sessions(conn: &Connection, profile_id: &str, limit: i64) -> AppResult<Vec<SessionView>> {
    let mut st = conn.prepare(
        "SELECT id, started_at, ended_at, ended_reason, max_duration_sec, max_posts, stop_after_queued, threshold, posts_scanned, posts_queued, summary_json
         FROM scout_sessions WHERE profile_id = ?1 ORDER BY started_at DESC, rowid DESC LIMIT ?2",
    )?;
    let rows = st.query_map(params![profile_id, limit], |r| {
        let summary: Option<serde_json::Value> = r.get::<_, Option<String>>(10)?.and_then(|s| serde_json::from_str(&s).ok());
        let ended_reason: Option<String> = r.get(3)?;
        let posts_queued = r.get(9)?;
        Ok(SessionView {
            id: r.get(0)?,
            started_at: r.get(1)?,
            ended_at: r.get(2)?,
            max_duration_sec: r.get(4)?,
            max_posts: r.get(5)?,
            stop_after_queued: r.get(6)?,
            threshold: r.get(7)?,
            posts_scanned: r.get(8)?,
            posts_queued,
            why: why_empty(posts_queued, ended_reason.as_deref(), summary.as_ref()),
            ended_reason,
            summary,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}
