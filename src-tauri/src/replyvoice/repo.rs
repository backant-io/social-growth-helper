use crate::error::{AppError, AppResult};
use crate::util::{new_id, now_rfc3339};
use rusqlite::{params, Connection};
use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ReplyFormat {
    pub id: String,
    pub name: String,
    pub pattern: String,
    pub when_to_use: String,
    pub why_it_works: String,
    pub source_replies: u32,
    pub avg_likes: f64,
    pub enabled: bool,
    pub created_at: String,
    /// Published replies drafted with this format.
    pub uses: u32,
    /// Of those, replies with mature stats.
    pub measured: u32,
    /// Of the measured ones, replies that did at least as well as the user's usual reply.
    pub hits: u32,
    pub retired: bool,
}

impl ReplyFormat {
    /// Share of measured replies that hit, once enough are measured to say anything.
    pub fn hit_rate(&self) -> Option<f64> {
        (self.measured as usize >= MIN_MEASURED).then_some(self.hits as f64 / self.measured as f64)
    }

    /// Several measured replies and not one hit: worth a quiet "consider retiring".
    pub fn suggest_retire(&self) -> bool {
        !self.retired && self.measured as usize >= RETIRE_HINT_AT && self.hits == 0
    }
}

/// Measured replies a format needs before its hit rate is shown or used for ranking.
pub const MIN_MEASURED: usize = 3;
/// Measured replies with no hit before a format is flagged as worth retiring.
pub const RETIRE_HINT_AT: usize = 5;

fn map(r: &rusqlite::Row<'_>) -> rusqlite::Result<ReplyFormat> {
    Ok(ReplyFormat {
        id: r.get(0)?,
        name: r.get(1)?,
        pattern: r.get(2)?,
        when_to_use: r.get(3)?,
        why_it_works: r.get(4)?,
        source_replies: r.get(5)?,
        avg_likes: r.get(6)?,
        enabled: r.get::<_, i64>(7)? != 0,
        created_at: r.get(8)?,
        uses: r.get(9)?,
        measured: r.get(10)?,
        hits: r.get(11)?,
        retired: r.get::<_, Option<String>>(12)?.is_some(),
    })
}

const COLS: &str = "id, name, pattern, when_to_use, why_it_works, source_replies, avg_likes, enabled, created_at, uses, measured, hits, retired_at";

/// Proven formats first, untested ones next (treated as a coin flip), proven misses last.
fn order() -> String {
    format!("(CASE WHEN measured >= {MIN_MEASURED} THEN CAST(hits AS REAL) / measured ELSE 0.5 END) DESC, avg_likes DESC, created_at DESC")
}

