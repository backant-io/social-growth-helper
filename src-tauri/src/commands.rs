use crate::browser::compat::{self, VersionCheck, VersionPolicy};
use crate::browser::health::BrowserStatus;
use crate::browser::discovery::{self, BrowserInstall, BrowserKind};
use crate::browser::display::{self, DisplayServer};
use crate::browser::managed;
use crate::browser::service::{VisibleTweet, X_HOME_URL};
use crate::browser::x_login::{self, NEED_X_LOGIN, X_LOGIN_URL};
use crate::browser::{ChromeLaunchConfig, WindowBounds};
use crate::diagnostics::{self, DiagnosticsInput};
use crate::error::{AppError, AppResult};
use crate::layout::{self, LayoutPlan, WindowLayout, WorkArea};
use crate::lifecycle::{decide_quit, QuitDecision};
use crate::llm::catalog::{self, ModelInfo};
use crate::llm::prompts::{self, PromptTemplate};
use crate::llm::providers::anthropic_api::AnthropicApiProvider;
use crate::llm::providers::claude_cli::{self, ClaudeCliDetection, PERSONAL_USE_NOTICE};
use crate::llm::providers::xai_api::XaiApiProvider;
use crate::llm::providers::xai_oauth::{self, DevicePollOutcome, XaiDeviceChallenge};
use crate::llm::repo::{
    self as llm_repo, ProviderAccount, ProviderAccountConfig, TaskModelRoute, TaskModelRoutePatch,
    UsageDashboard,
};
use crate::llm::{BillingLane, ProviderHealth, ProviderStatus, ProviderType, TaskType};
use crate::onboarding::{self, OnboardingStatus, RulesNotice, RulesStatus};
use crate::secrets::SecretsStatus;
use crate::state::AppState;
use crate::storage::{self, repo};
use crate::style::bench::{self, StyleBenchInput, StyleBenchResult};
use crate::style::repo as style_repo;
use crate::style::{
    ExampleKind, ImportCandidate, RetrievedExample, StyleExample, StyleExampleInput, StyleGuide,
    StyleGuideInput,
};
use crate::util::now_rfc3339;
use serde::Serialize;
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, State, WebviewWindow};

const BROWSER_PATH_KEY: &str = "browser_path_override";

#[derive(Serialize)]
pub struct AppInfo {
    pub version: String,
    pub data_dir: String,
    pub db_path: String,
    pub schema_version: u32,
    pub platform: String,
    pub arch: String,
}

#[tauri::command]
pub fn get_app_info(state: State<'_, AppState>) -> AppResult<AppInfo> {
    let db = state.db.lock().unwrap();
    Ok(AppInfo {
        version: env!("CARGO_PKG_VERSION").to_string(),
        data_dir: state.paths.data_dir.display().to_string(),
        db_path: state.paths.db_path.display().to_string(),
        schema_version: storage::user_version(&db)?,
        platform: std::env::consts::OS.to_string(),
        arch: std::env::consts::ARCH.to_string(),
    })
}

/// Accepts only plain http(s) links, so nothing the page can do turns this into a way to run a program.
pub fn external_url(raw: &str) -> AppResult<String> {
    let url = raw.trim();
    let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://"));
    let ok = rest.is_some_and(|r| !r.is_empty() && !r.starts_with('/'))
        && url.chars().all(|c| c.is_ascii_graphic() && !matches!(c, '"' | '\'' | '<' | '>' | '`' | '\\' | '^' | '{' | '}' | '|'));
    if ok {
        Ok(url.to_string())
    } else {
        Err(AppError::Validation("that is not a web link the app can open".into()))
    }
}

/// Opens a link in the system browser. Links in the app window do nothing on their own, so the UI routes
/// every external link (such as "View on X") through here.
#[tauri::command]
pub fn open_external(url: String) -> AppResult<()> {
    let url = external_url(&url)?;
    let mut cmd = if cfg!(target_os = "macos") {
        let mut c = std::process::Command::new("open");
        c.arg(&url);
        c
    } else if cfg!(target_os = "windows") {
        let mut c = std::process::Command::new("rundll32");
        c.arg("url.dll,FileProtocolHandler").arg(&url);
        c
    } else {
        let mut c = std::process::Command::new("xdg-open");
        c.arg(&url);
        c
    };
    cmd.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    cmd.spawn().map(|_| ()).map_err(|e| AppError::Other(format!("could not open your browser: {e}")))
}

/// Reduces a post link to its canonical permalink, `https://x.com/{handle}/status/{id}` (`/i/status/{id}` when
/// there is no handle). Anything that is not a post on X is refused, so the managed window can only be sent to posts.
pub fn x_post_permalink(raw: &str) -> AppResult<String> {
    let bad = || AppError::Validation("that is not a link to a post on X".into());
    let rest = raw.trim().strip_prefix("https://").ok_or_else(bad)?;
    let (host, path) = rest.split_once('/').ok_or_else(bad)?;
    if !matches!(host.to_ascii_lowercase().as_str(), "x.com" | "www.x.com" | "twitter.com" | "www.twitter.com" | "mobile.twitter.com") {
        return Err(bad());
    }
    let path = path.split(['?', '#']).next().unwrap_or("");
    let mut parts = path.split('/');
    let (who, status, id) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""), parts.next().unwrap_or(""));
    let who_ok = who == "i" || (!who.is_empty() && who.len() <= 15 && who.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'));
    if !who_ok || status != "status" || id.is_empty() || id.len() > 25 || !id.chars().all(|c| c.is_ascii_digit()) {
        return Err(bad());
    }
    Ok(format!("https://x.com/{who}/status/{id}"))
}

/// Shows a post inside the app's managed X window (the same Chrome profile and login Scout uses) instead of the
/// system browser. Starts or attaches that window the way Scout does, loads the permalink and raises the window.
/// It does not touch a running Scout session. Without a usable X login it opens the login page and asks calmly.
#[tauri::command]
pub async fn open_post_in_x(app: AppHandle, state: State<'_, AppState>, url: String) -> AppResult<()> {
    let url = x_post_permalink(&url)?;
    require_usable_x_login(&app, &state).await?;
    ensure_x_browser_open(&app, &state).await?;
    state.browser.navigate(&url).await?;
    state.browser.bring_to_front().await?;
    Ok(())
}

#[tauri::command]
pub fn get_onboarding_status(state: State<'_, AppState>) -> AppResult<OnboardingStatus> {
    let db = state.db.lock().unwrap();
    onboarding::status(&db, &state.profile_id)
}

#[tauri::command]
pub fn get_rules_notice() -> RulesNotice {
    onboarding::notice()
}

#[tauri::command]
pub fn acknowledge_rules(state: State<'_, AppState>, version: u32, confirmed: bool) -> AppResult<RulesStatus> {
    let db = state.db.lock().unwrap();
    onboarding::acknowledge(&db, version, confirmed)
}

#[tauri::command]
pub fn complete_tour(state: State<'_, AppState>) -> AppResult<()> {
    let db = state.db.lock().unwrap();
    onboarding::mark_tour_completed(&db)
}

#[tauri::command]
pub fn get_preferences(state: State<'_, AppState>) -> AppResult<repo::Preferences> {
    let db = state.db.lock().unwrap();
    Ok(repo::get_preferences(&db, &state.profile_id)?.unwrap_or_default())
}

#[tauri::command]
pub fn save_preferences(state: State<'_, AppState>, preferences: repo::Preferences) -> AppResult<repo::Preferences> {
    let db = state.db.lock().unwrap();
    repo::save_preferences(&db, &state.profile_id, preferences)
}

#[tauri::command]
pub fn secrets_status(state: State<'_, AppState>) -> SecretsStatus {
    state.secrets.status()
}

fn configured_browser_path(state: &AppState) -> AppResult<Option<PathBuf>> {
    let db = state.db.lock().unwrap();
    Ok(repo::get_setting(&db, BROWSER_PATH_KEY)?.map(PathBuf::from))
}

fn version_policy_for(install: &BrowserInstall) -> VersionPolicy {
    if install.from_override || install.kind != BrowserKind::Managed {
        VersionPolicy::External
    } else {
        VersionPolicy::Managed
    }
}

/// Prefer the Settings override; otherwise the app-owned Chrome for Testing under Application Support.
async fn resolve_browser(state: &AppState) -> AppResult<BrowserInstall> {
    let override_path = configured_browser_path(state)?;
    if let Some(path) = override_path {
        return Ok(discovery::discover_system(Some(&path))?);
    }
    let idle = !state.browser.is_running().await && !state.publish_browser.is_running().await && !state.scout_browser.is_running().await;
    if idle {
        let _ = managed::activate_staging_if_ready(&state.paths.managed_chrome_dir).await;
    }
    Ok(managed::ensure_installed(&state.http, &state.paths.managed_chrome_dir).await?)
}

fn peek_browser(state: &AppState) -> Result<BrowserInstall, crate::browser::BrowserError> {
    let override_path = configured_browser_path(state).ok().flatten();
    if let Some(path) = override_path {
        return discovery::discover_system(Some(&path));
    }
    managed::resolve_install(&state.paths.managed_chrome_dir).ok_or_else(|| {
        crate::browser::BrowserError::BinaryNotFound(
            "Managed Chrome for Testing is not installed yet; it downloads on first open or shortly after launch.".into(),
        )
    })
}

