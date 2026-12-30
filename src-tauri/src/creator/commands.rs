//! Tauri commands for the OGC composer. Publishing is the only write to X and it needs the user's click.

use super::best_time::{self, BestTimeSuggestion};
use super::compose::{self, FormatMatch};
use super::drafts::{self, OgcDraft};
use super::queue::{self, QueueItem};
use super::saves::{self, SavedDraft};
use super::{AssistKind, CreatorSettings, Generated};
use crate::error::{AppError, AppResult};
use crate::formats::repo;
use crate::phase3::Phase3;
use crate::publish::commands::{tell_open_pages, WORKER_STOPPED};
use crate::publish::queue::Alive;
use crate::publish::thread::{Thread, ThreadProgress};
use crate::publish::{gate, outcome};
use crate::state::AppState;
use rusqlite::Connection;
use serde::Serialize;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::time::Duration;
use tauri::{AppHandle, Runtime, State};
use tokio::sync::MutexGuard;

#[derive(Serialize)]
pub struct SimilarityView {
    pub score: f64,
    pub threshold: f64,
    pub flagged: bool,
}

#[tauri::command]
pub fn creator_get_settings(state: State<'_, AppState>) -> AppResult<CreatorSettings> {
    let db = state.db.lock().unwrap();
    super::get_settings(&db)
}

#[tauri::command]
pub fn creator_save_settings(state: State<'_, AppState>, settings: CreatorSettings) -> AppResult<CreatorSettings> {
    let db = state.db.lock().unwrap();
    super::save_settings(&db, &settings)
}

/// Suggests formats for a rough thought (OGC-07 format picker). Local word overlap; no model call.
#[tauri::command]
pub fn creator_match_formats(state: State<'_, AppState>, topic: String) -> AppResult<Vec<FormatMatch>> {
    let db = state.db.lock().unwrap();
    let formats = repo::list_formats(&db, &state.profile_id, false, repo::FormatSort::Working)?;
    Ok(compose::match_formats(&formats, &topic, 3))
}

#[tauri::command]
pub async fn creator_generate(state: State<'_, AppState>, format_id: String, topic: String) -> AppResult<Generated> {
    let _job = state.jobs.register("Writing post variants");
    super::generate_variants(&state.db, &state.profile_id, state.llm.as_ref(), &format_id, &topic).await
}

#[tauri::command]
pub async fn creator_again(state: State<'_, AppState>, draft_id: String, change: String) -> AppResult<Generated> {
    let _job = state.jobs.register("Writing more versions");
    super::generate_again(&state.db, &state.profile_id, state.llm.as_ref(), &draft_id, &change).await
}

/// "Create a variation": three drafts that follow a viral post's format with a new angle and wording.
#[tauri::command]
pub async fn creator_variation(state: State<'_, AppState>, candidate_id: String, topic: String) -> AppResult<Generated> {
    let _job = state.jobs.register("Writing variations");
    super::generate_variation(&state.db, &state.profile_id, state.llm.as_ref(), &candidate_id, &topic).await
}

/// Template-first Content AI helpers (hooks, thread outline, rewrite). Fills editable drafts only;
/// publishing still requires the Post confirm dialog and `creator_publish`.
#[tauri::command]
pub async fn creator_assist(
    state: State<'_, AppState>,
    format_id: String,
    kind: AssistKind,
    topic: String,
    draft_text: Option<String>,
) -> AppResult<Generated> {
    let _job = state.jobs.register(kind.label());
    super::generate_assist(
        &state.db,
        &state.profile_id,
        state.llm.as_ref(),
        &format_id,
        kind,
        &topic,
        draft_text.as_deref(),
    )
    .await
}

#[tauri::command]
pub fn creator_create_blank(state: State<'_, AppState>, format_id: Option<String>, text: String) -> AppResult<OgcDraft> {
    let db = state.db.lock().unwrap();
    super::create_blank(&db, &state.profile_id, format_id.as_deref(), &text)
}

#[tauri::command]
pub fn creator_drafts(state: State<'_, AppState>, p3: State<'_, Phase3>, ids: Vec<String>) -> AppResult<Vec<OgcDraft>> {
    let db = state.db.lock().unwrap();
    p3.publish.close_dead_jobs(&db);
    drafts::get_all(&db, &state.profile_id, &ids)
}

#[tauri::command]
pub fn creator_edit(state: State<'_, AppState>, id: String, text: String) -> AppResult<OgcDraft> {
    let db = state.db.lock().unwrap();
    super::edit_draft(&db, &state.profile_id, &id, &text)
}

