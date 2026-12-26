use super::actions::Timing;
use super::compose;
use super::executor::{self, JobResult, PublishEnv};
use super::gate::{self, Approval};
use super::needs_answer::{self, NeedsAnswer};
use super::outcome;
use super::pacing::{self, PacingConfig, PacingUsage};
use super::queue::JobRunner;
use super::reconfirm;
use super::repo::{self as prepo, ActionState};
use crate::control::EventSink;
use crate::drafts::bundle::{ActionKind, TextMode};
use crate::drafts::repo as drepo;
use crate::error::{AppError, AppResult};
use crate::phase3::{Phase3, TauriSink};
use crate::state::AppState;
use serde::Serialize;
use std::time::Duration;
use tauri::{AppHandle, Manager, State};

pub const WORKER_STOPPED: &str = "the publish worker stopped";
const LOOKS_AFTER_START: [u64; 3] = [0, 8, 20];
const LOOKS_AFTER_PUBLISH: [u64; 3] = [45, 240, 1500];

pub struct AppRunner {
    pub handle: AppHandle,
}

struct PublishRelauncher {
    handle: AppHandle,
}

#[async_trait::async_trait]
impl crate::scout::session::BrowserRelauncher for PublishRelauncher {
    async fn relaunch(&self) -> Result<(), String> {
        let state = self.handle.state::<AppState>();
        let _ = state.publish_browser.close().await;
        crate::browser::launcher::force_reclaim_profile_owners(&state.paths.publish_browser_profile_dir).await;
        crate::browser::profile_net::clear_transient_site_data(&state.paths.publish_browser_profile_dir);
        crate::commands::ensure_publish_browser_ready(&state).await.map_err(|e| e.to_string())
    }
}

#[async_trait::async_trait]
impl JobRunner for AppRunner {
    async fn run(&self, a: &Approval) -> JobResult {
        let state = self.handle.state::<AppState>();
        let p3 = self.handle.state::<Phase3>();
        let sink = TauriSink(self.handle.clone());
        let completion = p3.completion();
        let _job = state.jobs.register("Publishing");
        let relauncher = PublishRelauncher { handle: self.handle.clone() };
        let env = PublishEnv {
            db: &state.db,
            browser: &state.publish_browser,
            kill: &p3.kill,
            sink: &sink,
            profile_id: &state.profile_id,
            timing: Timing::LIVE,
            step_gap_ms: (1500, 4000),
            shots_dir: Some(state.paths.data_dir.join("audit-shots")),
            vision: Some(&*completion),
            relaunch: Some(&relauncher),
        };
        let surface = match super::ready::choose_surface(&self.handle, &state).await {
            Ok(s) => s,
            Err(e) => return executor::not_started(&env, a, &e),
        };
        let env = PublishEnv {
            browser: super::ready::browser_for(&state, surface),
            relaunch: if surface == super::ready::PublishSurface::Publish { Some(&relauncher) } else { None },
            ..env
        };
        if a.dm().is_some() {
            return crate::auto_dm::send::execute(&env, a).await;
        }
        if a.top_level().is_some() {
            return compose::execute_top_level(&env, a, compose::ComposeTiming::default()).await;
        }
        executor::execute(&env, a).await
    }

    fn finished(&self, a: &Approval) {
        if let Some(draft_id) = a.draft_id().or(a.top_level().map(|(id, _, _)| id)) {
            tell_open_pages(&self.handle, draft_id);
            look_again(&self.handle, &LOOKS_AFTER_PUBLISH);
        }
    }
}

pub async fn reconfirm_now(app: &AppHandle) {
    use std::time::Instant;
    static LAST: tokio::sync::Mutex<Option<Instant>> = tokio::sync::Mutex::const_new(None);
    let Ok(mut last) = LAST.try_lock() else { return };
    if last.is_some_and(|at| at.elapsed() < Duration::from_secs(20)) {
        return;
    }
    let state = app.state::<AppState>();
    let p3 = app.state::<Phase3>();
    let Some(turn) = p3.try_search_turn() else { return };
    let needed = reconfirm::is_needed(&state.db.lock().unwrap(), &state.profile_id);
    match needed {
        Ok(true) => {}
        Ok(false) => return,
        Err(e) => return log::error!("posts without a result or a link could not be listed ({e})"),
    }
    let surface = match super::ready::choose_surface(app, &state).await {
        Ok(surface) => surface,
        Err(e) => return log::warn!("could not open X to look for posts ({e})"),
    };
    let relauncher = PublishRelauncher { handle: app.clone() };
    let relaunch = (surface == super::ready::PublishSurface::Publish).then_some(&relauncher as &dyn crate::scout::session::BrowserRelauncher);
    *last = Some(Instant::now());
    let browser = super::ready::browser_for(&state, surface);
    let confirmed = reconfirm::open_drafts(&state.db, browser, &p3.kill, &state.profile_id, Timing::LIVE, relaunch, &turn).await;
    let linked = reconfirm::missing_links(&state.db, browser, &p3.kill, &state.profile_id, Timing::LIVE, &turn).await;
    let sink = TauriSink(app.clone());
    for (what, result) in [("unconfirmed drafts", confirmed), ("posts without a link", linked)] {
        match result {
            Ok(ids) => ids.iter().for_each(|draft_id| {
                sink.emit("publish:update", serde_json::json!({ "draft_id": draft_id, "status": "published" }));
                sink.emit("analytics:updated", serde_json::json!({ "source": "publish" }));
            }),
            Err(e) => log::warn!("{what} were not checked ({e})"),
        }
    }
}