#[derive(Serialize)]
pub struct BrowserInfo {
    pub install: Option<BrowserInstall>,
    pub problem: Option<String>,
    pub override_path: Option<String>,
    pub running: bool,
    pub version_check: Option<VersionCheck>,
    pub display_server: DisplayServer,
    pub placement_hint: Option<String>,
    /// Managed `x-default` has an `auth_token` Chrome for Testing can read (Network/Cookies path on macOS).
    pub x_logged_in: bool,
}

#[tauri::command]
pub async fn browser_info(state: State<'_, AppState>) -> AppResult<BrowserInfo> {
    let override_path = configured_browser_path(&state)?;
    let (install, problem) = match peek_browser(&state) {
        Ok(i) => (Some(i), None),
        Err(e) => (None, Some(e.to_string())),
    };
    let version_check = match &install {
        Some(i) => {
            let path = i.path.clone();
            let policy = version_policy_for(i);
            tokio::task::spawn_blocking(move || compat::check_binary_with_policy(&path, policy))
                .await
                .ok()
        }
        None => None,
    };
    let display_server = display::detect_system();
    let x_logged_in = x_login_is_usable(&state).await;
    Ok(BrowserInfo {
        install,
        problem,
        override_path: override_path.map(|p| p.display().to_string()),
        running: state.browser.is_running().await,
        version_check,
        display_server,
        placement_hint: display_server.placement_hint().map(str::to_string),
        x_logged_in,
    })
}

#[tauri::command]
pub fn set_browser_path(state: State<'_, AppState>, path: Option<String>) -> AppResult<()> {
    let db = state.db.lock().unwrap();
    match path.as_deref().map(str::trim).filter(|p| !p.is_empty()) {
        Some(p) => {
            discovery::discover_system(Some(Path::new(p)))?;
            repo::set_setting(&db, BROWSER_PATH_KEY, p)
        }
        None => repo::delete_setting(&db, BROWSER_PATH_KEY),
    }
}

/// Ensures the visible X Chrome window (used for login and Scout browsing) is open.
pub async fn ensure_x_browser_open(app: &AppHandle, state: &AppState) -> AppResult<bool> {
    ensure_x_browser_open_at(app, state, X_HOME_URL).await
}

/// Opens the managed X window at `start_url` when it is closed. Returns whether a new window was launched.
pub async fn ensure_x_browser_open_at(app: &AppHandle, state: &AppState, start_url: &str) -> AppResult<bool> {
    {
        let db = state.db.lock().unwrap();
        onboarding::require_acknowledged(&db)?;
    }
    if state.browser.is_running().await {
        state.browser_health.set_expected_open(true);
        return Ok(false);
    }
    let install = resolve_browser(state).await?;
    let cfg = ChromeLaunchConfig {
        binary_path: install.path,
        profile_dir: state.paths.browser_profile_dir.clone(),
        start_url: start_url.to_string(),
        width: 560,
        height: 900,
        invisible: false,
    };
    let launched = state.browser.launch(cfg).await?;
    state.browser_health.set_expected_open(true);
    if launched {
        if let Err(e) = arrange_windows(app, state, true).await {
            log::warn!("restoring window layout: {e}");
        }
    }
    Ok(launched)
}

/// Whether the managed X profile has a login Chrome for Testing can use (live CDP cookies, or
/// Network/Cookies `auth_token` on macOS/Windows / Default/Cookies on Linux).
pub async fn x_login_is_usable(state: &AppState) -> bool {
    if state.browser.is_running().await {
        if let Ok(cookies) = state.browser.export_cookies().await {
            return x_login::cookies_have_x_auth_token(&cookies);
        }
        return false;
    }
    x_login::profile_has_usable_x_login(&state.paths.browser_profile_dir)
}

/// Opens the managed X window on the login page (or raises it there) so the user can sign in once.
pub async fn open_x_for_login(app: &AppHandle, state: &AppState) -> AppResult<()> {
    let launched = ensure_x_browser_open_at(app, state, X_LOGIN_URL).await?;
    if !launched {
        state.browser.navigate(X_LOGIN_URL).await?;
        state.browser.bring_to_front().await?;
    }
    Ok(())
}

/// Blocks Scout / View on X until the managed profile has a usable X login. Runs `open_login` first when not.
pub async fn refuse_without_x_login<F, Fut>(state: &AppState, open_login: F) -> AppResult<()>
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future<Output = AppResult<()>>,
{
    if x_login_is_usable(state).await {
        return Ok(());
    }
    open_login().await?;
    Err(AppError::Validation(NEED_X_LOGIN.into()))
}

/// Blocks Scout / View on X until the managed profile has a usable X login. Opens the login window first.
pub async fn require_usable_x_login(app: &AppHandle, state: &AppState) -> AppResult<()> {
    refuse_without_x_login(state, || open_x_for_login(app, state)).await
}

fn copy_dir_skipping_locks(src: &Path, dst: &Path) -> std::io::Result<()> {
    if !src.exists() {
        return Ok(());
    }
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if name_str.starts_with("Singleton") || name_str == "LOCK" || name_str.ends_with(".lock") {
            continue;
        }
        let from = entry.path();
        let to = dst.join(&name);
        if from.is_dir() {
            copy_dir_skipping_locks(&from, &to)?;
        } else {
            let _ = std::fs::copy(&from, &to);
        }
    }
    Ok(())
}

fn file_mtime(p: &Path) -> Option<std::time::SystemTime> {
    std::fs::metadata(p).ok()?.modified().ok()
}

/// Cookie database path relative to a profile root. Chrome on macOS and Windows keeps it in `Default/Network/`
/// (network data migration); Linux still uses `Default/Cookies`.
fn cookie_db_rel(profile: &Path) -> PathBuf {
    let network = Path::new("Default").join("Network").join("Cookies");
    if profile.join(&network).is_file() {
        network
    } else {
        Path::new("Default").join("Cookies")
    }
}

/// Records which `x-default` cookie database a seeded profile was copied from. The seeded browser rewrites its own
/// cookie file constantly, so comparing the two files' mtimes cannot tell whether the login changed since.
const COOKIE_SEED_MARKER: &str = ".sgh-cookie-seed";

fn mtime_stamp(p: &Path) -> Option<String> {
    let t = file_mtime(p)?.duration_since(std::time::UNIX_EPOCH).ok()?;
    Some(t.as_nanos().to_string())
}

/// Whether `dst_profile` lacks the cookies of `src_profile` or was seeded from an older copy of them.
fn profile_seed_stale(src_profile: &Path, dst_profile: &Path) -> bool {
    let cookies_rel = cookie_db_rel(src_profile);
    if !dst_profile.join(&cookies_rel).exists() {
        return true;
    }
    let Some(stamp) = mtime_stamp(&src_profile.join(&cookies_rel)) else { return false };
    std::fs::read_to_string(dst_profile.join(COOKIE_SEED_MARKER)).ok().as_deref() != Some(stamp.as_str())
}

fn sync_profile_state_if_newer(src_profile: &Path, dst_profile: &Path) -> bool {
    if !src_profile.exists() || !profile_seed_stale(src_profile, dst_profile) {
        return false;
    }
    let cookies_rel = cookie_db_rel(src_profile);
    let dst_cookies = dst_profile.join(&cookies_rel);
    let _ = std::fs::create_dir_all(dst_profile.join("Default"));
    for root_file in ["Local State"] {
        let s = src_profile.join(root_file);
        if s.is_file() {
            let _ = std::fs::copy(&s, dst_profile.join(root_file));
        }
    }
    if let Some(dir) = dst_cookies.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let journal_rel = cookies_rel.with_file_name("Cookies-journal");
    for rel in [cookies_rel.as_path(), journal_rel.as_path(), Path::new("Default/Preferences")] {
        let s = src_profile.join(rel);
        if s.is_file() {
            let _ = std::fs::copy(&s, dst_profile.join(rel));
        }
    }
    for def_dir in ["Local Storage", "Session Storage"] {
        let _ = copy_dir_skipping_locks(&src_profile.join("Default").join(def_dir), &dst_profile.join("Default").join(def_dir));
    }
    if let Some(stamp) = mtime_stamp(&src_profile.join(&cookies_rel)) {
        let _ = std::fs::write(dst_profile.join(COOKIE_SEED_MARKER), stamp);
    }
    true
}

/// Ensures the separate invisible reply/publish Chrome instance is running and shares cookies/session
/// state with the visible X browser profile (`x-default`).
pub async fn ensure_publish_browser_ready(state: &AppState) -> AppResult<()> {
    {
        let db = state.db.lock().unwrap();
        onboarding::require_acknowledged(&db)?;
    }
    let install = resolve_browser(state).await?;
    let scout_running = state.browser.is_running().await;

    if scout_running {
        let cookies = state.browser.export_cookies().await.unwrap_or_default();
        if !state.publish_browser.is_running().await {
            sync_profile_state_if_newer(&state.paths.browser_profile_dir, &state.paths.publish_browser_profile_dir);
            let cfg = ChromeLaunchConfig {
                binary_path: install.path,
                profile_dir: state.paths.publish_browser_profile_dir.clone(),
                start_url: "about:blank".to_string(),
                width: 1280,
                height: 900,
                invisible: true,
            };
            state.publish_browser.launch(cfg).await?;
        }
        if !cookies.is_empty() {
            state.publish_browser.import_cookies(&cookies).await?;
        }
    } else {
        let src_newer = profile_seed_stale(&state.paths.browser_profile_dir, &state.paths.publish_browser_profile_dir);
        if src_newer && state.publish_browser.is_running().await {
            let _ = state.publish_browser.close().await;
        }
        sync_profile_state_if_newer(&state.paths.browser_profile_dir, &state.paths.publish_browser_profile_dir);
        if !state.publish_browser.is_running().await {
            let cfg = ChromeLaunchConfig {
                binary_path: install.path,
                profile_dir: state.paths.publish_browser_profile_dir.clone(),
                start_url: X_HOME_URL.to_string(),
                width: 1280,
                height: 900,
                invisible: true,
            };
            state.publish_browser.launch(cfg).await?;
        }
    }
    Ok(())
}

