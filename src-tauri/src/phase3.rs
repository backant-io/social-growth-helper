//! Shared runtime for Phase 3 features: kill switch, completion provider slot, scout run slot, publish
//! queue, the Tauri event sink with OS notifications, tray, and screenshot retention.

use crate::browser::health::BrowserState;
use crate::completion::{CompletionProvider, UnconfiguredProvider};
use crate::control::{EventSink, KillSwitch, StopSignal};
use crate::error::{AppError, AppResult};
use crate::llm::fallback::ModelProblem;
use crate::llm::TaskType;
use crate::publish::queue::PublishQueue;
use crate::publish::thread::Threads;
use crate::state::AppState;
use crate::storage::repo::{get_setting, set_setting};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use tauri::{AppHandle, Emitter, Manager, State};

pub const KILL_KEY: &str = "kill_switch";
pub const SHOT_RETENTION_DAYS: u64 = 30;

pub struct RunningScout {
    pub session_id: String,
    pub stop: Arc<StopSignal>,
    pub pause: Arc<AtomicBool>,
    pub done: tokio::sync::watch::Receiver<bool>,
}

pub struct Phase3 {
    pub kill: Arc<KillSwitch>,
    completion: RwLock<Arc<dyn CompletionProvider>>,
    pub scout: Mutex<Option<RunningScout>>,
    pub publish: PublishQueue,
    pub threads: Threads,
    publish_start: tokio::sync::Mutex<()>,
    clicks_waiting: tokio::sync::watch::Sender<usize>,
    notify_targets: Mutex<NotifyTargets>,
    next_notify_id: AtomicI32,
}

pub struct SearchTurn<'a> {
    _turn: tokio::sync::MutexGuard<'a, ()>,
    clicks_waiting: tokio::sync::watch::Receiver<usize>,
}

impl SearchTurn<'_> {
    pub fn is_wanted_by_a_click(&self) -> bool {
        *self.clicks_waiting.borrow() > 0
    }

    pub async fn until_a_click_waits<T>(&self, look: impl std::future::Future<Output = T>) -> Option<T> {
        let mut clicks_waiting = self.clicks_waiting.clone();
        tokio::select! {
            biased;
            _ = clicks_waiting.wait_for(|n| *n > 0) => None,
            found = look => Some(found),
        }
    }
}

struct WaitingClick<'a>(&'a tokio::sync::watch::Sender<usize>);

impl<'a> WaitingClick<'a> {
    fn start(clicks: &'a tokio::sync::watch::Sender<usize>) -> Self {
        clicks.send_modify(|n| *n += 1);
        Self(clicks)
    }
}

impl Drop for WaitingClick<'_> {
    fn drop(&mut self) {
        self.0.send_modify(|n| *n -= 1);
    }
}

/// Which app section each shown OS notification points at, so a click can open the relevant one.
#[derive(Default)]
struct NotifyTargets {
    by_id: HashMap<i32, &'static str>,
    last: Option<&'static str>,
}

const MAX_TRACKED_NOTIFICATIONS: usize = 64;

/// Section to open when a notification of this kind is clicked (SHL-09).
pub fn notification_section(kind: &str) -> &'static str {
    match kind {
        "scout_done" => "scout",
        "first_hour" => "inbox",
        crate::creator::reminder::NOTICE_KIND => "queue",
        _ => "activity",
    }
}

impl Phase3 {
    pub fn new(kill_engaged: bool) -> Self {
        Self {
            kill: Arc::new(KillSwitch::new(kill_engaged)),
            completion: RwLock::new(Arc::new(UnconfiguredProvider)),
            scout: Mutex::new(None),
            publish: PublishQueue::new(),
            threads: Threads::default(),
            publish_start: tokio::sync::Mutex::new(()),
            clicks_waiting: tokio::sync::watch::Sender::new(0),
            notify_targets: Mutex::new(NotifyTargets::default()),
            next_notify_id: AtomicI32::new(1),
        }
    }

