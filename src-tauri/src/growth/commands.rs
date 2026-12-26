//! Tauri commands for Creator > Growth hacking. Opening a view reads SQLite only; browser reads and the Follow
//! action happen on explicit clicks (or in the paced background worker).

use super::{first_hour, follow_up, get_settings, library, library_picks, now_unix, profiles, save_settings, what_worked, worker, GrowthSettings};
use crate::drafts::repo::{self as drepo, DraftView};
use crate::error::{AppError, AppResult};
use crate::phase3::Phase3;
use crate::publish::commands::engage_action;
use crate::state::AppState;
use crate::storage::repo::{get_preferences, save_preferences};
use serde::Serialize;
use tauri::{AppHandle, Emitter, State};

#[tauri::command]
pub fn growth_get_settings(state: State<'_, AppState>) -> GrowthSettings {
    get_settings(&state.db.lock().unwrap())
}

#[tauri::command]
pub fn growth_save_settings(state: State<'_, AppState>, settings: GrowthSettings) -> AppResult<GrowthSettings> {
    save_settings(&state.db.lock().unwrap(), &settings)
}

// --- First hour ---

#[tauri::command]
pub fn growth_first_hour_list(state: State<'_, AppState>) -> AppResult<Vec<first_hour::FirstHourPost>> {
    first_hour::list(&state.db.lock().unwrap(), &state.profile_id, now_unix())
}

/// The view is open: read whatever is due on the attended cadence (hot posts about every minute).
#[tauri::command]
pub async fn growth_first_hour_check(app: AppHandle, state: State<'_, AppState>, p3: State<'_, Phase3>) -> AppResult<Vec<first_hour::FirstHourPost>> {
    let due = {
        let db = state.db.lock().unwrap();
        first_hour::due(&db, &state.profile_id, now_unix(), true)?
    };
    if !due.is_empty() && !worker::should_yield(&p3) {
        worker::check_posts(&app, &due).await;
    }
    first_hour::list(&state.db.lock().unwrap(), &state.profile_id, now_unix())
}

#[tauri::command]
pub fn growth_first_hour_watch_link(state: State<'_, AppState>, url: String) -> AppResult<first_hour::WatchedPost> {
    first_hour::watch_link(&state.db.lock().unwrap(), &state.profile_id, &url)
}

#[tauri::command]
pub fn growth_first_hour_unwatch(state: State<'_, AppState>, id: String) -> AppResult<()> {
    first_hour::unwatch(&state.db.lock().unwrap(), &state.profile_id, &id)
}

#[tauri::command]
pub fn growth_first_hour_open_draft(state: State<'_, AppState>, p3: State<'_, Phase3>, observed_id: String) -> AppResult<DraftView> {
    let db = state.db.lock().unwrap();
    p3.publish.close_dead_jobs(&db);
    let id = first_hour::open_draft(&db, &state.profile_id, &observed_id)?;
    drepo::get_view(&db, &id)
}

#[tauri::command]
pub fn growth_first_hour_skip(state: State<'_, AppState>, observed_id: String, skipped: bool) -> AppResult<()> {
    first_hour::skip(&state.db.lock().unwrap(), &state.profile_id, &observed_id, skipped)
}

// --- Profiles ---

#[tauri::command]
pub fn growth_profiles(state: State<'_, AppState>) -> AppResult<profiles::ProfilesView> {
    let db = state.db.lock().unwrap();
    let s = get_settings(&db);
    profiles::view(&db, &state.profile_id, &s, now_unix())
}

#[tauri::command]
pub fn growth_add_niche(state: State<'_, AppState>, topic: String) -> AppResult<Vec<String>> {
    let db = state.db.lock().unwrap();
    let mut prefs = get_preferences(&db, &state.profile_id)?.unwrap_or_default();
    let t = topic.trim().to_string();
    if t.is_empty() {
        return Err(AppError::Validation("type a niche first".into()));
    }
    if !prefs.niche_topics.iter().any(|n| n.eq_ignore_ascii_case(&t)) {
        prefs.niche_topics.push(t);
    }
    Ok(save_preferences(&db, &state.profile_id, prefs)?.niche_topics)
}

#[tauri::command]
pub fn growth_profile_watch(state: State<'_, AppState>, handle: String) -> AppResult<crate::formats::repo::WatchEntry> {
    let db = state.db.lock().unwrap();
    let s = get_settings(&db);
    profiles::watch(&db, &state.profile_id, &handle, &s)
}

#[tauri::command]
pub fn growth_profile_unwatch(state: State<'_, AppState>, id: String) -> AppResult<()> {
    crate::formats::repo::remove_watch(&state.db.lock().unwrap(), &state.profile_id, &id)
}

