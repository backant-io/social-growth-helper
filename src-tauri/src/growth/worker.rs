//! Background reads for Growth hacking, on the invisible publish browser. Yields to the kill switch, publishing
//! and Scout. First hour checks hot posts every few minutes (the view checks faster while it is open);
//! Profiles reads at most one account at a time inside its slice of the analytics budget.
//! Library keyword/@handle searches are attended (user click) in PR1 and share the same analytics unit budget;
//! background niche refreshes stay for a later cut.

use super::{first_hour, get_settings, now_unix, profiles};
use crate::phase3::{Phase3, TauriSink};
use crate::control::EventSink;
use crate::formats::llm::StructuredLlm;
use crate::state::AppState;
use rusqlite::Connection;
use std::future::Future;
use std::sync::Mutex;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};

const STARTUP_GRACE_SECS: u64 = 90;
const TICK_MIN_SECS: u64 = 60;
const TICK_JITTER_SECS: u64 = 30;

pub fn spawn(app: &AppHandle) {
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_secs(STARTUP_GRACE_SECS)).await;
        loop {
            tick(&handle).await;
            let jitter = crate::util::new_id().bytes().fold(0u64, |a, b| a.wrapping_mul(31).wrapping_add(b as u64)) % TICK_JITTER_SECS;
            tokio::time::sleep(Duration::from_secs(TICK_MIN_SECS + jitter)).await;
        }
    });
}

/// True while something with priority owns the browser or the user paused everything.
pub fn should_yield(p3: &Phase3) -> bool {
    p3.kill.is_engaged() || p3.publish.pending() > 0 || p3.scout.lock().unwrap().is_some()
}

async fn tick(app: &AppHandle) {
    let state = app.state::<AppState>();
    let p3 = app.state::<Phase3>();
    if should_yield(&p3) {
        return;
    }
    let now = now_unix();
    let (due, settings) = {
        let db = state.db.lock().unwrap();
        (first_hour::due(&db, &state.profile_id, now, false).unwrap_or_default(), get_settings(&db))
    };
    if !due.is_empty() {
        let fresh = check_posts(app, &due).await;
        if fresh > 0 && settings.first_hour_notifications {
            let body = if fresh == 1 { "1 new reply under your post.".to_string() } else { format!("{fresh} new replies under your post.") };
            TauriSink(app.clone()).emit("notify", serde_json::json!({ "kind": "first_hour", "title": "First hour", "body": body }));
        }
    }
    if should_yield(&p3) {
        return;
    }
    if let Err(e) = crate::inbox::commands::read_in_background(app).await {
        log::warn!("the mentions were not read ({e})");
    }
    if should_yield(&p3) {
        return;
    }
    let read = |handle: String| async move {
        let _ = read_and_store(app, &handle, false).await;
    };
    background_work(&state.db, &state.profile_id, state.llm.as_ref(), now, read).await;
}

async fn background_work<R: Future<Output = ()>>(db: &Mutex<Connection>, profile_id: &str, llm: &dyn StructuredLlm, now: i64, read_profile: impl FnOnce(String) -> R) {
    let next = next_profile(&db.lock().unwrap(), profile_id, now);
    if let Some(handle) = next {
        read_profile(handle).await;
    }
    match crate::formats::backlog::prepare_new(db, profile_id, llm, now).await {
        Ok(batch) if batch.created + batch.merged > 0 => log::info!("templates: {} new, {} matched one in the library", batch.created, batch.merged),
        Ok(batch) => {
            if let Some(why) = batch.stopped_reason {
                log::warn!("templates: the next batch is tomorrow ({why})");
            }
        }
        Err(e) => log::error!("templates: the waiting viral posts were not read ({e})"),
    }
}

fn next_profile(conn: &Connection, profile_id: &str, now: i64) -> Option<String> {
    let allowed = get_settings(conn).background_lookups && profiles::background_read_allowed(conn, profile_id, now).unwrap_or(false);
    allowed.then(|| profiles::enrichment_queue(conn, profile_id, now).ok()?.into_iter().next()).flatten()
}