    pub async fn wait_for_publish_turn(&self) -> tokio::sync::MutexGuard<'_, ()> {
        let waiting = WaitingClick::start(&self.clicks_waiting);
        let turn = self.publish_start.lock().await;
        drop(waiting);
        self.publish.wait_idle().await;
        turn
    }

    pub fn try_search_turn(&self) -> Option<SearchTurn<'_>> {
        let turn = self.publish_start.try_lock().ok()?;
        (self.publish.pending() == 0).then(|| SearchTurn { _turn: turn, clicks_waiting: self.clicks_waiting.subscribe() })
    }

    /// Reserves an id for a notification about to be shown and remembers where a click on it should go.
    pub fn track_notification(&self, kind: &str) -> i32 {
        let id = self.next_notify_id.fetch_add(1, Ordering::SeqCst);
        let section = notification_section(kind);
        let mut t = self.notify_targets.lock().unwrap();
        if t.by_id.len() >= MAX_TRACKED_NOTIFICATIONS {
            t.by_id.clear();
        }
        t.by_id.insert(id, section);
        t.last = Some(section);
        id
    }

    /// The section for a clicked notification. Some platforms do not report which notification was
    /// clicked, so the most recent one is used then.
    pub fn clicked_section(&self, id: Option<i32>) -> &'static str {
        let t = self.notify_targets.lock().unwrap();
        id.and_then(|i| t.by_id.get(&i).copied()).or(t.last).unwrap_or("scout")
    }

    pub fn completion(&self) -> Arc<dyn CompletionProvider> {
        self.completion.read().unwrap().clone()
    }

    /// Phase 2 installs its `LlmRouter` here.
    pub fn set_completion(&self, p: Arc<dyn CompletionProvider>) {
        *self.completion.write().unwrap() = p;
    }
}

