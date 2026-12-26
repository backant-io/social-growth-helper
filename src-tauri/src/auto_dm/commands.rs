//! Tauri commands for the Auto DM review queue.
//! Only [`auto_dm_send`] may mint an ownership approval.

use super::drafts::{self, AutoDmDraft, SuggestInput};
use super::{get_settings, save_settings, AutoDmSettings, CONSENT_LINE};
use crate::error::AppResult;
use crate::phase3::Phase3;
use crate::publish::commands::WORKER_STOPPED;
use crate::publish::gate;
use crate::state::AppState;
use serde::Serialize;
use tauri::State;

#[derive(Debug, Clone, Serialize)]
pub struct AutoDmQueueView {
    pub settings: AutoDmSettings,
    pub consent_line: &'static str,
    pub confirmed_today: u32,
    pub drafts: Vec<AutoDmDraft>,
}

#[tauri::command]
pub fn auto_dm_get_settings(state: State<'_, AppState>) -> AutoDmSettings {
    let db = state.db.lock().unwrap();
    get_settings(&db)
}

#[tauri::command]
pub fn auto_dm_save_settings(state: State<'_, AppState>, settings: AutoDmSettings) -> AppResult<AutoDmSettings> {
    let db = state.db.lock().unwrap();
    save_settings(&db, &settings)
}

#[tauri::command]
pub fn auto_dm_queue(state: State<'_, AppState>) -> AppResult<AutoDmQueueView> {
    let db = state.db.lock().unwrap();
    let settings = get_settings(&db);
    let confirmed_today = drafts::confirmed_today(&db, &state.profile_id)?;
    let drafts = drafts::list_queue(&db, &state.profile_id)?;
    Ok(AutoDmQueueView {
        settings,
        consent_line: CONSENT_LINE,
        confirmed_today,
        drafts,
    })
}

#[tauri::command]
pub fn auto_dm_suggest(state: State<'_, AppState>, input: SuggestInput) -> AppResult<AutoDmDraft> {
    let db = state.db.lock().unwrap();
    drafts::suggest(&db, &state.profile_id, &input)
}

#[tauri::command]
pub fn auto_dm_edit(state: State<'_, AppState>, id: String, text: String) -> AppResult<AutoDmDraft> {
    let db = state.db.lock().unwrap();
    drafts::edit(&db, &state.profile_id, &id, &text)
}

#[tauri::command]
pub fn auto_dm_discard(state: State<'_, AppState>, id: String) -> AppResult<()> {
    let db = state.db.lock().unwrap();
    drafts::discard(&db, &state.profile_id, &id)
}

#[tauri::command]
pub async fn auto_dm_send(state: State<'_, AppState>, p3: State<'_, Phase3>, id: String, expected_text: String) -> AppResult<AutoDmDraft> {
    let _turn = p3.wait_for_publish_turn().await;
    let alive = p3.publish.keep_alive(&id);
    let approval = gate::approve_dm(&state.db.lock().unwrap(), &state.profile_id, &id, &expected_text, p3.kill.is_engaged())?;
    let problem = match p3.publish.submit_and_wait(approval, alive).await {
        Ok(result) => result.message,
        Err(_) => Some(WORKER_STOPPED.into()),
    };
    drafts::close(&state.db.lock().unwrap(), &state.profile_id, &id, problem.as_deref().unwrap_or(WORKER_STOPPED))
}
