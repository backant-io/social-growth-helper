use super::detect::{PostMetrics, ViralThresholds};
use super::pipeline::{self, BatchSummary, PostInput, PostSource};
use super::repo;
use super::scan::ScannedPost;
use crate::error::{AppError, AppResult};
use crate::formats::llm::StructuredLlm;
use crate::scout::model::MediaItem;
use rusqlite::{params, Connection};
use serde::Serialize;
use std::sync::Mutex;

const HARVEST_LIMIT: i64 = 200;
pub const MAX_PENDING_PER_RUN: usize = 10;
pub const MAX_NICHE_SEARCHES: usize = 1;

#[derive(Debug, Clone, Default, Serialize)]
pub struct FindSummary {
    pub harvested: usize,
    pub searched: Vec<String>,
    pub posts_read: usize,
    pub new_candidates: usize,
    pub created: usize,
    pub merged: usize,
    pub pending: usize,
    pub stopped_reason: Option<String>,
    pub message: String,
}

fn parse_metrics(raw: &str) -> Option<PostMetrics> {
    let mut m: PostMetrics = serde_json::from_str(raw).ok()?;
    if m.views == Some(0) {
        m.views = None;
    }
    Some(m)
}

fn parse_media(raw: &str) -> Option<Vec<MediaItem>> {
    serde_json::from_str(raw).ok()
}

pub fn consider_scanned(conn: &Connection, profile_id: &str, posts: &[ScannedPost], source: PostSource, thresholds: &ViralThresholds) -> AppResult<usize> {
    let mut added = 0;
    for p in posts {
        if p.text.trim().is_empty() || p.id.trim().is_empty() {
            continue;
        }
        let input = PostInput {
            platform_post_id: p.id.clone(),
            author_handle: p.handle.clone(),
            author_followers: None,
            text: p.text.clone(),
            metrics: p.metrics.clone(),
            posted_at: p.posted_at.clone(),
            author_name: p.author_name.clone(),
            avatar_url: p.avatar_url.clone(),
            media: p.media.clone(),
        };
        added += consider_input(conn, profile_id, &input, source, thresholds)?;
    }
    Ok(added)
}

fn consider_input(conn: &Connection, profile_id: &str, input: &PostInput, source: PostSource, thresholds: &ViralThresholds) -> AppResult<usize> {
    Ok(pipeline::consider_post(conn, profile_id, input, source, thresholds, false)?.candidate.is_some() as usize)
}

pub fn harvest_captured(conn: &Connection, profile_id: &str) -> AppResult<usize> {
    let thresholds = repo::get_thresholds(conn)?;
    let mut added = 0;
    added += harvest_observed(conn, profile_id, &thresholds)?;
    added += harvest_library(conn, profile_id, &thresholds)?;
    Ok(added)
}

fn harvest_observed(conn: &Connection, profile_id: &str, thresholds: &ViralThresholds) -> AppResult<usize> {
    let mut st = conn.prepare(
        "SELECT platform_post_id, author_handle, author_display_name, author_followers, text, posted_at,
                metrics_at_capture_json, media_json, author_avatar_url
         FROM observed_posts WHERE profile_id = ?1 ORDER BY first_seen_at DESC LIMIT ?2",
    )?;
    let rows = st.query_map(params![profile_id, HARVEST_LIMIT], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, Option<String>>(2)?.unwrap_or_default(),
            r.get::<_, Option<i64>>(3)?.and_then(|f| u64::try_from(f).ok()),
            r.get::<_, String>(4)?,
            r.get::<_, Option<String>>(5)?,
            r.get::<_, String>(6)?,
            r.get::<_, Option<String>>(7)?.unwrap_or_else(|| "[]".into()),
            r.get::<_, Option<String>>(8)?,
        ))
    })?;
    let mut added = 0;
    for row in rows {
        let (id, handle, name, followers, text, posted_at, metrics, media, avatar) = row?;
        if text.trim().is_empty() {
            continue;
        }
        let Some(metrics) = parse_metrics(&metrics) else { continue };
        let Some(media) = parse_media(&media) else { continue };
        let input = PostInput {
            platform_post_id: id,
            author_handle: handle,
            author_followers: followers,
            text,
            metrics,
            posted_at,
            author_name: name,
            avatar_url: avatar,
            media,
        };
        added += consider_input(conn, profile_id, &input, PostSource::Scout, thresholds)?;
    }
    Ok(added)
}

