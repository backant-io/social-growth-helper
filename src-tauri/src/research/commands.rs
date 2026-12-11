//! Tauri commands for Growth hacking > Research. Opening the view reads SQLite only; running it calls the
//! model once. Nothing here loads an X page or writes to X.

use super::ResearchRun;
use crate::error::AppResult;
use crate::state::AppState;
use tauri::State;

#[tauri::command]
pub fn research_last(state: State<'_, AppState>) -> AppResult<Option<ResearchRun>> {
    super::last(&state.db.lock().unwrap(), &state.profile_id)
}

#[tauri::command]
pub async fn research_run(state: State<'_, AppState>, topic: String) -> AppResult<ResearchRun> {
    let _job = state.jobs.register("Researching what works in your niche");
    super::run(&state.db, &state.profile_id, state.llm.as_ref(), &topic).await
}

#[tauri::command]
pub fn research_add_meta(state: State<'_, AppState>, run_id: String, index: usize) -> AppResult<ResearchRun> {
    super::add_meta(&state.db.lock().unwrap(), &state.profile_id, &run_id, index)
}