#[tauri::command]
pub fn creator_check_media(paths: Vec<PathBuf>) -> AppResult<()> {
    drafts::validate_media(&paths)
}

#[tauri::command]
pub fn creator_set_media(state: State<'_, AppState>, id: String, paths: Vec<String>) -> AppResult<OgcDraft> {
    let paths: Vec<PathBuf> = paths.into_iter().map(PathBuf::from).collect();
    let db = state.db.lock().unwrap();
    drafts::set_media(&db, &state.profile_id, &id, &paths)
}

/// Native file picker for Compose media. Returns absolute paths only; cancel yields an empty list.
#[tauri::command]
pub fn creator_pick_media_files() -> AppResult<Vec<String>> {
    let paths = rfd::FileDialog::new()
        .set_title("Attach images, a GIF or video")
        .add_filter("All supported", &["png", "jpg", "jpeg", "webp", "gif", "mp4", "mov"])
        .pick_files()
        .unwrap_or_default();
    Ok(paths.into_iter().map(|p| p.display().to_string()).collect())
}

#[tauri::command]
pub fn creator_discard(app: AppHandle, state: State<'_, AppState>, id: String) -> AppResult<()> {
    let db = state.db.lock().unwrap();
    drafts::discard(&db, &state.profile_id, &id)?;
    queue::remove_for_draft(&db, &state.profile_id, &id)?;
    saves::remove_for_draft(&db, &state.profile_id, &id)?;
    tell_open_pages(&app, &id);
    Ok(())
}

#[tauri::command]
pub fn creator_saves_list(state: State<'_, AppState>) -> AppResult<Vec<SavedDraft>> {
    let db = state.db.lock().unwrap();
    saves::list(&db, &state.profile_id)
}

/// Pins a draft for later. Does not publish — Post + confirm still required.
#[tauri::command]
pub fn creator_draft_save(
    state: State<'_, AppState>,
    draft_id: String,
    format_id: Option<String>,
    topic: Option<String>,
) -> AppResult<SavedDraft> {
    let db = state.db.lock().unwrap();
    saves::save(
        &db,
        &state.profile_id,
        &draft_id,
        format_id.as_deref(),
        topic.as_deref().unwrap_or(""),
    )
}

/// Reopens a saved draft in Compose. Does not publish.
#[tauri::command]
pub fn creator_draft_resume(state: State<'_, AppState>, id: String) -> AppResult<SavedDraft> {
    let db = state.db.lock().unwrap();
    saves::resume(&db, &state.profile_id, &id)
}

#[tauri::command]
pub fn creator_draft_save_delete(state: State<'_, AppState>, id: String) -> AppResult<()> {
    let db = state.db.lock().unwrap();
    saves::remove(&db, &state.profile_id, &id)
}

/// Suggest local posting hours from our replies / profile visits. Never schedules or posts.
#[tauri::command]
pub fn creator_best_time(state: State<'_, AppState>, tz_offset_minutes: i32) -> AppResult<BestTimeSuggestion> {
    let db = state.db.lock().unwrap();
    best_time::suggest(&db, &state.profile_id, tz_offset_minutes)
}

#[tauri::command]
pub fn creator_queue_list(state: State<'_, AppState>) -> AppResult<Vec<QueueItem>> {
    let db = state.db.lock().unwrap();
    queue::list(&db, &state.profile_id)
}

/// Holds a draft for later. Does not publish — Post + confirm still required.
#[tauri::command]
pub fn creator_queue_add(state: State<'_, AppState>, draft_id: String, scheduled_for: Option<String>) -> AppResult<QueueItem> {
    let db = state.db.lock().unwrap();
    queue::enqueue(&db, &state.profile_id, &draft_id, scheduled_for.as_deref())
}

/// Queues several drafts as one thread with the user-set gap between later slots.
/// Does not publish — each part still needs Post + confirm.
#[tauri::command]
pub fn creator_queue_add_thread(state: State<'_, AppState>, draft_ids: Vec<String>) -> AppResult<Vec<QueueItem>> {
    let db = state.db.lock().unwrap();
    let delay = super::get_settings(&db)?.thread_delay_sec;
    queue::enqueue_thread(&db, &state.profile_id, &draft_ids, delay)
}