fn look_again(app: &AppHandle, waits: &'static [u64]) {
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        for secs in waits {
            tokio::time::sleep(Duration::from_secs(*secs)).await;
            reconfirm_now(&handle).await;
        }
    });
}

/// Starts the serial worker. Called once from setup.
pub fn spawn_worker(app: &AppHandle) {
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        let p3 = handle.state::<Phase3>();
        if let Some(rx) = p3.publish.take_receiver() {
            let runner = AppRunner { handle: handle.clone() };
            p3.publish.run_worker(rx, &runner).await;
        }
    });
    look_again(app, &LOOKS_AFTER_START);
}

/// The user pressed Publish and confirmed the exact text. Queues the whole approved bundle
/// on the separate invisible publish browser (sharing cookies/profile state with the Scout browser).
#[tauri::command]
pub async fn publish_draft(state: State<'_, AppState>, p3: State<'_, Phase3>, draft_id: String, confirmed_text: String, confirmed_mode: TextMode, also_like: Option<bool>, repeat_ok: Option<bool>) -> AppResult<()> {
    let _turn = p3.wait_for_publish_turn().await;
    let alive = p3.publish.keep_alive(&draft_id);
    let approval = {
        let db = state.db.lock().unwrap();
        gate::approve_confirmed(&db, &state.profile_id, &draft_id, &gate::Confirmed { text: confirmed_text, mode: confirmed_mode, also_like: also_like.unwrap_or(false), repeat_ok: repeat_ok.unwrap_or(false) }, p3.kill.is_engaged())?
    };
    if let Err(e) = crate::commands::ensure_publish_browser_ready(&state).await {
        outcome::close_approval(&state.db.lock().unwrap(), &state.profile_id, &approval, &e.to_string())?;
        return Err(e);
    }
    if let Err(unsent) = p3.publish.submit(approval, alive) {
        outcome::close_approval(&state.db.lock().unwrap(), &state.profile_id, &unsent, WORKER_STOPPED)?;
        return Err(AppError::Other(WORKER_STOPPED.into()));
    }
    Ok(())
}

#[tauri::command]
pub fn needs_answer(state: State<'_, AppState>, p3: State<'_, Phase3>) -> AppResult<Vec<NeedsAnswer>> {
    let db = state.db.lock().unwrap();
    p3.publish.close_dead_jobs(&db);
    needs_answer::list(&db, &state.profile_id)
}

#[tauri::command]
pub fn publish_is_on_x(app: AppHandle, state: State<'_, AppState>, p3: State<'_, Phase3>, draft_id: String, link: Option<String>) -> AppResult<()> {
    let link = link.filter(|l| !l.trim().is_empty()).map(|l| crate::commands::x_post_permalink(&l)).transpose()?;
    let db = state.db.lock().unwrap();
    require_finished(&p3, &draft_id)?;
    outcome::owner_says_on_x(&db, &state.profile_id, &draft_id, link.as_deref())?;
    crate::creator::commands::after_own_post(&db, &state.profile_id, &draft_id)?;
    tell_open_pages(&app, &draft_id);
    look_again(&app, &LOOKS_AFTER_PUBLISH);
    Ok(())
}

pub fn tell_open_pages(app: &AppHandle, draft_id: &str) {
    TauriSink(app.clone()).emit("publish:update", serde_json::json!({ "draft_id": draft_id }));
}

#[tauri::command]
pub fn publish_is_not_on_x(app: AppHandle, state: State<'_, AppState>, p3: State<'_, Phase3>, draft_id: String) -> AppResult<()> {
    let db = state.db.lock().unwrap();
    require_finished(&p3, &draft_id)?;
    outcome::owner_says_not_on_x(&db, &draft_id)?;
    tell_open_pages(&app, &draft_id);
    Ok(())
}

fn require_finished(p3: &Phase3, draft_id: &str) -> AppResult<()> {
    if p3.publish.is_alive(draft_id) {
        return Err(AppError::Validation("The app still works on this post. Wait a moment.".into()));
    }
    Ok(())
}