/// `app_settings` key: `"1"` makes Scout scroll in the visible X window instead of the invisible Scout browser.
pub const SCOUT_VISIBLE_KEY: &str = "scout_visible_browser";

/// Scout reads the feed in its own invisible browser unless the user opted back into the visible window.
pub fn scout_runs_in_background(conn: &rusqlite::Connection) -> bool {
    repo::get_setting(conn, SCOUT_VISIBLE_KEY).ok().flatten().as_deref() != Some("1")
}

/// Whether Settings has "Scout in the visible window" turned on (`scout_visible_browser=1`).
#[tauri::command]
pub fn get_scout_visible_browser(state: State<'_, AppState>) -> AppResult<bool> {
    Ok(!scout_runs_in_background(&state.db.lock().unwrap()))
}

/// Persist the Settings toggle. `true` → visible window; `false` → background Scout (the default).
#[tauri::command]
pub fn set_scout_visible_browser(state: State<'_, AppState>, visible: bool) -> AppResult<bool> {
    let db = state.db.lock().unwrap();
    repo::set_setting(&db, SCOUT_VISIBLE_KEY, if visible { "1" } else { "0" })?;
    Ok(visible)
}

/// Readies the browser a Scout session reads in and returns whether it runs in the background. `open_visible`
/// (the managed X window) is only called when the user opted into the visible window.
pub async fn prepare_scout_browser<F, Fut>(state: &AppState, open_visible: F) -> AppResult<bool>
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future<Output = AppResult<bool>>,
{
    let background = scout_runs_in_background(&state.db.lock().unwrap());
    if background {
        ensure_scout_browser_ready(state).await?;
    } else {
        open_visible().await?;
    }
    Ok(background)
}

/// Ensures the invisible Scout Chrome instance is running and carries the login from the visible X profile
/// (`x-default`): live cookies when that window is open, otherwise its profile files when they are newer.
pub async fn ensure_scout_browser_ready(state: &AppState) -> AppResult<()> {
    {
        let db = state.db.lock().unwrap();
        onboarding::require_acknowledged(&db)?;
    }
    let visible_running = state.browser.is_running().await;
    let cookies = if visible_running { state.browser.export_cookies().await.unwrap_or_default() } else { vec![] };
    if !visible_running
        && state.scout_browser.is_running().await
        && profile_seed_stale(&state.paths.browser_profile_dir, &state.paths.scout_browser_profile_dir)
    {
        let _ = state.scout_browser.close().await;
    }
    if !state.scout_browser.is_running().await {
        let install = resolve_browser(state).await?;
        sync_profile_state_if_newer(&state.paths.browser_profile_dir, &state.paths.scout_browser_profile_dir);
        let cfg = ChromeLaunchConfig {
            binary_path: install.path,
            profile_dir: state.paths.scout_browser_profile_dir.clone(),
            start_url: X_HOME_URL.to_string(),
            width: 1280,
            height: 900,
            invisible: true,
        };
        state.scout_browser.launch(cfg).await?;
    }
    if !cookies.is_empty() {
        state.scout_browser.import_cookies(&cookies).await?;
    }
    Ok(())
}

/// Opens the dedicated X Chrome window. Blocked until the rules of engagement are acknowledged, because
/// the next step is logging in and working inside X. When the managed profile has no usable login, opens
/// the login page and returns a calm status so Settings / Scout can show it.
#[tauri::command]
pub async fn browser_launch_x(app: AppHandle, state: State<'_, AppState>) -> AppResult<bool> {
    if x_login_is_usable(&state).await {
        return ensure_x_browser_open(&app, &state).await;
    }
    open_x_for_login(&app, &state).await?;
    Err(AppError::Validation(NEED_X_LOGIN.into()))
}

const MAIN_WINDOW: &str = "main";

fn main_window(app: &AppHandle) -> Option<WebviewWindow> {
    app.get_webview_window(MAIN_WINDOW)
}

fn logical(v: i32, scale: f64) -> i32 {
    (f64::from(v) / scale).round() as i32
}

fn current_work_area(win: &WebviewWindow) -> Option<WorkArea> {
    let monitor = win.current_monitor().ok()??;
    let (s, r) = (monitor.scale_factor(), monitor.work_area());
    Some(WorkArea {
        x: logical(r.position.x, s),
        y: logical(r.position.y, s),
        width: logical(r.size.width as i32, s).max(0) as u32,
        height: logical(r.size.height as i32, s).max(0) as u32,
    })
}

/// Outer frame (title bar included), the same convention Chrome's `Browser.setWindowBounds` uses for the X window,
/// so the two windows' tops and bottoms line up.
fn current_app_bounds(win: &WebviewWindow) -> Option<WindowBounds> {
    let s = win.scale_factor().ok()?;
    let (pos, size) = (win.outer_position().ok()?, win.outer_size().ok()?);
    Some(WindowBounds {
        left: logical(pos.x, s),
        top: logical(pos.y, s),
        width: logical(size.width as i32, s).max(0) as u32,
        height: logical(size.height as i32, s).max(0) as u32,
    })
}

fn place_app_window(win: &WebviewWindow, b: &WindowBounds) {
    let (frame_w, frame_h) = match (win.scale_factor(), win.outer_size(), win.inner_size()) {
        (Ok(s), Ok(o), Ok(i)) => (
            logical(o.width as i32 - i.width as i32, s).max(0) as u32,
            logical(o.height as i32 - i.height as i32, s).max(0) as u32,
        ),
        _ => (0, 0),
    };
    let _ = win.set_position(LogicalPosition::new(b.left, b.top));
    let (w, h) = layout::inner_size(b, frame_w, frame_h);
    let _ = win.set_size(LogicalSize::new(w, h));
}

#[derive(Serialize)]
pub struct LayoutStatus {
    pub display_server: DisplayServer,
    pub placement_supported: bool,
    pub hint: Option<String>,
    pub saved: bool,
}

fn layout_status(state: &AppState) -> AppResult<LayoutStatus> {
    let display_server = display::detect_system();
    let db = state.db.lock().unwrap();
    Ok(LayoutStatus {
        display_server,
        placement_supported: display_server.supports_window_placement(),
        hint: display_server.placement_hint().map(str::to_string),
        saved: layout::load(&db)?.is_some(),
    })
}

/// Applies the saved (or default side-by-side) layout. On Wayland and unknown display servers it does nothing.
async fn arrange_windows(app: &AppHandle, state: &AppState, include_app: bool) -> AppResult<()> {
    let Some(win) = main_window(app) else { return Ok(()) };
    let Some(area) = current_work_area(&win) else { return Ok(()) };
    let saved = layout::load(&state.db.lock().unwrap())?;
    let LayoutPlan::Apply(l) = layout::plan(display::detect_system(), saved, &area) else { return Ok(()) };
    if include_app {
        place_app_window(&win, &l.app);
    }
    if state.browser.is_running().await {
        state.browser.set_bounds(l.browser).await?;
    }
    Ok(())
}

/// Startup: put only the app window back where the user left it. The X window follows when it is opened.
pub fn restore_app_window_layout(app: &AppHandle) {
    let state = app.state::<AppState>();
    let Some(win) = main_window(app) else { return };
    let (Some(area), Ok(Some(saved))) = (current_work_area(&win), layout::load(&state.db.lock().unwrap())) else { return };
    if let LayoutPlan::Apply(l) = layout::plan(display::detect_system(), Some(saved), &area) {
        place_app_window(&win, &l.app);
    }
}

#[tauri::command]
pub fn window_layout_status(state: State<'_, AppState>) -> AppResult<LayoutStatus> {
    layout_status(&state)
}

/// Remembers where the app window and the X window are right now.
#[tauri::command]
pub async fn save_window_layout(app: AppHandle, state: State<'_, AppState>) -> AppResult<LayoutStatus> {
    if display::detect_system().supports_window_placement() {
        let win = main_window(&app).ok_or_else(|| AppError::Other("main window not found".into()))?;
        let area = current_work_area(&win).ok_or_else(|| AppError::Other("could not read the screen size".into()))?;
        let app_bounds = current_app_bounds(&win).ok_or_else(|| AppError::Other("could not read the window position".into()))?;
        let browser_bounds = match state.browser.get_bounds().await {
            Ok(b) => b,
            Err(_) => {
                let saved = layout::load(&state.db.lock().unwrap())?;
                layout::resolve(saved, &area).browser
            }
        };
        layout::save(&state.db.lock().unwrap(), &WindowLayout { app: app_bounds, browser: browser_bounds })?;
    }
    layout_status(&state)
}