#[tauri::command]
pub fn creator_queue_reschedule(state: State<'_, AppState>, id: String, scheduled_for: Option<String>) -> AppResult<QueueItem> {
    let db = state.db.lock().unwrap();
    queue::reschedule(&db, &state.profile_id, &id, scheduled_for.as_deref())
}

/// The Publish click. `expected_text` is what the confirmation dialog showed. The approval goes through the same
/// gate and serial worker as replies, so the kill switch and one-publish-at-a-time rules apply.
/// Thread parts also honor the user-set gap after the previous part — never auto-sends.
#[tauri::command]
pub async fn creator_publish(state: State<'_, AppState>, p3: State<'_, Phase3>, id: String, expected_text: String, expected_media: Vec<String>, repeat_ok: Option<bool>) -> AppResult<OgcDraft> {
    let _turn = p3.wait_for_publish_turn().await;
    let alive = p3.publish.keep_alive(&id);
    let approval = {
        let db = state.db.lock().unwrap();
        let settings = super::get_settings(&db)?;
        queue::ensure_thread_gap(&db, &state.profile_id, &id, settings.thread_delay_sec, crate::util::now_epoch_secs())?;
        let seen = gate::ConfirmedPost { text: expected_text, media: expected_media, repeat_ok: repeat_ok.unwrap_or(false) };
        gate::approve_confirmed_post(&db, &state.profile_id, &id, &seen, settings.max_chars, p3.kill.is_engaged())?
    };
    send(&state, &p3, &id, approval, alive).await
}

async fn send(state: &AppState, p3: &Phase3, id: &str, approval: gate::Approval, alive: std::sync::Arc<Alive>) -> AppResult<OgcDraft> {
    if let Err(e) = crate::commands::ensure_publish_browser_ready(state).await {
        outcome::close_approval(&state.db.lock().unwrap(), &state.profile_id, &approval, &e.to_string())?;
        return Err(e);
    }
    if p3.publish.submit_and_wait(approval.clone(), alive).await.is_err() {
        outcome::close_approval(&state.db.lock().unwrap(), &state.profile_id, &approval, WORKER_STOPPED)?;
        return Err(AppError::Other(WORKER_STOPPED.into()));
    }
    let db = state.db.lock().unwrap();
    p3.publish.close_dead_jobs(&db);
    after_own_post(&db, &state.profile_id, id)?;
    drafts::get(&db, &state.profile_id, id)?.ok_or_else(|| AppError::Other("draft vanished".into()))
}

#[tauri::command]
pub async fn creator_publish_thread<R: Runtime>(app: AppHandle<R>, state: State<'_, AppState>, p3: State<'_, Phase3>, ids: Vec<String>, expected_texts: Vec<String>, expected_media: Vec<Vec<String>>, repeat_ok: Option<bool>) -> AppResult<Vec<OgcDraft>> {
    if ids.len() != expected_texts.len() || ids.len() != expected_media.len() {
        return Err(AppError::Validation("Each part of the thread needs its confirmed text and media.".into()));
    }
    let _job = state.jobs.register("Posting a thread");
    let repeat_ok = repeat_ok.unwrap_or(false);
    let seen = expected_texts.into_iter().zip(expected_media).map(|(text, media)| gate::ConfirmedPost { text, media, repeat_ok });
    let parts: Vec<_> = ids.iter().cloned().zip(seen).collect();
    let thread = p3.threads.start(&ids)?;
    thread.tell_open_pages(&app, &state.db.lock().unwrap(), &state.profile_id);
    let sender = ThreadSender { app: &app, state: &state, p3: &p3, thread: &thread };
    {
        let _turn = sender.turn_for_part(0, Duration::ZERO).await;
        let db = state.db.lock().unwrap();
        let settings = super::get_settings(&db)?;
        gate::check_thread(&db, &state.profile_id, &parts, settings.max_chars, p3.kill.is_engaged())?;
        queue::keep_as_thread(&db, &state.profile_id, &ids)?;
        thread.tell_open_pages(&app, &db, &state.profile_id);
    }
    let sent = sender.send_parts(&parts).await;
    thread.stop();
    let db = state.db.lock().unwrap();
    thread.tell_open_pages(&app, &db, &state.profile_id);
    sent?;
    ids.iter().map(|id| drafts::get(&db, &state.profile_id, id)?.ok_or_else(|| AppError::Other("draft vanished".into()))).collect()
}