fn harvest_library(conn: &Connection, profile_id: &str, thresholds: &ViralThresholds) -> AppResult<usize> {
    let items = crate::growth::library::list(conn, profile_id, None)?;
    let mut added = 0;
    for item in items {
        let input = PostInput {
            platform_post_id: item.post_id,
            author_handle: item.handle,
            author_followers: None,
            text: item.text,
            metrics: item.metrics,
            posted_at: item.posted_at,
            author_name: item.author_name,
            avatar_url: item.avatar_url,
            media: vec![],
        };
        added += consider_input(conn, profile_id, &input, PostSource::Manual, thresholds)?;
    }
    Ok(added)
}

pub fn niche_queries(conn: &Connection, profile_id: &str) -> AppResult<Vec<String>> {
    Ok(crate::storage::repo::get_preferences(conn, profile_id)?
        .map(|p| {
            p.niche_topics
                .into_iter()
                .map(|t| t.trim().to_string())
                .filter(|t| t.chars().count() >= 2)
                .take(MAX_NICHE_SEARCHES)
                .collect()
        })
        .unwrap_or_default())
}

pub async fn prepare_templates(db: &Mutex<Connection>, profile_id: &str, llm: &dyn StructuredLlm) -> AppResult<BatchSummary> {
    pipeline::process_pending(db, profile_id, llm, MAX_PENDING_PER_RUN).await
}

pub fn pending_count(conn: &Connection, profile_id: &str) -> AppResult<usize> {
    Ok(repo::list_candidates(conn, profile_id, "pending", 100)?.len())
}

pub fn finish_message(summary: &FindSummary) -> String {
    if let Some(reason) = &summary.stopped_reason {
        if summary.pending > 0 {
            return format!("{reason} {} viral {} ready to turn into templates.", summary.pending, if summary.pending == 1 { "post is" } else { "posts are" });
        }
        return reason.clone();
    }
    let templates = summary.created + summary.merged;
    if templates > 0 {
        let new = if summary.created == 1 { "1 new template".into() } else { format!("{} new templates", summary.created) };
        let matched = if summary.merged == 0 {
            String::new()
        } else if summary.merged == 1 {
            ", 1 matched one you have".into()
        } else {
            format!(", {} matched ones you have", summary.merged)
        };
        return format!("Prepared {new}{matched}.");
    }
    if summary.pending > 0 {
        return format!("{} viral {} ready to learn from.", summary.pending, if summary.pending == 1 { "post" } else { "posts" });
    }
    if summary.posts_read > 0 || summary.harvested > 0 {
        return "Checked captured posts. Nothing new went viral.".into();
    }
    "No posts to learn from yet. Add a niche, run Scout, or search Library.".into()
}

pub fn apply_batch(summary: &mut FindSummary, batch: BatchSummary, pending: usize) {
    summary.created = batch.created;
    summary.merged = batch.merged;
    summary.stopped_reason = batch.stopped_reason;
    summary.pending = pending;
    summary.message = finish_message(summary);
}