#[tauri::command]
pub async fn apply_window_layout(app: AppHandle, state: State<'_, AppState>) -> AppResult<LayoutStatus> {
    arrange_windows(&app, &state, true).await?;
    layout_status(&state)
}

#[tauri::command]
pub fn reset_window_layout(state: State<'_, AppState>) -> AppResult<LayoutStatus> {
    layout::clear(&state.db.lock().unwrap())?;
    layout_status(&state)
}

/// Plain-text report for bug reports (SHL-14): environment facts and the recent log, redacted.
#[tauri::command]
pub async fn get_diagnostics(state: State<'_, AppState>) -> AppResult<String> {
    let install = peek_browser(&state);
    let (browser, browser_check) = match &install {
        Ok(i) => {
            let path = i.path.clone();
            let policy = version_policy_for(i);
            let check = tokio::task::spawn_blocking(move || compat::check_binary_with_policy(&path, policy))
                .await
                .ok();
            let summary = match &check {
                Some(c) => c.warning.clone().unwrap_or_else(|| format!("ok ({})", c.version.clone().unwrap_or_default())),
                None => "not checked".into(),
            };
            (format!("{:?} at {}", i.kind, i.path.display()), summary)
        }
        Err(e) => (format!("not found: {e}"), "n/a".into()),
    };
    let schema_version = storage::user_version(&state.db.lock().unwrap()).ok();
    let secrets = state.secrets.status();
    let report = diagnostics::build(&DiagnosticsInput {
        version: env!("CARGO_PKG_VERSION"),
        os: std::env::consts::OS,
        arch: std::env::consts::ARCH,
        display_server: &format!("{:?}", display::detect_system()).to_lowercase(),
        browser,
        browser_check,
        secrets_backend: format!("{} (available: {})", secrets.backend, secrets.available),
        schema_version,
        data_dir: &state.paths.data_dir,
        log_dir: &state.paths.log_dir,
        log_tail: crate::logging::tail(&state.paths.log_dir, diagnostics::LOG_TAIL_LINES),
        home: dirs::home_dir().as_deref(),
    });
    Ok(report)
}

#[tauri::command]
pub async fn browser_close(state: State<'_, AppState>) -> AppResult<()> {
    state.browser_health.set_expected_open(false);
    Ok(state.browser.close().await?)
}

/// What the persistent banner shows: closed, crashed, logged out, challenge, suspended, locked or ready,
/// plus the job (if any) that this stopped.
#[tauri::command]
pub async fn browser_status(state: State<'_, AppState>) -> AppResult<BrowserStatus> {
    Ok(state.browser_health.status(&state.browser).await)
}

/// Raises the X window so the user can solve a check or log in (challenge takeover).
#[tauri::command]
pub async fn browser_focus_x(app: AppHandle, state: State<'_, AppState>) -> AppResult<()> {
    ensure_x_browser_open(&app, &state).await?;
    Ok(state.browser.bring_to_front().await?)
}

/// The user fixed X by hand. Verifies the page and, if it is clear, releases the stopped job and starts a
/// stopped Scout session again with its original settings.
#[tauri::command]
pub async fn browser_resume(app: AppHandle) -> AppResult<BrowserStatus> {
    let state = app.state::<AppState>();
    let outcome = state.browser_health.resume(&state.browser).await;
    if let Some(params) = outcome.restart_scout {
        crate::scout::commands::scout_start(app.clone(), params).await?;
    }
    Ok(outcome.status)
}

/// Gives up on the job a halt stopped. A running Scout session is stopped; X itself is left as it is.
#[tauri::command]
pub async fn browser_abort(app: AppHandle) -> AppResult<BrowserStatus> {
    let state = app.state::<AppState>();
    state.browser_health.abort();
    crate::scout::commands::request_scout_stop(&app.state::<crate::phase3::Phase3>());
    Ok(state.browser_health.status(&state.browser).await)
}

#[tauri::command]
pub async fn browser_current_url(state: State<'_, AppState>) -> AppResult<String> {
    Ok(state.browser.current_url().await?)
}

/// Dev action from the Phase 1 exit criteria: read tweets already rendered in the feed. Read-only.
#[tauri::command]
pub async fn browser_read_visible_tweets(state: State<'_, AppState>) -> AppResult<Vec<VisibleTweet>> {
    Ok(state.browser.read_visible_tweets().await?)
}

#[tauri::command]
pub fn active_jobs(state: State<'_, AppState>) -> Vec<String> {
    state.jobs.active()
}

/// Frontend confirmed "stop and quit" (or nothing was running): stop jobs, close X Chrome, exit.
#[tauri::command]
pub fn quit_app(app: AppHandle, state: State<'_, AppState>) {
    state.jobs.request_stop_all();
    begin_shutdown(&app);
}

pub fn request_quit(app: &AppHandle) {
    let state = app.state::<AppState>();
    match decide_quit(&state.jobs) {
        QuitDecision::Proceed => begin_shutdown(app),
        decision => {
            let _ = app.emit("quit-guard", decision);
        }
    }
}

pub fn begin_shutdown(app: &AppHandle) {
    use std::sync::atomic::Ordering;
    let state = app.state::<AppState>();
    if state.quit_approved.swap(true, Ordering::SeqCst) {
        return;
    }
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        let st = handle.state::<AppState>();
        st.browser.shutdown().await;
        st.publish_browser.shutdown().await;
        st.scout_browser.shutdown().await;
        handle.exit(0);
    });
}

// ---------------------------------------------------------------------------
// Phase 2: LLM Providers, Catalogs, Task Routing, Prompts & Usage (LLM-01..21)
// ---------------------------------------------------------------------------

#[derive(Serialize)]
pub struct ProviderAccountView {
    pub id: String,
    pub provider_type: ProviderType,
    pub label: String,
    pub billing_lane: BillingLane,
    pub status: String,
    pub last_verified_at: Option<String>,
    pub last_error: Option<String>,
    pub has_secret: bool,
    pub config: ProviderAccountConfig,
    pub models: Vec<ModelInfo>,
    pub personal_use_notice: Option<String>,
}

fn health_status_str(h: ProviderHealth) -> &'static str {
    match h {
        ProviderHealth::Connected => "connected",
        ProviderHealth::NeedsLogin => "needs_login",
        ProviderHealth::Expired => "expired",
        ProviderHealth::Offline => "offline",
        ProviderHealth::Error => "error",
        ProviderHealth::Disconnected => "disconnected",
    }
}

fn to_account_view(state: &AppState, acct: ProviderAccount, remote_models: &[String]) -> ProviderAccountView {
    // Derive secret presence from SQLite's keychain_ref without reading the OS keychain;
    // reading here triggers macOS Keychain permission prompts whenever views mount (Creator, Style, Settings).
    let has_secret = acct
        .keychain_ref
        .as_deref()
        .is_some_and(|k| !k.trim().is_empty());
    let cached = state.remote_models.lock().unwrap().get(&acct.id).cloned().unwrap_or_default();
    let remote = if remote_models.is_empty() { cached.as_slice() } else { remote_models };
    let models = catalog::merge_catalog(acct.provider_type, remote, &acct.config.custom_models);
    let personal_use_notice = (acct.provider_type == ProviderType::ClaudeCli)
        .then(|| PERSONAL_USE_NOTICE.to_string());
    ProviderAccountView {
        id: acct.id,
        provider_type: acct.provider_type,
        label: acct.label,
        billing_lane: acct.billing_lane,
        status: acct.status,
        last_verified_at: acct.last_verified_at,
        last_error: acct.last_error,
        has_secret,
        config: acct.config,
        models,
        personal_use_notice,
    }
}

fn sync_router_from_db(state: &AppState) -> AppResult<()> {
    let db = state.db.lock().unwrap();
    state
        .llm_router
        .sync_from_db(&db, state.secrets.clone(), state.browser.clone())
        .map_err(AppError::Llm)
}

fn list_provider_views(state: &AppState) -> AppResult<Vec<ProviderAccountView>> {
    let accounts = {
        let db = state.db.lock().unwrap();
        llm_repo::list_provider_accounts(&db)?
    };
    Ok(accounts
        .into_iter()
        .map(|a| to_account_view(state, a, &[]))
        .collect())
}

#[tauri::command]
pub fn llm_list_providers(state: State<'_, AppState>) -> AppResult<Vec<ProviderAccountView>> {
    list_provider_views(&state)
}

#[derive(Serialize)]
pub struct ClaudeCliDetectionResponse {
    pub detection: ClaudeCliDetection,
    pub personal_use_notice: String,
}

#[tauri::command]
pub async fn llm_detect_claude_cli(override_path: Option<String>) -> ClaudeCliDetectionResponse {
    let clean = override_path
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from);
    let detection = claude_cli::detect_claude_cli(clean.as_deref()).await;
    ClaudeCliDetectionResponse {
        detection,
        personal_use_notice: PERSONAL_USE_NOTICE.to_string(),
    }
}