#[tauri::command]
pub fn creator_thread_progress(state: State<'_, AppState>, p3: State<'_, Phase3>) -> AppResult<Vec<ThreadProgress>> {
    let db = state.db.lock().unwrap();
    p3.threads.running().iter().map(|thread| thread.progress(&db, &state.profile_id)).collect()
}

#[tauri::command]
pub fn creator_stop_thread<R: Runtime>(app: AppHandle<R>, state: State<'_, AppState>, p3: State<'_, Phase3>, id: String) -> AppResult<ThreadProgress> {
    let db = state.db.lock().unwrap();
    let thread = p3.threads.with_part(&id)?;
    thread.stop();
    thread.tell_open_pages(&app, &db, &state.profile_id);
    thread.progress(&db, &state.profile_id)
}

struct ThreadSender<'a, R: Runtime> {
    app: &'a AppHandle<R>,
    state: &'a AppState,
    p3: &'a Phase3,
    thread: &'a Thread,
}

impl<R: Runtime> ThreadSender<'_, R> {
    async fn send_parts(&self, parts: &[(String, gate::ConfirmedPost)]) -> AppResult<()> {
        let mut before = None;
        for (i, (id, seen)) in parts.iter().enumerate() {
            let Some(_turn) = self.turn_for_part(i, self.time_before_part(id)?).await else { break };
            if !self.send_part(i, before, id, seen).await? {
                break;
            }
            self.thread.tell_open_pages(self.app, &self.state.db.lock().unwrap(), &self.state.profile_id);
            before = Some(id.as_str());
        }
        Ok(())
    }

    async fn turn_for_part(&self, part: usize, wait: Duration) -> Option<MutexGuard<'_, ()>> {
        let never = AtomicBool::new(false);
        let turn = async {
            self.p3.kill.sleep(wait, &never).await;
            self.p3.wait_for_publish_turn().await
        };
        tokio::select! {
            turn = turn => Some(turn),
            _ = self.thread.is_stopped_before(part) => None,
        }
    }

    fn time_before_part(&self, id: &str) -> AppResult<Duration> {
        let (db, profile_id) = (self.state.db.lock().unwrap(), &self.state.profile_id);
        if drafts::get(&db, profile_id, id)?.is_some_and(|d| d.status == "published") {
            return Ok(Duration::ZERO);
        }
        let before = queue::previous_part(&db, profile_id, id)?;
        let gap = super::get_settings(&db)?.thread_delay_sec;
        let secs = queue::thread_wait_remaining(before.and_then(|d| d.published_at).as_deref(), crate::util::now_epoch_secs(), gap);
        Ok(Duration::from_secs(secs.into()))
    }

    async fn send_part(&self, part: usize, before: Option<&str>, id: &str, seen: &gate::ConfirmedPost) -> AppResult<bool> {
        let (state, p3) = (self.state, self.p3);
        let alive = p3.publish.keep_alive(id);
        let approval = {
            let db = state.db.lock().unwrap();
            if !self.thread.start_part(part) {
                return Ok(false);
            }
            if drafts::get(&db, &state.profile_id, id)?.is_some_and(|d| d.status == "published") {
                return Ok(true);
            }
            let max_chars = super::get_settings(&db)?.max_chars;
            let is_in_place = queue::previous_part(&db, &state.profile_id, id)?.map(|d| d.id).as_deref() == before;
            let approval = if is_in_place {
                gate::approve_top_level(&db, &state.profile_id, id, &seen.text, &seen.media, max_chars, p3.kill.is_engaged())
            } else {
                Err(AppError::Validation("The thread changed after you confirmed it. Look at it and confirm again.".into()))
            };
            match approval {
                Ok(approval) => {
                    self.thread.tell_open_pages(self.app, &db, &state.profile_id);
                    approval
                }
                Err(why) => {
                    drafts::mark_failed(&db, &state.profile_id, id, &why.to_string())?;
                    return Ok(false);
                }
            }
        };
        Ok(send(state, p3, id, approval, alive).await.is_ok_and(|draft| draft.status == "published"))
    }
}

pub fn after_own_post(conn: &Connection, profile_id: &str, draft_id: &str) -> AppResult<()> {
    if drafts::get(conn, profile_id, draft_id)?.is_none_or(|d| d.status != "published") {
        return Ok(());
    }
    queue::remove_for_draft(conn, profile_id, draft_id)?;
    saves::remove_for_draft(conn, profile_id, draft_id)?;
    crate::growth::first_hour::register_from_ogc(conn, profile_id, draft_id)?;
    Ok(())
}