#[tauri::command]
pub fn growth_profile_dismiss(state: State<'_, AppState>, handle: String) -> AppResult<()> {
    profiles::remember(&state.db.lock().unwrap(), &state.profile_id, &handle, "dismissed")
}

#[derive(Serialize)]
pub struct FollowResult {
    pub ok: bool,
    pub message: Option<String>,
}

/// One click, one account. Off by default; capped and spaced even when general pacing is off. `undo` unfollows.
#[tauri::command]
pub async fn growth_profile_follow(state: State<'_, AppState>, p3: State<'_, Phase3>, handle: String, undo: bool) -> AppResult<FollowResult> {
    let now = now_unix();
    let observed = {
        let db = state.db.lock().unwrap();
        let s = get_settings(&db);
        if !undo {
            if let Err(msg) = profiles::follow_allowed(&db, &s, now) {
                return Ok(FollowResult { ok: false, message: Some(msg) });
            }
        }
        profiles::post_for_follow(&db, &state.profile_id, &handle)?
    };
    let r = engage_action(state.clone(), p3, observed, "follow".into(), undo).await?;
    if r.ok {
        let db = state.db.lock().unwrap();
        if undo {
            profiles::remember(&db, &state.profile_id, &handle, "unfollowed")?;
        } else {
            profiles::record_follow(&db, now)?;
            profiles::remember(&db, &state.profile_id, &handle, "followed")?;
            let _ = profiles::watch(&db, &state.profile_id, &handle, &get_settings(&db));
        }
        return Ok(FollowResult { ok: true, message: None });
    }
    Ok(FollowResult { ok: false, message: Some(if undo { "Couldn't unfollow right now.".into() } else { "Couldn't follow right now.".into() }) })
}

/// The stored analysis for one account (no browser).
#[tauri::command]
pub fn growth_profile_analysis(state: State<'_, AppState>, handle: String) -> AppResult<profiles::Analysis> {
    let db = state.db.lock().unwrap();
    Ok(profiles::insight(&db, &state.profile_id, &handle)?.map(|i| profiles::analyze(&i)).unwrap_or_else(|| profiles::empty_analysis(&handle)))
}

#[derive(Serialize)]
pub struct ReadResult {
    pub analysis: Option<profiles::Analysis>,
    pub message: Option<String>,
}

/// `Learn from` / `Refresh`: one clicked profile read inside the attended limits.
#[tauri::command]
pub async fn growth_profile_read(app: AppHandle, state: State<'_, AppState>, p3: State<'_, Phase3>, handle: String) -> AppResult<ReadResult> {
    let handle = crate::phase3::clean_handles(std::slice::from_ref(&handle)).into_iter().next().ok_or_else(|| AppError::Validation("that is not an X handle".into()))?;
    {
        let db = state.db.lock().unwrap();
        crate::onboarding::require_acknowledged(&db)?;
        if let Err(msg) = profiles::attended_read_allowed(&db, &state.profile_id, now_unix())? {
            return Ok(ReadResult { analysis: None, message: Some(msg) });
        }
    }
    if worker::should_yield(&p3) {
        return Ok(ReadResult { analysis: None, message: Some("Try again when Scout or publishing is done.".into()) });
    }
    match worker::read_and_store(&app, &handle, true).await {
        Ok(i) => Ok(ReadResult { analysis: Some(profiles::analyze(&i)), message: None }),
        Err(_) => Ok(ReadResult { analysis: None, message: Some("Couldn't reach X right now.".into()) }),
    }
}

#[tauri::command]
pub fn growth_profile_post_candidate(state: State<'_, AppState>, handle: String, post_id: String) -> AppResult<String> {
    profiles::candidate_for_post(&state.db.lock().unwrap(), &state.profile_id, &handle, &post_id)
}

// --- Library (Viral Tweets Library: search + save + exclude + picked-for-you; never auto-posts) ---

#[tauri::command]
pub fn growth_library_list(state: State<'_, AppState>, query: Option<String>) -> AppResult<Vec<library::LibraryItem>> {
    let db = state.db.lock().unwrap();
    super::library_recover::heal_saved(&db, &state.profile_id)?;
    library::list(&db, &state.profile_id, query.as_deref())
}

#[tauri::command]
pub fn growth_library_save(state: State<'_, AppState>, item: library::SaveInput) -> AppResult<library::LibraryItem> {
    library::save(&state.db.lock().unwrap(), &state.profile_id, item)
}

#[tauri::command]
pub fn growth_library_unsave(state: State<'_, AppState>, id: String) -> AppResult<()> {
    library::unsave(&state.db.lock().unwrap(), &state.profile_id, &id)
}