#[tauri::command]
pub async fn llm_connect_claude_cli(
    state: State<'_, AppState>,
    label: Option<String>,
    binary_path: Option<String>,
) -> AppResult<ProviderAccountView> {
    let clean_path = binary_path
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);
    let id = "claude_cli".to_string();
    let existing = {
        let db = state.db.lock().unwrap();
        llm_repo::get_provider_account(&db, &id)?
    };
    let mut cfg = existing.as_ref().map(|a| a.config.clone()).unwrap_or_default();
    cfg.cli_binary_path = clean_path;

    let acct = ProviderAccount {
        id: id.clone(),
        provider_type: ProviderType::ClaudeCli,
        label: label
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("Claude Subscription CLI")
            .to_string(),
        keychain_ref: None,
        billing_lane: BillingLane::Subscription,
        status: "disconnected".into(),
        last_verified_at: existing.as_ref().and_then(|a| a.last_verified_at.clone()),
        last_error: None,
        config: cfg,
    };
    {
        let db = state.db.lock().unwrap();
        llm_repo::upsert_provider_account(&db, &acct)?;
    }
    sync_router_from_db(&state)?;
    let status = state
        .llm_router
        .health_check_account(&id)
        .await
        .unwrap_or_else(|e| ProviderStatus {
            health: ProviderHealth::Error,
            message: e.message,
            checked_at: now_rfc3339(),
            details: None,
        });
    let updated = {
        let db = state.db.lock().unwrap();
        let st = health_status_str(status.health);
        let verified = (status.health == ProviderHealth::Connected).then(|| status.checked_at.clone());
        let err = (status.health != ProviderHealth::Connected).then(|| status.message.clone());
        llm_repo::update_provider_status(&db, &id, st, verified.as_deref(), err.as_deref())?;
        llm_repo::get_provider_account(&db, &id)?
            .ok_or_else(|| AppError::Other("provider disappeared".into()))?
    };
    Ok(to_account_view(&state, updated, &[]))
}

#[tauri::command]
pub async fn llm_connect_grok_web(
    state: State<'_, AppState>,
    label: Option<String>,
) -> AppResult<ProviderAccountView> {
    let id = "grok_web".to_string();
    let existing = {
        let db = state.db.lock().unwrap();
        llm_repo::get_provider_account(&db, &id)?
    };
    let acct = ProviderAccount {
        id: id.clone(),
        provider_type: ProviderType::GrokWeb,
        label: label
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("Grok X Tab (Experimental)")
            .to_string(),
        keychain_ref: None,
        billing_lane: BillingLane::Subscription,
        status: "disconnected".into(),
        last_verified_at: existing.as_ref().and_then(|a| a.last_verified_at.clone()),
        last_error: None,
        config: existing.map(|a| a.config).unwrap_or_default(),
    };
    {
        let db = state.db.lock().unwrap();
        llm_repo::upsert_provider_account(&db, &acct)?;
    }
    sync_router_from_db(&state)?;
    let status = state
        .llm_router
        .health_check_account(&id)
        .await
        .unwrap_or_else(|e| ProviderStatus {
            health: ProviderHealth::Disconnected,
            message: e.message,
            checked_at: now_rfc3339(),
            details: None,
        });
    let updated = {
        let db = state.db.lock().unwrap();
        let st = health_status_str(status.health);
        let verified = (status.health == ProviderHealth::Connected).then(|| status.checked_at.clone());
        let err = (status.health != ProviderHealth::Connected).then(|| status.message.clone());
        llm_repo::update_provider_status(&db, &id, st, verified.as_deref(), err.as_deref())?;
        llm_repo::get_provider_account(&db, &id)?
            .ok_or_else(|| AppError::Other("provider disappeared".into()))?
    };
    Ok(to_account_view(&state, updated, &[]))
}

#[tauri::command]
pub async fn llm_save_api_key_provider(
    state: State<'_, AppState>,
    provider_type: ProviderType,
    label: Option<String>,
    api_key: String,
) -> AppResult<ProviderAccountView> {
    if !matches!(provider_type, ProviderType::AnthropicApi | ProviderType::XaiApi) {
        return Err(AppError::Validation(
            "API key storage is only valid for Anthropic API or xAI API".into(),
        ));
    }
    let trimmed = api_key.trim();
    if trimmed.len() < 8 {
        return Err(AppError::Validation("API key looks too short".into()));
    }
    let id = provider_type.as_str().to_string();
    let keychain_ref = format!("provider:{id}");
    state.secrets.store(&keychain_ref, trimmed)?;

    let existing = {
        let db = state.db.lock().unwrap();
        llm_repo::get_provider_account(&db, &id)?
    };
    let default_label = match provider_type {
        ProviderType::AnthropicApi => "Anthropic API",
        ProviderType::XaiApi => "xAI API",
        _ => "API Provider",
    };
    let acct = ProviderAccount {
        id: id.clone(),
        provider_type,
        label: label
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(default_label)
            .to_string(),
        keychain_ref: Some(keychain_ref),
        billing_lane: BillingLane::Api,
        status: "disconnected".into(),
        last_verified_at: existing.as_ref().and_then(|a| a.last_verified_at.clone()),
        last_error: None,
        config: existing.map(|a| a.config).unwrap_or_default(),
    };
    {
        let db = state.db.lock().unwrap();
        llm_repo::upsert_provider_account(&db, &acct)?;
    }
    sync_router_from_db(&state)?;
    let status = state
        .llm_router
        .health_check_account(&id)
        .await
        .unwrap_or_else(|e| ProviderStatus {
            health: ProviderHealth::Error,
            message: e.message,
            checked_at: now_rfc3339(),
            details: None,
        });
    let updated = {
        let db = state.db.lock().unwrap();
        let st = health_status_str(status.health);
        let verified = (status.health == ProviderHealth::Connected).then(|| status.checked_at.clone());
        let err = (status.health != ProviderHealth::Connected).then(|| status.message.clone());
        llm_repo::update_provider_status(&db, &id, st, verified.as_deref(), err.as_deref())?;
        llm_repo::get_provider_account(&db, &id)?
            .ok_or_else(|| AppError::Other("provider disappeared".into()))?
    };
    Ok(to_account_view(&state, updated, &[]))
}

#[tauri::command]
pub async fn llm_xai_oauth_start(state: State<'_, AppState>) -> AppResult<XaiDeviceChallenge> {
    xai_oauth::start_device_flow(&state.http)
        .await
        .map_err(AppError::Llm)
}

#[derive(Serialize)]
pub struct XaiOAuthPollResult {
    pub outcome: DevicePollOutcome,
    pub account: Option<ProviderAccountView>,
}

#[tauri::command]
pub async fn llm_xai_oauth_poll(
    state: State<'_, AppState>,
    token_endpoint: String,
    device_code: String,
    endpoint_base: Option<String>,
    label: Option<String>,
) -> AppResult<XaiOAuthPollResult> {
    let base = endpoint_base
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(xai_oauth::DEFAULT_INFERENCE_BASE)
        .to_string();
    let (outcome, maybe_tokens) =
        xai_oauth::poll_device_token(&state.http, &token_endpoint, &device_code, &base)
            .await
            .map_err(AppError::Llm)?;

    if let Some(tokens) = maybe_tokens {
        let id = "xai_oauth".to_string();
        let keychain_ref = format!("provider:{id}");
        let serialized = serde_json::to_string(&tokens)
            .map_err(|e| AppError::Other(format!("failed to serialize OAuth tokens: {e}")))?;
        state.secrets.store(&keychain_ref, &serialized)?;

        let existing = {
            let db = state.db.lock().unwrap();
            llm_repo::get_provider_account(&db, &id)?
        };
        let mut cfg = existing.as_ref().map(|a| a.config.clone()).unwrap_or_default();
        cfg.endpoint_override = Some(base);
        let acct = ProviderAccount {
            id: id.clone(),
            provider_type: ProviderType::XaiOAuth,
            label: label
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("SuperGrok / xAI OAuth")
                .to_string(),
            keychain_ref: Some(keychain_ref),
            billing_lane: BillingLane::Subscription,
            status: "connected".into(),
            last_verified_at: Some(now_rfc3339()),
            last_error: None,
            config: cfg,
        };
        {
            let db = state.db.lock().unwrap();
            llm_repo::upsert_provider_account(&db, &acct)?;
        }
        sync_router_from_db(&state)?;
        return Ok(XaiOAuthPollResult {
            outcome,
            account: Some(to_account_view(&state, acct, &[])),
        });
    }

    Ok(XaiOAuthPollResult {
        outcome,
        account: None,
    })
}

#[tauri::command]
pub async fn llm_health_check_provider(
    state: State<'_, AppState>,
    account_id: String,
) -> AppResult<ProviderAccountView> {
    let status = state
        .llm_router
        .health_check_account(&account_id)
        .await
        .map_err(AppError::Llm)?;
    let updated = {
        let db = state.db.lock().unwrap();
        let st = health_status_str(status.health);
        let verified = (status.health == ProviderHealth::Connected).then(|| status.checked_at.clone());
        let err = (status.health != ProviderHealth::Connected).then(|| status.message.clone());
        llm_repo::update_provider_status(&db, &account_id, st, verified.as_deref(), err.as_deref())?;
        llm_repo::get_provider_account(&db, &account_id)?
            .ok_or_else(|| AppError::Validation("provider account not found".into()))?
    };
    Ok(to_account_view(&state, updated, &[]))
}