pub fn list(conn: &Connection, profile_id: &str) -> AppResult<Vec<ReplyFormat>> {
    let mut st = conn.prepare(&format!("SELECT {COLS} FROM reply_formats WHERE profile_id=?1 ORDER BY enabled DESC, {}", order()))?;
    let rows = st.query_map([profile_id], map)?.collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

pub fn list_enabled(conn: &Connection, profile_id: &str, limit: usize) -> AppResult<Vec<ReplyFormat>> {
    let mut st = conn.prepare(&format!("SELECT {COLS} FROM reply_formats WHERE profile_id=?1 AND enabled=1 AND retired_at IS NULL ORDER BY {} LIMIT ?2", order()))?;
    let rows = st.query_map(params![profile_id, limit as i64], map)?.collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

fn key(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

/// Adds a format unless one with the same name or pattern is already stored. Returns it when added.
pub fn insert_if_new(conn: &Connection, profile_id: &str, f: &NewFormat) -> AppResult<Option<ReplyFormat>> {
    let existing = list(conn, profile_id)?;
    if existing.iter().any(|e| key(&e.name) == key(&f.name) || key(&e.pattern) == key(&f.pattern)) {
        return Ok(None);
    }
    let id = new_id();
    let now = now_rfc3339();
    conn.execute(
        "INSERT INTO reply_formats (id, profile_id, name, pattern, when_to_use, why_it_works, source_replies, avg_likes, enabled, created_at)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,1,?9)",
        params![id, profile_id, f.name, f.pattern, f.when_to_use, f.why_it_works, f.source_replies, f.avg_likes, now],
    )?;
    Ok(Some(ReplyFormat {
        id,
        name: f.name.clone(),
        pattern: f.pattern.clone(),
        when_to_use: f.when_to_use.clone(),
        why_it_works: f.why_it_works.clone(),
        source_replies: f.source_replies,
        avg_likes: f.avg_likes,
        enabled: true,
        created_at: now,
        uses: 0,
        measured: 0,
        hits: 0,
        retired: false,
    }))
}

pub struct NewFormat {
    pub name: String,
    pub pattern: String,
    pub when_to_use: String,
    pub why_it_works: String,
    pub source_replies: u32,
    pub avg_likes: f64,
}

/// Turning a format back on also un-retires it.
pub fn set_enabled(conn: &Connection, profile_id: &str, id: &str, enabled: bool) -> AppResult<()> {
    let n = conn.execute(
        "UPDATE reply_formats SET enabled=?3, retired_at=CASE WHEN ?3 = 1 THEN NULL ELSE retired_at END WHERE id=?2 AND profile_id=?1",
        params![profile_id, id, enabled as i64],
    )?;
    if n == 0 {
        return Err(AppError::Validation("that format no longer exists".into()));
    }
    Ok(())
}

/// Retires a format (no longer drafted with, never re-suggested by Research) or restores it.
pub fn set_retired(conn: &Connection, profile_id: &str, id: &str, retired: bool) -> AppResult<()> {
    let n = if retired {
        conn.execute("UPDATE reply_formats SET enabled=0, retired_at=?3 WHERE id=?2 AND profile_id=?1", params![profile_id, id, now_rfc3339()])?
    } else {
        conn.execute("UPDATE reply_formats SET enabled=1, retired_at=NULL WHERE id=?2 AND profile_id=?1", params![profile_id, id])?
    };
    if n == 0 {
        return Err(AppError::Validation("that reply structure no longer exists".into()));
    }
    Ok(())
}

/// The stored format a model-reported name refers to, matched loosely on the name.
pub fn id_by_name(conn: &Connection, profile_id: &str, name: &str) -> AppResult<Option<String>> {
    let want = key(name);
    if want.is_empty() {
        return Ok(None);
    }
    Ok(list(conn, profile_id)?.into_iter().find(|f| key(&f.name) == want).map(|f| f.id))
}

/// Recounts uses, measured replies and hits per format from published replies and their stats. A hit is a
/// mature reply at or above the user's usual (normalized score 1.0 or more, see `learning::outcomes`).
pub fn recompute_hits(conn: &Connection, profile_id: &str) -> AppResult<()> {
    let (items, _) = crate::learning::outcomes::load(conn, profile_id)?;
    let mut st = conn.prepare("SELECT id, reply_format_id FROM reply_drafts WHERE profile_id=?1 AND status='published' AND reply_format_id IS NOT NULL")?;
    let used: std::collections::HashMap<String, String> = st.query_map([profile_id], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
    let mut counts: std::collections::HashMap<&str, (u32, u32, u32)> = std::collections::HashMap::new();
    for item in &items {
        let Some(format_id) = used.get(&item.draft_id) else { continue };
        let c = counts.entry(format_id.as_str()).or_default();
        c.0 += 1;
        if let Some(n) = item.normalized {
            c.1 += 1;
            if n >= 1.0 {
                c.2 += 1;
            }
        }
    }
    for f in list(conn, profile_id)? {
        let (uses, measured, hits) = counts.get(f.id.as_str()).copied().unwrap_or_default();
        conn.execute("UPDATE reply_formats SET uses=?3, measured=?4, hits=?5 WHERE id=?2 AND profile_id=?1", params![profile_id, f.id, uses, measured, hits])?;
    }
    Ok(())
}

pub fn delete(conn: &Connection, profile_id: &str, id: &str) -> AppResult<()> {
    conn.execute("DELETE FROM reply_formats WHERE id=?2 AND profile_id=?1", params![profile_id, id])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nf(name: &str, pattern: &str, likes: f64) -> NewFormat {
        NewFormat { name: name.into(), pattern: pattern.into(), when_to_use: "w".into(), why_it_works: "y".into(), source_replies: 3, avg_likes: likes }
    }

    #[test]
    fn stores_dedupes_toggles_and_orders_by_performance() {
        let conn = crate::storage::open_in_memory().unwrap();
        let profile = crate::storage::repo::ensure_default_profile(&conn, "/tmp/p").unwrap();
        assert!(insert_if_new(&conn, &profile, &nf("Counter then proof", "Disagree with [claim], then [example]", 10.0)).unwrap().is_some());
        assert!(insert_if_new(&conn, &profile, &nf("counter  THEN proof", "other", 1.0)).unwrap().is_none(), "same name");
        assert!(insert_if_new(&conn, &profile, &nf("Other", "disagree with [claim],  then [example]", 1.0)).unwrap().is_none(), "same pattern");
        let b = insert_if_new(&conn, &profile, &nf("Question pivot", "Ask [the obvious next question]", 25.0)).unwrap().unwrap();
        assert_eq!(list_enabled(&conn, &profile, 5).unwrap()[0].name, "Question pivot");
        set_enabled(&conn, &profile, &b.id, false).unwrap();
        let enabled = list_enabled(&conn, &profile, 5).unwrap();
        assert_eq!(enabled.len(), 1);
        assert_eq!(list(&conn, &profile).unwrap().len(), 2);
        delete(&conn, &profile, &b.id).unwrap();
        assert_eq!(list(&conn, &profile).unwrap().len(), 1);
        assert!(set_enabled(&conn, &profile, "nope", true).is_err());
    }

    fn published_reply(conn: &Connection, profile: &str, n: usize, format_id: Option<&str>, impressions: i64) {
        let obs = format!("o{n}");
        conn.execute(
            "INSERT INTO observed_posts (id, profile_id, platform_post_id, author_handle, text, feed_source, first_seen_at, metrics_at_capture_json) VALUES (?1,?2,?1,'a','t','for_you','now','{}')",
            params![obs, profile],
        )
        .unwrap();
        let d = format!("d{n}");
        conn.execute(
            "INSERT INTO reply_drafts (id, profile_id, observed_post_id, initial_text, edited_text, model_used, style_guide_version, status, published_at, created_at, reply_format_id)
             VALUES (?1,?2,?3,'x','x','m',1,'published','2026-12-01T10:00:00Z','2026-12-01T10:00:00Z',?4)",
            params![d, profile, obs, format_id],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO analytics_snapshots (id, profile_id, scope, platform_post_id, draft_kind, draft_id, captured_at, age_hours, impressions) VALUES (?1,?2,'post',NULL,'reply',?3,'2026-12-02T12:00:00Z',26,?4)",
            params![format!("s{n}"), profile, d, impressions],
        )
        .unwrap();
    }

    #[test]
    fn hits_are_counted_against_the_usual_reply_and_rank_winners_first() {
        let conn = crate::storage::open_in_memory().unwrap();
        let profile = crate::storage::repo::ensure_default_profile(&conn, "/tmp/p").unwrap();
        let win = insert_if_new(&conn, &profile, &nf("Add the number", "Add [figure]", 0.0)).unwrap().unwrap();
        let miss = insert_if_new(&conn, &profile, &nf("Agree hard", "Agree with [claim]", 50.0)).unwrap().unwrap();
        let fresh = insert_if_new(&conn, &profile, &nf("Fresh", "Ask [question]", 10.0)).unwrap().unwrap();
        assert_eq!(list_enabled(&conn, &profile, 5).unwrap()[0].id, miss.id, "no evidence yet: avg_likes decides");
        // The usual reply is the median of all twelve (320 impressions); a hit is at or above it.
        for (n, (f, imp)) in [(&win, 800), (&win, 700), (&win, 600), (&win, 50), (&miss, 100), (&miss, 110), (&miss, 120), (&miss, 130), (&miss, 140)].iter().enumerate() {
            published_reply(&conn, &profile, n, Some(&f.id), *imp);
        }
        for n in 97..100 {
            published_reply(&conn, &profile, n, None, 500);
        }
        recompute_hits(&conn, &profile).unwrap();
        let by = |id: &str| list(&conn, &profile).unwrap().into_iter().find(|f| f.id == id).unwrap();
        let w = by(&win.id);
        assert_eq!((w.uses, w.measured, w.hits, w.hit_rate()), (4, 4, 3, Some(0.75)));
        let m = by(&miss.id);
        assert_eq!((m.measured, m.hits), (5, 0));
        assert!(m.suggest_retire() && !w.suggest_retire());
        assert_eq!(by(&fresh.id).hit_rate(), None);
        let order: Vec<String> = list_enabled(&conn, &profile, 5).unwrap().into_iter().map(|f| f.id).collect();
        assert_eq!(order, vec![win.id.clone(), fresh.id.clone(), miss.id.clone()], "proven, untested, proven miss");
    }

    #[test]
    fn retired_formats_leave_drafting_until_restored_and_names_resolve_loosely() {
        let conn = crate::storage::open_in_memory().unwrap();
        let profile = crate::storage::repo::ensure_default_profile(&conn, "/tmp/p").unwrap();
        let a = insert_if_new(&conn, &profile, &nf("Counter then proof", "Disagree with [claim]", 1.0)).unwrap().unwrap();
        assert_eq!(id_by_name(&conn, &profile, "  counter THEN proof ").unwrap(), Some(a.id.clone()));
        assert_eq!(id_by_name(&conn, &profile, "").unwrap(), None);
        assert_eq!(id_by_name(&conn, &profile, "something else").unwrap(), None);
        set_retired(&conn, &profile, &a.id, true).unwrap();
        assert!(list_enabled(&conn, &profile, 5).unwrap().is_empty());
        let r = list(&conn, &profile).unwrap().remove(0);
        assert!(r.retired && !r.enabled && !r.suggest_retire());
        assert!(insert_if_new(&conn, &profile, &nf("Counter then proof", "x", 1.0)).unwrap().is_none(), "a retired format is not re-added");
        set_retired(&conn, &profile, &a.id, false).unwrap();
        assert_eq!(list_enabled(&conn, &profile, 5).unwrap().len(), 1);
        set_retired(&conn, &profile, &a.id, true).unwrap();
        set_enabled(&conn, &profile, &a.id, true).unwrap();
        assert!(!list(&conn, &profile).unwrap()[0].retired, "turning it back on un-retires it");
        assert!(set_retired(&conn, &profile, "gone", true).is_err());
    }
}