/// Keyword or `@handle` search on the invisible publish browser. Spends 2 budget units. Does not post.
#[tauri::command]
pub async fn growth_library_search(
    app: AppHandle,
    state: State<'_, AppState>,
    p3: State<'_, Phase3>,
    query: String,
    exclude: Option<Vec<String>>,
) -> AppResult<library::SearchResult> {
    let kind = library::parse_query(&query)?;
    let display = match &kind {
        library::QueryKind::Keyword(k) => k.clone(),
        library::QueryKind::Handle(h) => format!("@{h}"),
    };
    let kind_label = match &kind {
        library::QueryKind::Keyword(_) => "keyword",
        library::QueryKind::Handle(_) => "handle",
    };
    let exclude = library::normalize_excludes(&exclude.unwrap_or_default());
    {
        let db = state.db.lock().unwrap();
        crate::onboarding::require_acknowledged(&db)?;
        if let Err(msg) = library::attended_search_allowed(&db, &state.profile_id, now_unix())? {
            return Ok(library::SearchResult { query: display, kind: kind_label.into(), hits: vec![], message: Some(msg) });
        }
    }
    if worker::should_yield(&p3) {
        return Ok(library::SearchResult {
            query: display,
            kind: kind_label.into(),
            hits: vec![],
            message: Some("Try again when Scout or publishing is done.".into()),
        });
    }
    {
        let db = state.db.lock().unwrap();
        library::record_search(&db, &state.profile_id, now_unix(), true, &display)?;
    }
    let _job = state.jobs.register("Searching the library");
    let vision = p3.completion();
    match super::library_read::search_posts(&app, &state, &p3.kill, Some(&*vision), &kind).await {
        Ok(posts) => {
            {
                let db = state.db.lock().unwrap();
                super::library_recover::heal_saved(&db, &state.profile_id)?;
                let thresholds = crate::formats::repo::get_thresholds(&db)?;
                crate::formats::find::consider_scanned(&db, &state.profile_id, &posts, crate::formats::pipeline::PostSource::Manual, &thresholds)?;
            }
            crate::formats::find::prepare_templates(&state.db, &state.profile_id, state.llm.as_ref()).await?;
            let db = state.db.lock().unwrap();
            let mut hits = library::to_hits(&db, &state.profile_id, posts, &exclude)?;
            super::library_recover::heal_from_hits(&db, &state.profile_id, &hits)?;
            let saved = library::saved_ids(&db, &state.profile_id)?;
            for hit in &mut hits {
                hit.saved = saved.contains(&hit.post_id);
            }
            let _ = app.emit("growth:library", &display);
            Ok(library::SearchResult {
                query: display,
                kind: kind_label.into(),
                hits,
                message: None,
            })
        }
        Err(e) => {
            log::warn!("library search could not read X ({e})");
            Ok(library::SearchResult {
                query: display,
                kind: kind_label.into(),
                hits: vec![],
                message: Some("Couldn't reach X right now.".into()),
            })
        }
    }
}

#[tauri::command]
pub async fn growth_library_picked(state: State<'_, AppState>, refresh: Option<bool>) -> AppResult<library_picks::PickedResult> {
    {
        let db = state.db.lock().unwrap();
        crate::onboarding::require_acknowledged(&db)?;
        super::library_recover::heal_saved(&db, &state.profile_id)?;
    }
    let ask = if refresh == Some(true) { library_picks::Ask::Again } else { library_picks::Ask::OnNewInput };
    library_picks::picked(&state.db, &state.profile_id, state.llm.as_ref(), &state.jobs, ask).await
}

/// Format candidate for Library Rewrite → Compose. Force-stores; never posts.
#[tauri::command]
pub fn growth_library_candidate(state: State<'_, AppState>, item: library::CandidateInput) -> AppResult<String> {
    library::candidate_from_post(&state.db.lock().unwrap(), &state.profile_id, item)
}

// --- What worked ---

#[tauri::command]
pub fn growth_what_worked(state: State<'_, AppState>) -> AppResult<what_worked::WhatWorked> {
    what_worked::view(&state.db.lock().unwrap(), &state.profile_id)
}

#[tauri::command]
pub fn growth_own_post_candidate(state: State<'_, AppState>, post_id: String) -> AppResult<String> {
    what_worked::own_candidate(&state.db.lock().unwrap(), &state.profile_id, &post_id)
}

#[tauri::command]
pub fn growth_follow_up(state: State<'_, AppState>, post_id: String) -> AppResult<Option<follow_up::FollowUp>> {
    follow_up::offer(&state.db.lock().unwrap(), &state.profile_id, &post_id, now_unix())
}