async fn refresh_provider_models_inner(
    state: &AppState,
    account_id: &str,
) -> AppResult<Vec<ModelInfo>> {
    let acct = {
        let db = state.db.lock().unwrap();
        llm_repo::get_provider_account(&db, account_id)?
            .ok_or_else(|| AppError::Validation("provider account not found".into()))?
    };
    let remote = match acct.provider_type {
        ProviderType::XaiApi => {
            let kref = acct
                .keychain_ref
                .as_deref()
                .map(str::trim)
                .filter(|k| !k.is_empty())
                .ok_or_else(|| {
                    AppError::Llm(crate::llm::LlmError::new(
                        crate::llm::LlmErrorKind::NotLoggedIn,
                        "no xAI API key stored for this account",
                    ))
                })?
                .to_string();
            let p = XaiApiProvider::new(acct.id.clone(), kref, state.secrets.clone());
            p.fetch_model_ids().await.map_err(AppError::Llm)?
        }
        ProviderType::AnthropicApi => {
            let kref = acct
                .keychain_ref
                .as_deref()
                .map(str::trim)
                .filter(|k| !k.is_empty())
                .ok_or_else(|| {
                    AppError::Llm(crate::llm::LlmError::new(
                        crate::llm::LlmErrorKind::NotLoggedIn,
                        "no Anthropic API key stored for this account",
                    ))
                })?
                .to_string();
            let p = AnthropicApiProvider::new(acct.id.clone(), kref, state.secrets.clone());
            p.fetch_model_ids().await.map_err(AppError::Llm)?
        }
        _ => Vec::new(),
    };
    if !remote.is_empty() {
        state.remote_models.lock().unwrap().insert(acct.id.clone(), remote.clone());
    }
    Ok(catalog::merge_catalog(
        acct.provider_type,
        &remote,
        &acct.config.custom_models,
    ))
}

#[tauri::command]
pub async fn llm_refresh_provider_models(
    state: State<'_, AppState>,
    account_id: String,
) -> AppResult<Vec<ModelInfo>> {
    refresh_provider_models_inner(&state, &account_id).await
}

#[tauri::command]
pub fn llm_add_custom_model(
    state: State<'_, AppState>,
    account_id: String,
    model_id: String,
) -> AppResult<ProviderAccountView> {
    let updated = {
        let db = state.db.lock().unwrap();
        llm_repo::add_custom_model(&db, &account_id, &model_id)?
    };
    Ok(to_account_view(&state, updated, &[]))
}

#[tauri::command]
pub fn llm_disconnect_provider(state: State<'_, AppState>, account_id: String) -> AppResult<()> {
    let maybe_acct = {
        let db = state.db.lock().unwrap();
        let a = llm_repo::get_provider_account(&db, &account_id)?;
        llm_repo::delete_provider_account(&db, &account_id)?;
        a
    };
    if let Some(acct) = maybe_acct {
        if let Some(kref) = acct.keychain_ref {
            let _ = state.secrets.remove(&kref);
        }
    }
    sync_router_from_db(&state)?;
    Ok(())
}

#[tauri::command]
pub fn llm_list_task_routes(state: State<'_, AppState>) -> AppResult<Vec<TaskModelRoute>> {
    let db = state.db.lock().unwrap();
    llm_repo::list_task_routes(&db)
}

#[tauri::command]
pub fn llm_save_task_route(
    state: State<'_, AppState>,
    patch: TaskModelRoutePatch,
) -> AppResult<TaskModelRoute> {
    let db = state.db.lock().unwrap();
    llm_repo::save_task_route(&db, patch)
}

#[tauri::command]
pub fn llm_usage_dashboard(
    state: State<'_, AppState>,
    days: Option<u32>,
) -> AppResult<UsageDashboard> {
    let db = state.db.lock().unwrap();
    llm_repo::usage_dashboard(&db, days.unwrap_or(7).clamp(1, 90))
}

#[tauri::command]
pub fn llm_list_prompts(state: State<'_, AppState>) -> AppResult<Vec<PromptTemplate>> {
    let db = state.db.lock().unwrap();
    prompts::list_active_prompts(&db)
}

#[tauri::command]
pub fn llm_save_prompt_override(
    state: State<'_, AppState>,
    task_type: TaskType,
    system_prompt: String,
    user_template: String,
) -> AppResult<PromptTemplate> {
    let db = state.db.lock().unwrap();
    prompts::save_prompt_override(&db, task_type, &system_prompt, &user_template)
}

#[tauri::command]
pub fn llm_reset_prompt(
    state: State<'_, AppState>,
    task_type: TaskType,
) -> AppResult<PromptTemplate> {
    let db = state.db.lock().unwrap();
    prompts::reset_prompt_to_default(&db, task_type)
}

// ---------------------------------------------------------------------------
// Phase 2: Style Studio & Style Test Bench (STY-01..06, STY-09)
// ---------------------------------------------------------------------------

#[tauri::command]
pub fn style_get_active_guide(state: State<'_, AppState>) -> AppResult<StyleGuide> {
    let db = state.db.lock().unwrap();
    style_repo::get_active_style_guide(&db, &state.profile_id)
}

#[tauri::command]
pub fn style_list_guide_versions(state: State<'_, AppState>) -> AppResult<Vec<StyleGuide>> {
    let db = state.db.lock().unwrap();
    style_repo::list_style_guide_versions(&db, &state.profile_id)
}

#[tauri::command]
pub fn style_save_guide_version(
    state: State<'_, AppState>,
    input: StyleGuideInput,
) -> AppResult<StyleGuide> {
    let db = state.db.lock().unwrap();
    style_repo::save_style_guide_version(&db, &state.profile_id, input)
}

#[tauri::command]
pub fn style_activate_guide_version(
    state: State<'_, AppState>,
    version: u32,
) -> AppResult<StyleGuide> {
    let db = state.db.lock().unwrap();
    style_repo::activate_style_guide_version(&db, &state.profile_id, version)
}

#[tauri::command]
pub fn style_list_examples(
    state: State<'_, AppState>,
    kind: Option<ExampleKind>,
) -> AppResult<Vec<StyleExample>> {
    let db = state.db.lock().unwrap();
    style_repo::list_style_examples(&db, &state.profile_id, kind)
}

#[tauri::command]
pub fn style_search_examples(
    state: State<'_, AppState>,
    kind: Option<ExampleKind>,
    query: String,
    limit: Option<usize>,
) -> AppResult<Vec<RetrievedExample>> {
    let db = state.db.lock().unwrap();
    style_repo::search_style_examples(&db, &state.profile_id, kind, &query, limit.unwrap_or(20))
}

#[tauri::command]
pub fn style_upsert_example(
    state: State<'_, AppState>,
    input: StyleExampleInput,
) -> AppResult<StyleExample> {
    let db = state.db.lock().unwrap();
    style_repo::upsert_style_example(&db, &state.profile_id, input)
}

#[tauri::command]
pub fn style_delete_example(state: State<'_, AppState>, example_id: String) -> AppResult<()> {
    let db = state.db.lock().unwrap();
    style_repo::delete_style_example(&db, &state.profile_id, &example_id)
}

#[tauri::command]
pub fn style_parse_pasted_examples(
    raw_text: String,
    kind: ExampleKind,
) -> Vec<ImportCandidate> {
    bench::parse_pasted_examples(&raw_text, kind)
}

#[tauri::command]
pub async fn style_import_examples_from_browser(
    state: State<'_, AppState>,
    handle: Option<String>,
    kind: ExampleKind,
) -> AppResult<Vec<ImportCandidate>> {
    bench::import_examples_from_browser(&state.browser, handle.as_deref(), kind).await
}