/// One of the no-text action buttons (or its reversal). Waits for the result so the button can update.
#[tauri::command]
pub async fn engage_action(state: State<'_, AppState>, p3: State<'_, Phase3>, observed_post_id: String, action: String, undo: bool) -> AppResult<JobResult> {
    let _turn = p3.wait_for_publish_turn().await;
    let kind = ActionKind::parse(&action)?;
    let approval = {
        let db = state.db.lock().unwrap();
        gate::approve_action(&db, &observed_post_id, kind, undo, p3.kill.is_engaged())?
    };
    crate::commands::ensure_publish_browser_ready(&state).await?;
    let rx = p3.publish.submit_and_wait(approval, p3.publish.keep_alive(&observed_post_id));
    rx.await.map_err(|_| AppError::Other("the publish worker stopped".into()))
}

#[derive(Serialize)]
pub struct LiveState {
    pub like: String,
    pub bookmark: String,
    pub repost: String,
    pub follow: String,
}

#[derive(Serialize)]
pub struct PostActionState {
    pub known: ActionState,
    pub live: Option<LiveState>,
}

#[tauri::command]
pub async fn get_action_state(app: AppHandle, state: State<'_, AppState>, p3: State<'_, Phase3>, observed_post_id: String, refresh: bool) -> AppResult<PostActionState> {
    let (post, known) = {
        let db = state.db.lock().unwrap();
        let post = drepo::post_by_observed(&db, &observed_post_id)?;
        let known = prepo::known_state(&db, &state.profile_id, &post.platform_post_id)?;
        (post, known)
    };
    let live = if refresh {
        crate::commands::ensure_publish_browser_ready(&state).await?;
        let relauncher = PublishRelauncher { handle: app };
        executor::probe_state(&state.publish_browser, &post.handle, &post.platform_post_id, &p3.kill, Some(&relauncher))
            .await?
            .map(|p| LiveState { like: p.like, bookmark: p.bookmark, repost: p.repost, follow: p.follow })
    } else {
        None
    };
    Ok(PostActionState { known, live })
}

#[tauri::command]
pub fn get_pacing(state: State<'_, AppState>) -> AppResult<PacingConfig> {
    pacing::get(&state.db.lock().unwrap())
}

#[tauri::command]
pub fn set_pacing(state: State<'_, AppState>, config: PacingConfig) -> AppResult<PacingConfig> {
    pacing::set(&state.db.lock().unwrap(), &config)
}

#[tauri::command]
pub fn pacing_usage(state: State<'_, AppState>) -> AppResult<Vec<PacingUsage>> {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    pacing::usage(&state.db.lock().unwrap(), &state.profile_id, now)
}

struct LiveToggler<'a> {
    app: AppHandle,
    state: &'a AppState,
    p3: &'a Phase3,
    observed_id: String,
    handle: String,
    post_id: String,
}

#[async_trait::async_trait]
impl super::checklist::Toggler for LiveToggler<'_> {
    async fn probe(&self) -> Result<Option<super::actions::Probe>, String> {
        let relauncher = PublishRelauncher { handle: self.app.clone() };
        executor::probe_state(&self.state.publish_browser, &self.handle, &self.post_id, &self.p3.kill, Some(&relauncher))
            .await
            .map_err(|e| e.to_string())
    }

    async fn toggle(&self, kind: ActionKind, undo: bool) -> JobResult {
        let approval = {
            let db = self.state.db.lock().unwrap();
            gate::approve_action(&db, &self.observed_id, kind, undo, self.p3.kill.is_engaged())
        };
        match approval {
            Ok(a) => match self.p3.publish.submit_and_wait(a, self.p3.publish.keep_alive(&self.observed_id)).await {
                Ok(r) => r,
                Err(_) => JobResult { ok: false, message: Some("the publish worker stopped".into()), published_post_id: None },
            },
            Err(e) => JobResult { ok: false, message: Some(e.to_string()), published_post_id: None },
        }
    }
}

/// Runs the repeatable live check on a post the user names and stores the report with the selector version.
#[tauri::command]
pub async fn checklist_run(app: AppHandle, state: State<'_, AppState>, p3: State<'_, Phase3>, post_url: String) -> AppResult<super::checklist::ChecklistReport> {
    let (handle, post_id) = super::checklist::parse_post_url(&post_url)?;
    crate::commands::ensure_publish_browser_ready(&state).await?;
    let observed_id = {
        let db = state.db.lock().unwrap();
        prepo::ensure_observed(&db, &state.profile_id, &handle, &post_id)?
    };
    let toggler = LiveToggler { app, state: &state, p3: &p3, observed_id, handle, post_id };
    let items = super::checklist::run(&toggler).await;
    super::checklist::save(&state.db.lock().unwrap(), &state.profile_id, &post_url, &items)
}

#[tauri::command]
pub fn checklist_reports(state: State<'_, AppState>) -> AppResult<Vec<super::checklist::ChecklistReport>> {
    super::checklist::list(&state.db.lock().unwrap(), &state.profile_id, 20)
}
