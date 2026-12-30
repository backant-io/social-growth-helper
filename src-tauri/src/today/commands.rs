use super::{set_goals, summary, TodaySummary};
use crate::error::AppResult;
use crate::state::AppState;
use crate::util::now_epoch_secs;
use tauri::State;

#[tauri::command]
pub fn today_summary(state: State<'_, AppState>, tz_offset_minutes: i32) -> AppResult<TodaySummary> {
    summary(&state.db.lock().unwrap(), &state.profile_id, tz_offset_minutes, now_epoch_secs())
}

#[tauri::command]
pub fn today_set_goals(state: State<'_, AppState>, reply_goal: u32, post_goal: u32, tz_offset_minutes: i32) -> AppResult<TodaySummary> {
    let db = state.db.lock().unwrap();
    set_goals(&db, reply_goal, post_goal)?;
    summary(&db, &state.profile_id, tz_offset_minutes, now_epoch_secs())
}
