//! Tauri commands for Growth hacking > Research. Opening the view reads SQLite only; running it calls the
//! model once. Nothing here loads an X page or writes to X.

use super::learned::Learned;
use super::{Outcome, ResearchRun};
use crate::formats::repo::FormatRecord;
use crate::error::AppResult;
use crate::state::AppState;
use tauri::State;

#[tauri::command]
pub fn research_last(state: State<'_, AppState>) -> AppResult<Option<ResearchRun>> {
    super::last(&state.db.lock().unwrap(), &state.profile_id)
}

#[tauri::command]
pub async fn research_run(state: State<'_, AppState>, topic: String) -> AppResult<Outcome> {
    let _job = state.jobs.register("Researching what works in your niche");
    let outcome = super::run(&state.db, &state.profile_id, state.llm.as_ref(), &topic).await?;
    if matches!(outcome, Outcome::Done { .. }) {
        crate::formats::find::harvest_and_prepare(&state.db, &state.profile_id, state.llm.as_ref()).await?;
    }
    Ok(outcome)
}

#[tauri::command]
pub fn research_template(state: State<'_, AppState>, run_id: String, index: usize) -> AppResult<FormatRecord> {
    super::template::from_format(&state.db.lock().unwrap(), &state.profile_id, &run_id, index)
}

#[tauri::command]
pub fn research_add_meta(state: State<'_, AppState>, run_id: String, index: usize) -> AppResult<ResearchRun> {
    super::add_meta(&state.db.lock().unwrap(), &state.profile_id, &run_id, index)
}

#[tauri::command]
pub fn research_learned(state: State<'_, AppState>) -> AppResult<Learned> {
    super::learned::load(&state.db.lock().unwrap(), &state.profile_id)
}

#[tauri::command]
pub fn research_retire_meta(state: State<'_, AppState>, id: String, retired: bool) -> AppResult<Learned> {
    super::retire_meta(&state.db.lock().unwrap(), &state.profile_id, &id, retired)
}

#[tauri::command]
pub fn research_retire_template(state: State<'_, AppState>, id: String, retired: bool) -> AppResult<Learned> {
    super::retire_template(&state.db.lock().unwrap(), &state.profile_id, &id, retired)
}