pub fn load_kill_state(conn: &rusqlite::Connection) -> bool {
    get_setting(conn, KILL_KEY).ok().flatten().as_deref() == Some("1")
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct NotificationSettings {
    pub enabled: bool,
    pub scout_done: bool,
    pub publish_done: bool,
    pub publish_failed: bool,
    pub attention: bool,
    pub queue_due: bool,
}

impl Default for NotificationSettings {
    fn default() -> Self {
        Self { enabled: true, scout_done: true, publish_done: true, publish_failed: true, attention: true, queue_due: true }
    }
}

const NOTIFY_KEY: &str = "notification_settings";

pub fn get_notification_settings(conn: &rusqlite::Connection) -> AppResult<NotificationSettings> {
    Ok(get_setting(conn, NOTIFY_KEY)?.and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default())
}

pub fn should_notify(s: &NotificationSettings, kind: &str) -> bool {
    s.enabled
        && match kind {
            "scout_done" => s.scout_done,
            "publish_done" => s.publish_done,
            "publish_failed" => s.publish_failed,
            "attention" => s.attention,
            crate::creator::reminder::NOTICE_KIND => s.queue_due,
            // Off unless the user turned on First hour notifications in Growth settings.
            "first_hour" => true,
            _ => false,
        }
}

/// Forwards job events to the webview. `notify` events additionally raise an OS notification when the user
/// has not turned that kind off.
pub struct TauriSink(pub AppHandle);

impl EventSink for TauriSink {
    fn emit(&self, event: &str, payload: Value) {
        if event == "notify" {
            let kind = payload.get("kind").and_then(|k| k.as_str()).unwrap_or("");
            let allowed = {
                let state = self.0.state::<AppState>();
                let db = state.db.lock().unwrap();
                get_notification_settings(&db).map(|s| should_notify(&s, kind)).unwrap_or(false)
            };
            if allowed {
                use tauri_plugin_notification::NotificationExt;
                let title = payload.get("title").and_then(|t| t.as_str()).unwrap_or("Social Growth Helper");
                let body = payload.get("body").and_then(|t| t.as_str()).unwrap_or("");
                let id = self.0.state::<Phase3>().track_notification(kind);
                let _ = self.0.notification().builder().id(id).title(title).body(body).show();
            }
        }
        if event == "browser:halt" {
            let state = self.0.state::<AppState>();
            let kind = payload.get("state").and_then(|s| s.as_str()).and_then(BrowserState::parse);
            let source = payload.get("source").and_then(|s| s.as_str()).unwrap_or("");
            if let Some(kind) = kind {
                state.browser_health.record_halt(kind, source);
            }
        }
        if event == "scout:finished" {
            let s = &payload["summary"];
            let counts = format!("{} posts scanned, {} added to the queue.", s["scanned"], s["queued"]);
            let body = s["why"]["message"].as_str().map_or(counts, str::to_string);
            self.emit("notify", serde_json::json!({ "kind": "scout_done", "title": "Scout finished", "body": body }));
        }
        let _ = self.0.emit(event, payload);
        if event.starts_with("scout:") || event == "publish:update" {
            crate::tray::refresh_all(&self.0);
        }
    }
}

/// Brings the main window to the front and opens the section a clicked notification refers to.
pub fn focus_for_notification(app: &AppHandle, notification_id: Option<i32>) {
    let section = app.state::<Phase3>().clicked_section(notification_id);
    crate::tray::show_main(app);
    let _ = app.emit("nav:go", section);
}

/// Registers the click-to-focus handler on OS notifications (SHL-09).
pub fn install_notification_click_handler(app: &AppHandle) {
    use tauri_plugin_notification::NotificationExt;
    let handle = app.clone();
    let res = app.notification().on_action(move |performed| {
        if performed.action_id() == "tap" {
            focus_for_notification(&handle, performed.notification().map(|n| n.id()));
        }
    });
    if let Err(e) = res {
        log::warn!("notification click handler unavailable: {e}");
    }
}

pub fn set_kill(app: &AppHandle, engaged: bool) -> AppResult<()> {
    let state = app.state::<AppState>();
    let p3 = app.state::<Phase3>();
    {
        let db = state.db.lock().unwrap();
        set_setting(&db, KILL_KEY, if engaged { "1" } else { "0" })?;
    }
    if engaged {
        p3.kill.engage();
        crate::scout::commands::request_scout_stop(&p3);
    } else {
        p3.kill.release();
    }
    let _ = app.emit("kill:changed", engaged);
    crate::tray::refresh_all(app);
    Ok(())
}

#[tauri::command]
pub fn get_kill_switch(p3: State<'_, Phase3>) -> bool {
    p3.kill.is_engaged()
}

#[tauri::command]
pub fn set_kill_switch(app: AppHandle, engaged: bool) -> AppResult<bool> {
    set_kill(&app, engaged)?;
    Ok(engaged)
}

#[tauri::command]
pub fn get_notifications(state: State<'_, AppState>) -> AppResult<NotificationSettings> {
    get_notification_settings(&state.db.lock().unwrap())
}

#[tauri::command]
pub fn set_notifications(state: State<'_, AppState>, settings: NotificationSettings) -> AppResult<NotificationSettings> {
    set_setting(&state.db.lock().unwrap(), NOTIFY_KEY, &serde_json::to_string(&settings).map_err(|e| AppError::Other(e.to_string()))?)?;
    Ok(settings)
}

#[derive(Serialize)]
pub struct CompletionStatus {
    pub scoring: bool,
    pub drafting: bool,
    pub browser_navigation: bool,
    pub drafting_problem: Option<ModelProblem>,
    pub scoring_problem: Option<ModelProblem>,
}

#[tauri::command]
pub fn completion_status(p3: State<'_, Phase3>) -> CompletionStatus {
    use crate::completion::TaskSlot;
    let c = p3.completion();
    CompletionStatus {
        scoring: c.is_configured(TaskSlot::PostScoring),
        drafting: c.is_configured(TaskSlot::ReplyDrafting),
        browser_navigation: c.is_configured(TaskSlot::BrowserNavigation),
        drafting_problem: c.problem(TaskSlot::ReplyDrafting),
        scoring_problem: c.problem(TaskSlot::PostScoring),
    }
}

#[tauri::command]
pub fn llm_task_problem(state: State<'_, AppState>, task_type: TaskType) -> AppResult<Option<ModelProblem>> {
    state.llm_router.problem(&state.db.lock().unwrap(), task_type)
}

const RETENTION_KEY: &str = "retention_days";
pub const MAX_WATCHLIST: usize = 50;

pub fn retention_days(conn: &rusqlite::Connection) -> u64 {
    get_setting(conn, RETENTION_KEY).ok().flatten().and_then(|v| v.parse().ok()).filter(|d| (1..=365).contains(d)).unwrap_or(SHOT_RETENTION_DAYS)
}

/// Removes audit screenshots and post thumbnails past the retention window (SEC-08).
pub fn purge_media(data_dir: &Path, days: u64) -> usize {
    ["audit-shots", "thumbs"].iter().map(|d| purge_old_files(&data_dir.join(d), days)).sum()
}

#[tauri::command]
pub fn retention_get(state: State<'_, AppState>) -> u64 {
    retention_days(&state.db.lock().unwrap())
}

#[tauri::command]
pub fn retention_set(state: State<'_, AppState>, days: u64) -> AppResult<u64> {
    if !(1..=365).contains(&days) {
        return Err(AppError::Validation("retention must be between 1 and 365 days".into()));
    }
    set_setting(&state.db.lock().unwrap(), RETENTION_KEY, &days.to_string())?;
    purge_media(&state.paths.data_dir, days);
    Ok(days)
}

pub fn get_watchlist(conn: &rusqlite::Connection) -> Vec<String> {
    let mut all: Vec<String> = vec![];
    if let Ok(mut st) = conn.prepare("SELECT handle FROM creator_watchlist ORDER BY added_at") {
        if let Ok(rows) = st.query_map([], |r| r.get::<_, String>(0)) {
            all.extend(rows.flatten());
        }
    }
    clean_handles(&all)
}

/// Normalizes handles: strips `@`, keeps valid X handles (1-15 of letters, digits, underscore), unique.
pub fn clean_handles(raw: &[String]) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for h in raw {
        let h = h.trim().trim_start_matches('@').to_string();
        let ok = (1..=15).contains(&h.len()) && h.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
        if ok && !out.iter().any(|o| o.eq_ignore_ascii_case(&h)) {
            out.push(h);
        }
    }
    out.truncate(MAX_WATCHLIST);
    out
}

