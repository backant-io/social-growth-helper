use super::{dismiss, list, read_mentions, start_check, store, InboxItem};
use crate::error::{AppError, AppResult};
use crate::growth::library_read::LibraryRelauncher;
use crate::growth::worker::should_yield;
use crate::phase3::Phase3;
use crate::state::AppState;
use crate::util::now_epoch_secs;
use std::time::Duration;
use tauri::{AppHandle, State};

#[tauri::command]
pub fn inbox_list(state: State<'_, AppState>) -> AppResult<Vec<InboxItem>> {
    list(&state.db.lock().unwrap(), &state.profile_id, now_epoch_secs())
}

#[tauri::command]
pub async fn inbox_check(app: AppHandle, state: State<'_, AppState>, p3: State<'_, Phase3>) -> AppResult<usize> {
    crate::onboarding::require_acknowledged(&state.db.lock().unwrap())?;
    if should_yield(&p3) {
        return Err(AppError::Validation("Scout or a post uses X now. Check the Inbox again when it is done.".into()));
    }
    if !start_check(&state.db.lock().unwrap(), now_epoch_secs())? {
        return Ok(0);
    }
    let _job = state.jobs.register("Reading your mentions");
    crate::commands::ensure_publish_browser_ready(&state).await?;
    let relaunch = LibraryRelauncher { handle: app };
    let feed = read_mentions(&state.publish_browser, &p3.kill, Some(&relaunch), Duration::from_millis(700)).await?;
    store(&state.db.lock().unwrap(), &state.profile_id, feed.me.as_deref(), &feed.posts, now_epoch_secs())
}

#[tauri::command]
pub fn inbox_dismiss(state: State<'_, AppState>, id: String) -> AppResult<()> {
    dismiss(&state.db.lock().unwrap(), &state.profile_id, &id)
}
