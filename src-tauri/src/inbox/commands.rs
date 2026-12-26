use super::pace::Reader;
use super::{check, dismiss, list, read_mentions, restore, when_x_is_free, InboxItem};
use crate::browser::health::BrowserState;
use crate::error::{AppError, AppResult};
use crate::growth::library_read::LibraryRelauncher;
use crate::phase3::Phase3;
use crate::state::AppState;
use crate::util::now_epoch_secs;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, State};

const PAGE_WAIT: Duration = Duration::from_millis(700);

#[tauri::command]
pub fn inbox_list(state: State<'_, AppState>) -> AppResult<Vec<InboxItem>> {
    list(&state.db.lock().unwrap(), &state.profile_id, now_epoch_secs())
}

#[tauri::command]
pub async fn inbox_check(app: AppHandle, state: State<'_, AppState>, p3: State<'_, Phase3>) -> AppResult<usize> {
    crate::onboarding::require_acknowledged(&state.db.lock().unwrap())?;
    when_x_is_free(&p3, || async {
        if !crate::commands::x_login_is_usable(&state).await {
            return Err(AppError::Validation(BrowserState::LoggedOut.message().into()));
        }
        look(&app, Reader::User).await
    })
    .await
}

pub async fn read_in_background(app: &AppHandle) -> AppResult<usize> {
    let (state, p3) = (app.state::<AppState>(), app.state::<Phase3>());
    let Some(turn) = p3.try_search_turn() else { return Ok(0) };
    if !super::is_due(&state.db.lock().unwrap(), &state.profile_id, now_epoch_secs())? || !crate::commands::x_login_is_usable(&state).await {
        return Ok(0);
    }
    turn.until_a_click_waits(look(app, Reader::Background)).await.unwrap_or(Ok(0))
}

async fn look(app: &AppHandle, reader: Reader) -> AppResult<usize> {
    let (state, p3) = (app.state::<AppState>(), app.state::<Phase3>());
    let read = async {
        crate::commands::ensure_publish_browser_ready(&state).await?;
        let relaunch = LibraryRelauncher { handle: app.clone() };
        read_mentions(&state.publish_browser, &p3.kill, Some(&relaunch), PAGE_WAIT).await
    };
    let new = check(&state.db, &state.profile_id, now_epoch_secs(), reader, read).await?;
    if new > 0 {
        app.emit("inbox:updated", new).map_err(|e| AppError::Other(e.to_string()))?;
    }
    Ok(new)
}

#[tauri::command]
pub fn inbox_dismiss(state: State<'_, AppState>, id: String) -> AppResult<()> {
    dismiss(&state.db.lock().unwrap(), &state.profile_id, &id)
}

#[tauri::command]
pub fn inbox_restore(state: State<'_, AppState>, id: String) -> AppResult<()> {
    restore(&state.db.lock().unwrap(), &state.profile_id, &id)
}