/// Reads replies under each post. Returns how many replies are new. Errors are stored per post, never raised.
pub async fn check_posts(app: &AppHandle, posts: &[first_hour::WatchedPost]) -> usize {
    let state = app.state::<AppState>();
    if crate::commands::ensure_publish_browser_ready(&state).await.is_err() {
        return 0;
    }
    let mut fresh = 0;
    for w in posts {
        let res = first_hour::read_thread(&state.publish_browser, &w.handle, &w.platform_post_id).await;
        let db = state.db.lock().unwrap();
        match res {
            Ok(raw) => {
                fresh += first_hour::store_replies(&db, &state.profile_id, w, &raw).unwrap_or(0);
                let _ = first_hour::mark_checked(&db, &w.id, None);
            }
            Err(e) => {
                let _ = first_hour::mark_checked(&db, &w.id, Some(&e.to_string()));
            }
        }
    }
    let _ = app.emit("growth:first_hour", fresh);
    fresh
}

/// One profile read (2 page loads), recorded in both budgets. `attended` means the user clicked.
pub async fn read_and_store(app: &AppHandle, handle: &str, attended: bool) -> crate::error::AppResult<profiles::Insight> {
    let state = app.state::<AppState>();
    crate::commands::ensure_publish_browser_ready(&state).await?;
    {
        let db = state.db.lock().unwrap();
        profiles::record_read(&db, &state.profile_id, now_unix(), attended)?;
    }
    let _job = state.jobs.register("Reading a profile");
    let (followers, posts, replies) = profiles::read_profile(&state.publish_browser, handle).await?;
    let db = state.db.lock().unwrap();
    let i = profiles::ingest_read(&db, &state.profile_id, handle, followers, &posts, &replies)?;
    let _ = app.emit("growth:profiles", handle);
    Ok(i)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drafts::repo::testutil::db;
    use crate::formats::detect::PostMetrics;
    use crate::formats::llm::testing::ScriptedLlm;
    use crate::formats::pipeline::{consider_post, PostInput, PostSource};
    use crate::growth::{save_settings, GrowthSettings};
    use crate::storage::repo::{save_preferences, Preferences};

    #[tokio::test]
    async fn the_switch_for_profile_reads_does_not_stop_the_templates() {
        for (on, expected) in [(false, vec![]), (true, vec!["alice".to_string()])] {
            let (conn, profile) = db();
            let now = now_unix();
            save_preferences(&conn, &profile, Preferences { niche_topics: vec!["rust".into()], ..Default::default() }).unwrap();
            save_settings(&conn, &GrowthSettings { background_lookups: on, ..Default::default() }).unwrap();
            let post = PostInput {
                platform_post_id: "2".into(),
                author_handle: "alice".into(),
                author_followers: Some(2_000),
                text: "Rust taught our team to ship with less fear".into(),
                metrics: PostMetrics { likes: 9_000, ..Default::default() },
                ..Default::default()
            };
            consider_post(&conn, &profile, &post, PostSource::Scout, &Default::default(), false).unwrap();
            let db = Mutex::new(conn);
            let llm = ScriptedLlm::with(vec![Ok(
                r#"{"name":"Lesson","archetype":"lesson","hook_formula":"Say who taught you","structural_pattern":"One line","skeleton":"{who} taught us {what}","slots":[{"key":"who","label":"Who","hint":""},{"key":"what","label":"What","hint":""}],"media_hint":"text_only"}"#,
            )]);
            let read = Mutex::new(vec![]);
            background_work(&db, &profile, &llm, now, |handle| async { read.lock().unwrap().push(handle) }).await;

            assert_eq!(read.into_inner().unwrap(), expected, "profile reads with the switch {on}");
            let templates: i64 = db.lock().unwrap().query_row("SELECT count(*) FROM viral_formats", [], |r| r.get(0)).unwrap();
            assert_eq!(templates, 1, "the viral post became a template with the switch {on}");
        }
    }
}