#[tauri::command]
pub fn activity_list(state: State<'_, AppState>, limit: Option<i64>) -> AppResult<Vec<crate::activity::ActivityEntry>> {
    crate::activity::list(&state.db.lock().unwrap(), &state.profile_id, limit.unwrap_or(200))
}

/// Deletes audit screenshots older than `days` (SEC retention). Returns how many files were removed.
pub fn purge_old_files(dir: &Path, days: u64) -> usize {
    let Ok(rd) = std::fs::read_dir(dir) else { return 0 };
    let cutoff = std::time::SystemTime::now() - std::time::Duration::from_secs(days * 86_400);
    rd.filter_map(|e| e.ok())
        .filter(|e| e.metadata().and_then(|m| m.modified()).map(|t| t < cutoff).unwrap_or(false))
        .filter(|e| std::fs::remove_file(e.path()).is_ok())
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn notification_clicks_open_the_relevant_section() {
        assert_eq!(notification_section("scout_done"), "scout");
        assert_eq!(notification_section("publish_failed"), "activity");
        assert_eq!(notification_section("publish_done"), "activity");
        assert_eq!(notification_section("attention"), "activity");
        assert_eq!(notification_section("first_hour"), "inbox");
        assert_eq!(notification_section("queue_due"), "queue");
        let p3 = Phase3::new(false);
        assert_eq!(p3.clicked_section(None), "scout", "no notification shown yet");
        let a = p3.track_notification("scout_done");
        let b = p3.track_notification("publish_failed");
        assert_ne!(a, b);
        assert_eq!(p3.clicked_section(Some(a)), "scout");
        assert_eq!(p3.clicked_section(Some(b)), "activity");
        assert_eq!(p3.clicked_section(Some(9999)), "activity", "unknown ids fall back to the latest notification");
        assert_eq!(p3.clicked_section(None), "activity");
    }

    #[test]
    fn notification_toggles_apply_per_kind() {
        let mut s = NotificationSettings::default();
        assert!(should_notify(&s, "publish_failed"));
        s.publish_failed = false;
        assert!(!should_notify(&s, "publish_failed"));
        assert!(!should_notify(&s, "unknown"));
        s.enabled = false;
        assert!(!should_notify(&s, "scout_done"));
    }

    #[test]
    fn a_new_kind_of_notification_keeps_the_choices_that_the_user_made_before_it() {
        let (conn, _) = crate::drafts::repo::testutil::db();
        set_setting(&conn, NOTIFY_KEY, r#"{"enabled":true,"scout_done":false,"publish_done":true,"publish_failed":true,"attention":true}"#).unwrap();
        let s = get_notification_settings(&conn).unwrap();
        assert!(!should_notify(&s, "scout_done") && should_notify(&s, "queue_due"));
    }

    #[test]
    fn retention_defaults_and_bounds_and_watchlist_is_cleaned() {
        let (conn, _) = crate::drafts::repo::testutil::db();
        assert_eq!(retention_days(&conn), 30);
        set_setting(&conn, RETENTION_KEY, "7").unwrap();
        assert_eq!(retention_days(&conn), 7);
        set_setting(&conn, RETENTION_KEY, "9999").unwrap();
        assert_eq!(retention_days(&conn), 30, "out of range falls back to the default");
        let raw: Vec<String> = ["@naval", "naval", " paulg ", "bad handle", "", "waytoolonghandle_123"].iter().map(|s| s.to_string()).collect();
        assert_eq!(clean_handles(&raw), vec!["naval", "paulg"]);
    }

    #[test]
    fn an_upgrade_moves_the_handles_from_settings_to_the_one_watchlist() {
        use crate::storage::{migrate, MIGRATIONS};
        let mut conn = rusqlite::Connection::open_in_memory().unwrap();
        let before = MIGRATIONS.iter().position(|m| m.name == "one_watchlist").unwrap();
        migrate(&mut conn, &MIGRATIONS[..before], None).unwrap();
        let profile = crate::storage::repo::ensure_default_profile(&conn, "/tmp/p").unwrap();
        crate::formats::repo::add_watch(&conn, &profile, "Alice_Demo", Some(4_000)).unwrap();
        set_setting(&conn, "scout_watchlist", r#"["alice_demo","bob_demo","Bob_Demo","not a handle","",7]"#).unwrap();
        migrate(&mut conn, MIGRATIONS, None).unwrap();
        let handles: Vec<String> = get_watchlist(&conn).iter().map(|h| h.to_lowercase()).collect();
        assert_eq!(handles, ["alice_demo", "bob_demo"]);
        let shown = crate::formats::repo::list_watch(&conn, &profile).unwrap();
        assert_eq!((shown.len(), shown[0].followers), (2, Some(4_000)), "Discover shows the list that Scout reads");
        assert_eq!(get_setting(&conn, "scout_watchlist").unwrap(), None);
    }

    #[test]
    fn purge_media_covers_screenshots_and_thumbnails() {
        let d = tempdir().unwrap();
        for sub in ["audit-shots", "thumbs"] {
            std::fs::create_dir_all(d.path().join(sub)).unwrap();
            let f = d.path().join(sub).join("a.png");
            std::fs::write(&f, b"x").unwrap();
            std::fs::File::options().write(true).open(&f).unwrap().set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(10 * 86_400)).unwrap();
        }
        assert_eq!(purge_media(d.path(), 30), 0);
        assert_eq!(purge_media(d.path(), 7), 2);
    }

    #[test]
    fn purge_removes_only_old_files() {
        let d = tempdir().unwrap();
        let old = d.path().join("old.png");
        let new = d.path().join("new.png");
        std::fs::write(&old, b"x").unwrap();
        std::fs::write(&new, b"x").unwrap();
        let f = std::fs::File::options().write(true).open(&old).unwrap();
        f.set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(40 * 86_400)).unwrap();
        assert_eq!(purge_old_files(d.path(), SHOT_RETENTION_DAYS), 1);
        assert!(!old.exists() && new.exists());
    }

    #[test]
    fn kill_state_defaults_off_and_completion_is_swappable() {
        let (conn, _) = crate::drafts::repo::testutil::db();
        assert!(!load_kill_state(&conn));
        set_setting(&conn, KILL_KEY, "1").unwrap();
        assert!(load_kill_state(&conn));
        let p = Phase3::new(false);
        assert!(!p.completion().is_configured(crate::completion::TaskSlot::PostScoring));
        p.set_completion(Arc::new(crate::completion::ScriptedProvider::new(vec![])));
        assert!(p.completion().is_configured(crate::completion::TaskSlot::PostScoring));
    }
}