pub async fn harvest_and_prepare(db: &Mutex<Connection>, profile_id: &str, llm: &dyn StructuredLlm) -> AppResult<BatchSummary> {
    {
        let conn = db.lock().map_err(|_| AppError::Other("database lock poisoned".into()))?;
        harvest_captured(&conn, profile_id)?;
    }
    prepare_templates(db, profile_id, llm).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::formats::llm::testing::ScriptedLlm;
    use crate::formats::repo::testing::db;

    fn viral_metrics() -> String {
        r#"{"likes":900,"reposts":90,"replies":40,"bookmarks":120,"views":45000}"#.into()
    }

    fn insert_observed(conn: &Connection, profile_id: &str, id: &str, text: &str, metrics: &str) {
        conn.execute(
            "INSERT INTO observed_posts (id, profile_id, platform_post_id, author_handle, author_followers, text, feed_source, first_seen_at, metrics_at_capture_json)
             VALUES (?1,?2,?1,'alice',2000,?3,'for_you','now',?4)",
            params![id, profile_id, text, metrics],
        )
        .unwrap();
    }

    #[test]
    fn harvest_flags_over_performing_scout_posts_and_skips_ordinary_ones() {
        let (conn, pid, _d) = db();
        insert_observed(&conn, &pid, "1", "Unpopular opinion: hustle culture is wrong. It burns people out.", &viral_metrics());
        insert_observed(&conn, &pid, "2", "Quiet morning notes about the weather and a walk.", r#"{"likes":4,"reposts":0,"replies":0,"bookmarks":0}"#);
        assert_eq!(harvest_captured(&conn, &pid).unwrap(), 1);
        assert_eq!(harvest_captured(&conn, &pid).unwrap(), 0);
        assert_eq!(repo::list_candidates(&conn, &pid, "pending", 10).unwrap().len(), 1);
    }

    #[test]
    fn harvest_flags_saved_library_posts() {
        let (conn, pid, _d) = db();
        crate::growth::library::save(
            &conn,
            &pid,
            crate::growth::library::SaveInput {
                post_id: "77".into(),
                handle: "bob".into(),
                text: "I spent 6 months building in public. Here is what nobody tells you: the audience is not the product.".into(),
                metrics: PostMetrics { likes: 1800, reposts: 210, replies: 95, bookmarks: 420, views: Some(190_000) },
                source_query: "local-first".into(),
                author_name: "Bob".into(),
                avatar_url: None,
                posted_at: None,
            },
        )
        .unwrap();
        assert_eq!(harvest_captured(&conn, &pid).unwrap(), 1);
        let c = &repo::list_candidates(&conn, &pid, "pending", 10).unwrap()[0];
        assert_eq!(c.platform_post_id, "77");
        assert_eq!(c.source, "manual");
    }

    #[test]
    fn searched_posts_become_candidates_when_they_over_perform() {
        let (conn, pid, _d) = db();
        let t = ViralThresholds::default();
        let posts = vec![ScannedPost {
            id: "9".into(),
            handle: "carol".into(),
            text: "Unpopular opinion: shipping daily is wrong. It hides the real work.".into(),
            posted_at: None,
            metrics: PostMetrics { likes: 900, reposts: 80, replies: 30, bookmarks: 140, views: Some(40_000) },
            author_name: "Carol".into(),
            avatar_url: None,
            media: vec![],
        }];
        assert_eq!(consider_scanned(&conn, &pid, &posts, PostSource::Manual, &t).unwrap(), 1);
        assert_eq!(consider_scanned(&conn, &pid, &posts, PostSource::Manual, &t).unwrap(), 0);
    }

    #[tokio::test]
    async fn harvest_then_extract_prepares_a_template() {
        let (conn, pid, _d) = db();
        insert_observed(&conn, &pid, "1", "Unpopular opinion: hustle culture is wrong. It burns people out.", &viral_metrics());
        assert_eq!(harvest_captured(&conn, &pid).unwrap(), 1);
        let db = Mutex::new(conn);
        let llm = ScriptedLlm::with(vec![Ok(
            r#"{"name":"Unpopular truth","archetype":"contrarian_take","hook_formula":"State a belief then say it is wrong","structural_pattern":"One line hook then one line twist","skeleton":"Unpopular opinion: {belief} is wrong. {twist}","slots":[{"key":"belief","label":"Belief","hint":""},{"key":"twist","label":"Twist","hint":""}],"media_hint":"text_only"}"#,
        )]);
        let batch = prepare_templates(&db, &pid, &llm).await.unwrap();
        assert_eq!(batch.created, 1);
        let conn = db.lock().unwrap();
        assert_eq!(repo::list_formats(&conn, &pid, false, repo::FormatSort::Recent).unwrap().len(), 1);
        assert!(repo::list_candidates(&conn, &pid, "pending", 10).unwrap().is_empty());
    }

    #[test]
    fn empty_harvest_asks_for_posts_instead_of_profiles() {
        let msg = finish_message(&FindSummary::default());
        assert!(msg.contains("Scout") || msg.contains("Library"));
        assert!(!msg.to_lowercase().contains("watch a few profiles"));
    }
}