#[tauri::command]
pub async fn style_run_bench(
    state: State<'_, AppState>,
    input: StyleBenchInput,
) -> AppResult<StyleBenchResult> {
    {
        let db = state.db.lock().unwrap();
        onboarding::require_acknowledged(&db)?;
    }
    bench::run_style_bench(&state.db, &state.llm_router, &state.profile_id, input).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn scout_reads_in_the_background_unless_the_visible_window_is_chosen() {
        let (conn, _) = crate::drafts::repo::testutil::db();
        assert!(scout_runs_in_background(&conn), "background is the default");
        repo::set_setting(&conn, SCOUT_VISIBLE_KEY, "1").unwrap();
        assert!(!scout_runs_in_background(&conn));
        repo::set_setting(&conn, SCOUT_VISIBLE_KEY, "0").unwrap();
        assert!(scout_runs_in_background(&conn));
    }

    #[test]
    fn settings_toggle_persists_scout_visible_browser_and_keeps_background_default() {
        let (conn, _) = crate::drafts::repo::testutil::db();
        assert!(
            repo::get_setting(&conn, SCOUT_VISIBLE_KEY).unwrap().is_none(),
            "fresh installs leave the key unset so Scout stays background"
        );
        assert!(scout_runs_in_background(&conn));
        repo::set_setting(&conn, SCOUT_VISIBLE_KEY, "1").unwrap();
        assert_eq!(repo::get_setting(&conn, SCOUT_VISIBLE_KEY).unwrap().as_deref(), Some("1"));
        assert!(!scout_runs_in_background(&conn));
        repo::set_setting(&conn, SCOUT_VISIBLE_KEY, "0").unwrap();
        assert_eq!(repo::get_setting(&conn, SCOUT_VISIBLE_KEY).unwrap().as_deref(), Some("0"));
        assert!(scout_runs_in_background(&conn), "turning the toggle off restores background Scout");
    }

    fn scout_test_state(dir: &Path) -> (AppState, crate::browser::mock::MockDriver, crate::browser::mock::MockDriver) {
        use crate::browser::mock::MockDriver;
        use crate::state::AppPaths;
        let paths = AppPaths::under(dir.to_path_buf());
        let (db, _) = storage::open(&paths.db_path, &paths.backup_dir).unwrap();
        let pid = repo::ensure_default_profile(&db, "/tmp/p").unwrap();
        onboarding::acknowledge(&db, onboarding::NOTICE_VERSION, true).unwrap();
        let chrome = dir.join("chrome");
        std::fs::write(&chrome, b"").unwrap();
        repo::set_setting(&db, BROWSER_PATH_KEY, chrome.to_str().unwrap()).unwrap();
        let mut state = AppState::new(paths, db, pid);
        let (visible, scout) = (MockDriver::new(), MockDriver::new());
        state.browser = std::sync::Arc::new(crate::browser::service::BrowserService::new(Box::new(visible.clone())));
        state.scout_browser = std::sync::Arc::new(crate::browser::service::BrowserService::new(Box::new(scout.clone())));
        (state, visible, scout)
    }

    fn write_x_auth_cookie_db(path: &Path) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        let conn = rusqlite::Connection::open(path).unwrap();
        conn.execute_batch(
            "CREATE TABLE cookies (
                host_key TEXT NOT NULL,
                name TEXT NOT NULL,
                value TEXT NOT NULL,
                encrypted_value BLOB NOT NULL
            );
            INSERT INTO cookies VALUES ('.x.com', 'auth_token', '', X'01');",
        )
        .unwrap();
    }

    #[tokio::test]
    async fn x_login_is_usable_when_network_cookies_have_auth_token() {
        let dir = tempdir().unwrap();
        let (state, _visible, _scout) = scout_test_state(dir.path());
        assert!(!x_login_is_usable(&state).await);
        write_x_auth_cookie_db(
            &state.paths.browser_profile_dir.join("Default").join("Network").join("Cookies"),
        );
        assert!(x_login_is_usable(&state).await);
    }

    #[tokio::test]
    async fn x_login_is_usable_from_live_cdp_cookies_when_the_window_is_open() {
        let dir = tempdir().unwrap();
        let (state, visible, _scout) = scout_test_state(dir.path());
        state
            .browser
            .launch(ChromeLaunchConfig {
                binary_path: dir.path().join("chrome"),
                profile_dir: state.paths.browser_profile_dir.clone(),
                start_url: X_HOME_URL.into(),
                width: 560,
                height: 900,
                invisible: false,
            })
            .await
            .unwrap();
        assert!(!x_login_is_usable(&state).await, "an open window without auth_token is not logged in");
        *visible.cookies.lock().unwrap() = vec![serde_json::json!({
            "name": "auth_token",
            "value": "tok",
            "domain": ".x.com"
        })];
        assert!(x_login_is_usable(&state).await);
    }

    #[tokio::test]
    async fn refuse_without_x_login_opens_login_and_returns_a_calm_status() {
        let dir = tempdir().unwrap();
        let (state, _visible, _scout) = scout_test_state(dir.path());
        let mut opened = false;
        let err = refuse_without_x_login(&state, || {
            opened = true;
            async { Ok(()) }
        })
        .await
        .expect_err("Scout must not start without a usable login");
        assert!(opened, "the managed X login window is opened first");
        assert_eq!(err.to_string(), NEED_X_LOGIN);
    }

    #[tokio::test]
    async fn refuse_without_x_login_allows_scout_when_logged_in() {
        let dir = tempdir().unwrap();
        let (state, _visible, _scout) = scout_test_state(dir.path());
        write_x_auth_cookie_db(
            &state.paths.browser_profile_dir.join("Default").join("Network").join("Cookies"),
        );
        let mut opened = false;
        refuse_without_x_login(&state, || {
            opened = true;
            async { Ok(()) }
        })
        .await
        .unwrap();
        assert!(!opened, "already logged in; do not force the login window");
    }

    #[tokio::test]
    async fn default_scout_never_opens_a_visible_window() {
        let dir = tempdir().unwrap();
        let (state, visible, scout) = scout_test_state(dir.path());
        let mut opened_visible = false;
        let background = prepare_scout_browser(&state, || {
            opened_visible = true;
            async { Ok(true) }
        })
        .await
        .unwrap();
        assert!(background);
        assert!(!opened_visible, "the managed X window is not opened for a default Scout session");
        assert!(visible.launches.lock().unwrap().is_empty());
        let launches = scout.launches.lock().unwrap();
        assert_eq!(launches.len(), 1);
        assert!(launches[0].invisible, "the Scout browser runs headless");
        assert_eq!(launches[0].profile_dir, state.paths.scout_browser_profile_dir);
        assert!(launches[0].profile_dir.ends_with("x-scout"));
    }

    #[tokio::test]
    async fn scout_opens_the_x_window_only_when_the_user_chose_it() {
        let dir = tempdir().unwrap();
        let (state, _visible, scout) = scout_test_state(dir.path());
        repo::set_setting(&state.db.lock().unwrap(), SCOUT_VISIBLE_KEY, "1").unwrap();
        let mut opened_visible = false;
        let background = prepare_scout_browser(&state, || {
            opened_visible = true;
            async { Ok(true) }
        })
        .await
        .unwrap();
        assert!(!background && opened_visible);
        assert!(scout.launches.lock().unwrap().is_empty());
    }

    #[test]
    fn only_plain_web_links_can_be_opened() {
        assert_eq!(external_url(" https://x.com/naval/status/111?s=20 ").unwrap(), "https://x.com/naval/status/111?s=20");
        for bad in ["", "x.com/naval", "file:///etc/passwd", "javascript:alert(1)", "https://", "https:///x", "https://x.com/a b", "https://x.com/\"; rm -rf", "calc.exe"] {
            assert!(external_url(bad).is_err(), "{bad} must be refused");
        }
    }

    #[test]
    fn post_permalinks_are_canonical_and_nothing_else_passes() {
        for (raw, want) in [
            ("https://x.com/naval/status/111", "https://x.com/naval/status/111"),
            (" https://twitter.com/Naval_1/status/111?s=20#r ", "https://x.com/Naval_1/status/111"),
            ("https://x.com/i/status/42", "https://x.com/i/status/42"),
            ("https://www.x.com/a/status/9/photo/1", "https://x.com/a/status/9"),
        ] {
            assert_eq!(x_post_permalink(raw).unwrap(), want);
        }
        for bad in ["", "http://x.com/a/status/1", "https://evil.com/a/status/1", "https://x.com.evil.com/a/status/1", "https://x.com/home", "https://x.com/a/status/", "https://x.com/a/status/12ab", "https://x.com/a b/status/1", "https://x.com//status/1", "https://x.com/a/likes/1", "javascript:alert(1)"] {
            assert!(x_post_permalink(bad).is_err(), "{bad} must be refused");
        }
    }

    #[test]
    fn sync_profile_state_seeds_cookies_and_skips_singleton_locks() {
        let dir = tempdir().unwrap();
        let src = dir.path().join("x-default");
        let dst = dir.path().join("x-publish");
        std::fs::create_dir_all(src.join("Default").join("Local Storage")).unwrap();
        std::fs::write(src.join("Local State"), b"{}").unwrap();
        std::fs::write(src.join("Default").join("Cookies"), b"cookie-v1").unwrap();
        std::fs::write(src.join("Default").join("Preferences"), b"{\"a\":1}").unwrap();
        std::fs::write(src.join("Default").join("Local Storage").join("0001.ldb"), b"data").unwrap();
        std::fs::write(src.join("Default").join("Local Storage").join("LOCK"), b"lock").unwrap();
        std::fs::write(src.join("Default").join("Local Storage").join("SingletonSocket"), b"sock").unwrap();

        assert!(sync_profile_state_if_newer(&src, &dst));
        assert_eq!(std::fs::read(dst.join("Default").join("Cookies")).unwrap(), b"cookie-v1");
        assert_eq!(std::fs::read(dst.join("Local State")).unwrap(), b"{}");
        assert!(dst.join("Default").join("Local Storage").join("0001.ldb").exists());
        assert!(!dst.join("Default").join("Local Storage").join("LOCK").exists());
        assert!(!dst.join("Default").join("Local Storage").join("SingletonSocket").exists());

        // Second sync without newer Cookies should be a no-op.
        assert!(!sync_profile_state_if_newer(&src, &dst));
    }

    #[test]
    fn sync_profile_state_seeds_cookies_from_the_network_folder() {
        let dir = tempdir().unwrap();
        let src = dir.path().join("x-default");
        let dst = dir.path().join("x-scout");
        std::fs::create_dir_all(src.join("Default").join("Network")).unwrap();
        std::fs::write(src.join("Default").join("Network").join("Cookies"), b"auth_token").unwrap();
        std::fs::write(src.join("Default").join("Network").join("Cookies-journal"), b"j").unwrap();

        assert!(sync_profile_state_if_newer(&src, &dst));
        assert_eq!(std::fs::read(dst.join("Default").join("Network").join("Cookies")).unwrap(), b"auth_token");
        assert_eq!(std::fs::read(dst.join("Default").join("Network").join("Cookies-journal")).unwrap(), b"j");
        assert!(!sync_profile_state_if_newer(&src, &dst), "an up-to-date seed is not copied again");

        // The seeded browser rewrites its own cookie file; that alone must not trigger a copy.
        std::fs::write(dst.join("Default").join("Network").join("Cookies"), b"refreshed").unwrap();
        assert!(!sync_profile_state_if_newer(&src, &dst));
    }

    #[test]
    fn a_profile_launched_without_the_login_is_seeded_even_though_its_cookies_are_newer() {
        let dir = tempdir().unwrap();
        let src = dir.path().join("x-default");
        let dst = dir.path().join("x-scout");
        std::fs::create_dir_all(src.join("Default").join("Network")).unwrap();
        std::fs::write(src.join("Default").join("Network").join("Cookies"), b"auth_token").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::create_dir_all(dst.join("Default").join("Network")).unwrap();
        std::fs::write(dst.join("Default").join("Network").join("Cookies"), b"empty").unwrap();

        assert!(sync_profile_state_if_newer(&src, &dst));
        assert_eq!(std::fs::read(dst.join("Default").join("Network").join("Cookies")).unwrap(), b"auth_token");
    }

    #[test]
    fn a_new_login_in_the_x_window_is_seeded_again() {
        let dir = tempdir().unwrap();
        let src = dir.path().join("x-default");
        let dst = dir.path().join("x-scout");
        let src_cookies = src.join("Default").join("Network").join("Cookies");
        std::fs::create_dir_all(src_cookies.parent().unwrap()).unwrap();
        std::fs::write(&src_cookies, b"old").unwrap();
        assert!(sync_profile_state_if_newer(&src, &dst));
        std::fs::write(dst.join("Default").join("Network").join("Cookies"), b"scout-written").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(&src_cookies, b"new").unwrap();

        assert!(sync_profile_state_if_newer(&src, &dst));
        assert_eq!(std::fs::read(dst.join("Default").join("Network").join("Cookies")).unwrap(), b"new");
    }

    #[tokio::test]
    async fn a_running_scout_browser_without_the_current_login_is_relaunched_seeded() {
        let dir = tempdir().unwrap();
        let (state, _visible, scout) = scout_test_state(dir.path());
        let src_cookies = state.paths.browser_profile_dir.join("Default").join("Network").join("Cookies");
        std::fs::create_dir_all(src_cookies.parent().unwrap()).unwrap();
        std::fs::write(&src_cookies, b"auth_token").unwrap();
        ensure_scout_browser_ready(&state).await.unwrap();
        ensure_scout_browser_ready(&state).await.unwrap();
        assert_eq!(scout.launches.lock().unwrap().len(), 1, "an up-to-date Scout browser keeps running");

        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(&src_cookies, b"new_login").unwrap();
        ensure_scout_browser_ready(&state).await.unwrap();
        assert_eq!(scout.launches.lock().unwrap().len(), 2);
        let seeded = state.paths.scout_browser_profile_dir.join("Default").join("Network").join("Cookies");
        assert_eq!(std::fs::read(seeded).unwrap(), b"new_login");
    }

    #[test]
    fn to_account_view_never_touches_keychain() {
        use crate::secrets::{Platform, SecretBackend, SecretError, SecretsService};
        use crate::state::AppPaths;
        use std::sync::Arc;

        struct PanicBackend;
        impl SecretBackend for PanicBackend {
            fn set(&self, k: &str, _: &str) -> Result<(), SecretError> {
                panic!("unexpected keychain set({k}) during account view build");
            }
            fn get(&self, k: &str) -> Result<Option<String>, SecretError> {
                panic!("unexpected keychain get({k}) during account view build");
            }
            fn delete(&self, k: &str) -> Result<(), SecretError> {
                panic!("unexpected keychain delete({k}) during account view build");
            }
        }

        let dir = tempdir().unwrap();
        let paths = AppPaths::under(dir.path().to_path_buf());
        let (db, _) = storage::open(&paths.db_path, &paths.backup_dir).unwrap();
        let pid = repo::ensure_default_profile(&db, "/tmp/p").unwrap();
        let mut state = AppState::new(paths, db, pid);
        state.secrets = Arc::new(SecretsService::with_backend(
            Box::new(PanicBackend),
            Platform::Macos,
            true,
        ));

        let api_acct = ProviderAccount {
            id: "anthropic_api".into(),
            provider_type: ProviderType::AnthropicApi,
            label: "Anthropic API".into(),
            keychain_ref: Some("provider:anthropic_api".into()),
            billing_lane: BillingLane::Api,
            status: "connected".into(),
            last_verified_at: None,
            last_error: None,
            config: ProviderAccountConfig::default(),
        };
        let view = to_account_view(&state, api_acct, &[]);
        assert!(view.has_secret);

        let cli_acct = ProviderAccount {
            id: "claude_cli".into(),
            provider_type: ProviderType::ClaudeCli,
            label: "Claude CLI".into(),
            keychain_ref: None,
            billing_lane: BillingLane::Subscription,
            status: "connected".into(),
            last_verified_at: None,
            last_error: None,
            config: ProviderAccountConfig::default(),
        };
        assert!(!to_account_view(&state, cli_acct, &[]).has_secret);

        let blank_ref_acct = ProviderAccount {
            id: "xai_api".into(),
            provider_type: ProviderType::XaiApi,
            label: "xAI API".into(),
            keychain_ref: Some("   ".into()),
            billing_lane: BillingLane::Api,
            status: "disconnected".into(),
            last_verified_at: None,
            last_error: None,
            config: ProviderAccountConfig::default(),
        };
        assert!(!to_account_view(&state, blank_ref_acct, &[]).has_secret);
    }

    #[tokio::test]
    async fn creator_style_settings_mount_reads_never_touch_keychain() {
        use crate::secrets::{Platform, SecretBackend, SecretError, SecretsService};
        use crate::state::AppPaths;
        use std::sync::Arc;

        struct PanicBackend;
        impl SecretBackend for PanicBackend {
            fn set(&self, k: &str, _: &str) -> Result<(), SecretError> {
                panic!("unexpected keychain set({k}) during navigation/mount");
            }
            fn get(&self, k: &str) -> Result<Option<String>, SecretError> {
                panic!("unexpected keychain get({k}) during navigation/mount");
            }
            fn delete(&self, k: &str) -> Result<(), SecretError> {
                panic!("unexpected keychain delete({k}) during navigation/mount");
            }
        }

        let dir = tempdir().unwrap();
        let paths = AppPaths::under(dir.path().to_path_buf());
        let (db, _) = storage::open(&paths.db_path, &paths.backup_dir).unwrap();
        let pid = repo::ensure_default_profile(&db, "/tmp/p").unwrap();
        let mut state = AppState::new(paths, db, pid);
        state.secrets = Arc::new(SecretsService::with_backend(
            Box::new(PanicBackend),
            Platform::Macos,
            true,
        ));

        // Seed connected API-key & OAuth providers plus a missing-key account in SQLite.
        {
            let conn = state.db.lock().unwrap();
            for (id, ptype, kref, lane, status) in [
                ("anthropic_api", ProviderType::AnthropicApi, Some("provider:anthropic_api"), BillingLane::Api, "connected"),
                ("xai_api", ProviderType::XaiApi, Some("provider:xai_api"), BillingLane::Api, "connected"),
                ("xai_oauth", ProviderType::XaiOAuth, Some("provider:xai_oauth"), BillingLane::Subscription, "connected"),
                ("imported_xai", ProviderType::XaiApi, None, BillingLane::Api, "needs_key"),
            ] {
                llm_repo::upsert_provider_account(
                    &conn,
                    &ProviderAccount {
                        id: id.into(),
                        provider_type: ptype,
                        label: id.into(),
                        keychain_ref: kref.map(str::to_string),
                        billing_lane: lane,
                        status: status.into(),
                        last_verified_at: None,
                        last_error: None,
                        config: ProviderAccountConfig::default(),
                    },
                )
                .unwrap();
            }
        }

        // App startup router sync + Creator / Style / Settings mount reads must not touch Keychain.
        sync_router_from_db(&state).unwrap();
        let views = list_provider_views(&state).unwrap();
        assert_eq!(views.len(), 4);
        assert!(views.iter().find(|v| v.id == "anthropic_api").unwrap().has_secret);
        assert!(views.iter().find(|v| v.id == "xai_oauth").unwrap().has_secret);
        assert!(!views.iter().find(|v| v.id == "imported_xai").unwrap().has_secret);

        let sec_status = state.secrets.status();
        assert!(sec_status.available);

        {
            let conn = state.db.lock().unwrap();
            let _routes = llm_repo::list_task_routes(&conn).unwrap();
            let _formats = crate::formats::repo::list_formats(
                &conn,
                &state.profile_id,
                false,
                crate::formats::repo::FormatSort::Working,
            )
            .unwrap();
            let _candidates =
                crate::formats::repo::list_candidates(&conn, &state.profile_id, "pending", 20).unwrap();
            let _drafts = crate::creator::drafts::list_recent(&conn, &state.profile_id, 20).unwrap();
            let _guide = style_repo::get_active_style_guide(&conn, &state.profile_id).unwrap();
            let _versions = style_repo::list_style_guide_versions(&conn, &state.profile_id).unwrap();
            let _examples = style_repo::list_style_examples(&conn, &state.profile_id, None).unwrap();
        }

        // Refreshing models for an account without a keychain_ref fails cleanly without reading Keychain.
        let err = refresh_provider_models_inner(&state, "imported_xai")
            .await
            .unwrap_err();
        assert!(err.to_string().contains("no xAI API key stored"), "{err}");
    }
}

