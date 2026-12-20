use super::library::{self, QueryKind};
use super::library_agent::{agent_open, ask_agent, vision_ready, ReadMove};
use crate::browser::service::BrowserService;
use crate::browser::BrowserError;
use crate::completion::CompletionProvider;
use crate::control::KillSwitch;
use crate::formats::scan::{RawPost, ScannedPost, READ_POSTS_WITH_METRICS_JS};
use crate::publish::ready::{self, PublishSurface};
use crate::scout::search::{self, Tab};
use crate::scout::session::BrowserRelauncher;
use crate::scout::transient::{is_reconnectable_disconnect, is_transient_navigation, is_transient_page_load};
use crate::state::AppState;
use std::time::Duration;
use tauri::{AppHandle, Manager};

const MAX_OPEN_ATTEMPTS: u32 = 4;
const REOPEN_AFTER: u32 = 2;
const SCROLL_STEPS: usize = 3;

pub struct LibraryRelauncher {
    pub handle: AppHandle,
}

#[async_trait::async_trait]
impl BrowserRelauncher for LibraryRelauncher {
    async fn relaunch(&self) -> Result<(), String> {
        let state = self.handle.state::<AppState>();
        if let Err(e) = state.publish_browser.close().await {
            log::warn!("library: close publish Chrome before relaunch failed ({e})");
        }
        crate::browser::launcher::force_reclaim_profile_owners(&state.paths.publish_browser_profile_dir).await;
        crate::browser::profile_net::clear_http_cache(&state.paths.publish_browser_profile_dir);
        crate::commands::ensure_publish_browser_ready(&state).await.map_err(|e| e.to_string())
    }
}

#[derive(Clone, Copy)]
pub struct ReadEnv<'a> {
    pub browser: &'a BrowserService,
    pub kill: &'a KillSwitch,
    pub relaunch: Option<&'a dyn BrowserRelauncher>,
    pub vision: Option<&'a dyn CompletionProvider>,
}

fn ride_out(err: &str) -> bool {
    is_transient_navigation(err) || is_transient_page_load(err) || is_reconnectable_disconnect(err)
}

pub(crate) fn settle() -> Duration {
    if cfg!(test) {
        Duration::from_millis(1)
    } else {
        Duration::from_millis(1500)
    }
}

fn scroll_wait() -> Duration {
    if cfg!(test) {
        Duration::from_millis(1)
    } else {
        Duration::from_millis(1200)
    }
}

pub fn query_urls(kind: &QueryKind) -> Vec<String> {
    match kind {
        QueryKind::Keyword(k) => vec![search::url(k, Tab::Top), search::url(k, Tab::Latest)],
        QueryKind::Handle(h) => vec![format!("https://x.com/{h}"), format!("https://x.com/{h}/with_replies")],
    }
}

pub fn surfaces_after(picked: Option<PublishSurface>) -> Vec<PublishSurface> {
    match picked {
        Some(PublishSurface::Publish) => vec![PublishSurface::Publish, PublishSurface::Scout, PublishSurface::Visible],
        Some(PublishSurface::Scout) => vec![PublishSurface::Scout, PublishSurface::Visible],
        Some(PublishSurface::Visible) => vec![PublishSurface::Visible],
        None => vec![PublishSurface::Publish, PublishSurface::Scout, PublishSurface::Visible],
    }
}

async fn current_url(browser: &BrowserService) -> String {
    match browser.current_url().await {
        Ok(url) => url,
        Err(e) => {
            log::warn!("library: could not read the current URL ({e})");
            String::new()
        }
    }
}

fn url_is_x(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    !lower.starts_with("chrome-error:") && (lower.contains("x.com") || lower.contains("twitter.com"))
}

pub(crate) async fn page_on_x(browser: &BrowserService) -> bool {
    url_is_x(&current_url(browser).await)
}

async fn scripted_navigate(browser: &BrowserService, url: &str) -> Result<(), BrowserError> {
    let d = browser.lock().await;
    if !d.is_running() {
        return Err(BrowserError::Disconnected);
    }
    d.navigate(url).await
}

pub(crate) async fn local_reopen(browser: &BrowserService, url: &str) -> Result<(), BrowserError> {
    if scripted_navigate(browser, url).await.is_ok() && page_on_x(browser).await {
        return Ok(());
    }
    let encoded = serde_json::to_string(url).unwrap_or_else(|_| "\"about:blank\"".into());
    if let Err(e) = browser.eval_json(&format!("location.assign({encoded}); true")).await {
        log::warn!("library: location.assign to {url} failed ({e})");
    }
    tokio::time::sleep(settle()).await;
    if page_on_x(browser).await {
        Ok(())
    } else {
        Err(BrowserError::Other(format!("navigation failed: net::ERR_INVALID_RESPONSE ({url})")))
    }
}

async fn heal_open(env: &ReadEnv<'_>, url: &str) -> Result<(), BrowserError> {
    let mut last = String::new();
    let mut nav_failures = 0u32;
    for attempt in 1..=MAX_OPEN_ATTEMPTS {
        if env.kill.is_engaged() {
            return Err(BrowserError::Other("stopped by the kill switch".into()));
        }
        match scripted_navigate(env.browser, url).await {
            Ok(()) if page_on_x(env.browser).await || current_url(env.browser).await.is_empty() => return Ok(()),
            Ok(()) => last = format!("navigation failed: landed on {}", current_url(env.browser).await),
            Err(e) => last = e.to_string(),
        }
        if !ride_out(&last) && !last.contains("chrome-error") {
            return Err(BrowserError::Other(last));
        }
        nav_failures = nav_failures.saturating_add(1);
        log::warn!("library: navigation failed while opening {url} ({last}); retrying (attempt {attempt})");
        let delay = (400u64 << (nav_failures - 1).min(3)).min(3_200);
        tokio::time::sleep(if cfg!(test) { Duration::from_millis(1) } else { Duration::from_millis(delay) }).await;
        if nav_failures >= REOPEN_AFTER {
            if let Some(relaunch) = env.relaunch {
                log::warn!("library: navigation still failing after {nav_failures} tries; reopening managed Chrome");
                if let Err(e) = env.browser.close().await {
                    log::warn!("library: close before reopen failed ({e})");
                }
                if let Err(why) = relaunch.relaunch().await {
                    last = why;
                    if !ride_out(&last) {
                        return Err(BrowserError::Other(last));
                    }
                }
            }
        }
    }
    Err(BrowserError::Other(if last.is_empty() {
        format!("navigation failed: net::ERR_INVALID_RESPONSE ({url})")
    } else {
        last
    }))
}

pub async fn open_page(env: &ReadEnv<'_>, url: &str) -> Result<Option<Vec<RawPost>>, BrowserError> {
    match scripted_navigate(env.browser, url).await {
        Ok(()) if page_on_x(env.browser).await || current_url(env.browser).await.is_empty() => return Ok(None),
        Ok(()) => log::warn!("library: navigate to {url} left {}", current_url(env.browser).await),
        Err(e) => log::warn!("library: scripted navigate to {url} failed ({e})"),
    }
    match agent_open(env, url).await {
        Ok(posts) => return Ok(posts),
        Err(e) => log::warn!("library: browser agent could not open {url} ({e})"),
    }
    heal_open(env, url).await?;
    if page_on_x(env.browser).await || current_url(env.browser).await.is_empty() {
        return Ok(None);
    }
    agent_open(env, url).await
}

fn status_posts(posts: Vec<RawPost>) -> Vec<RawPost> {
    posts.into_iter().filter(|p| crate::drafts::links::is_status_id(&p.id)).collect()
}
async fn extract_visible(browser: &BrowserService) -> Result<Vec<RawPost>, BrowserError> {
    let d = browser.lock().await;
    if !d.is_running() {
        return Err(BrowserError::Disconnected);
    }
    let v = d.eval_json(READ_POSTS_WITH_METRICS_JS).await?;
    serde_json::from_value(v).map_err(|e| BrowserError::Evaluation(format!("unexpected post payload: {e}")))
}

async fn read_page(env: &ReadEnv<'_>, url: &str) -> Result<Vec<RawPost>, BrowserError> {
    let agent_posts = open_page(env, url).await?;
    tokio::time::sleep(settle()).await;
    let mut all = Vec::new();
    match extract_visible(env.browser).await {
        Ok(posts) => all = status_posts(posts),
        Err(e) => log::warn!("library: scripted extract of {url} failed ({e})"),
    }
    if all.is_empty() {
        all = status_posts(agent_posts.unwrap_or_default());
    }
    if all.is_empty() {
        if let Some(provider) = vision_ready(env.vision) {
            match ask_agent(provider, env.browser, url).await {
                Ok(ReadMove::Extract(posts)) => all = status_posts(posts),
                Ok(_) => {}
                Err(e) => log::warn!("library: agent extract of {url} failed ({e})"),
            }
        }
    }
    for _ in 0..SCROLL_STEPS {
        if all.len() >= library::MAX_RESULTS {
            break;
        }
        {
            let d = env.browser.lock().await;
            if !d.is_running() {
                break;
            }
            d.wheel_scroll(400.0, 500.0, 700.0).await?;
        }
        tokio::time::sleep(scroll_wait()).await;
        match extract_visible(env.browser).await {
            Ok(batch) => {
                for p in status_posts(batch) {
                    if !all.iter().any(|x| x.id == p.id) {
                        all.push(p);
                    }
                }
            }
            Err(e) => log::warn!("library: extract after scroll on {url} failed ({e})"),
        }
    }
    if all.is_empty() {
        return Err(BrowserError::Other(format!("could not read posts from {url}")));
    }
    Ok(all)
}

fn merge_posts(kind: &QueryKind, pages: Vec<Vec<RawPost>>) -> Vec<ScannedPost> {
    match kind {
        QueryKind::Keyword(_) => {
            let mut posts = Vec::new();
            for page in pages {
                for p in library::usable_discovery_posts(page) {
                    if !posts.iter().any(|x: &ScannedPost| x.id == p.id) {
                        posts.push(p);
                    }
                }
            }
            posts
        }
        QueryKind::Handle(h) => {
            let mut posts = Vec::new();
            for page in pages {
                for p in crate::formats::scan::usable_posts(page, h) {
                    if !posts.iter().any(|x: &ScannedPost| x.id == p.id) {
                        posts.push(p);
                    }
                }
            }
            posts
        }
    }
}

pub async fn browse_first_working(envs: &[ReadEnv<'_>], kind: &QueryKind) -> Result<Vec<ScannedPost>, BrowserError> {
    let mut last = BrowserError::Other("navigation failed: net::ERR_INVALID_RESPONSE".into());
    for env in envs {
        match browse(env, kind).await {
            Ok(posts) => return Ok(posts),
            Err(e) => last = e,
        }
    }
    Err(last)
}

pub async fn browse(env: &ReadEnv<'_>, kind: &QueryKind) -> Result<Vec<ScannedPost>, BrowserError> {
    let mut pages = Vec::new();
    for url in query_urls(kind) {
        pages.push(read_page(env, &url).await?);
    }
    let posts = merge_posts(kind, pages);
    if posts.is_empty() {
        return Err(BrowserError::Other("could not read posts from X".into()));
    }
    Ok(posts)
}

async fn prepare_surface(handle: &AppHandle, state: &AppState, surface: PublishSurface) -> Result<(), String> {
    match surface {
        PublishSurface::Publish => crate::commands::ensure_publish_browser_ready(state).await.map_err(|e| e.to_string()),
        PublishSurface::Scout => crate::commands::ensure_scout_browser_ready(state).await.map_err(|e| e.to_string()),
        PublishSurface::Visible => crate::commands::ensure_x_browser_open(handle, state).await.map(|_| ()).map_err(|e| e.to_string()),
    }
}

pub async fn search_posts(
    handle: &AppHandle,
    state: &AppState,
    kill: &KillSwitch,
    vision: Option<&dyn CompletionProvider>,
    kind: &QueryKind,
) -> Result<Vec<ScannedPost>, BrowserError> {
    let picked = match ready::choose_surface(handle, state).await {
        Ok(surface) => {
            if surface != PublishSurface::Publish {
                log::warn!("library: x-publish cannot open X; using {:?}", surface);
            }
            Some(surface)
        }
        Err(e) => {
            log::warn!("library: no managed browser could open X home ({e}); trying remaining surfaces");
            None
        }
    };
    let relauncher = LibraryRelauncher { handle: handle.clone() };
    let mut last = BrowserError::Other("navigation failed: net::ERR_INVALID_RESPONSE".into());
    for surface in surfaces_after(picked) {
        if let Err(e) = prepare_surface(handle, state, surface).await {
            log::warn!("library: {surface:?} browser not ready ({e})");
            continue;
        }
        let env = ReadEnv {
            browser: ready::browser_for(state, surface),
            kill,
            relaunch: if surface == PublishSurface::Publish { Some(&relauncher) } else { None },
            vision,
        };
        match browse(&env, kind).await {
            Ok(posts) => {
                if surface != PublishSurface::Publish {
                    log::warn!("library: read posts on {surface:?} after x-publish could not");
                }
                return Ok(posts);
            }
            Err(e) => {
                log::warn!("library: {surface:?} could not read X ({e})");
                last = e;
            }
        }
    }
    Err(last)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::browser::{BrowserDriver, ChromeLaunchConfig, WindowBounds};
    use crate::completion::ScriptedProvider;
    use async_trait::async_trait;
    use serde_json::{json, Value};
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::{Arc, Mutex};

    fn png(w: u32, h: u32) -> Vec<u8> {
        let mut b = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        b.extend(w.to_be_bytes());
        b.extend(h.to_be_bytes());
        b
    }

    fn post_json(id: &str, handle: &str, text: &str) -> Value {
        json!([{
            "id": id,
            "handle": handle,
            "text": text,
            "promoted": false,
            "repost": false,
            "metrics": "12 replies, 3 reposts, 40 likes, 2 bookmarks, 8K views",
            "time": "2026-12-20T07:00:00.000Z",
            "name": "Cody",
            "avatar": null,
            "media": []
        }])
    }

    struct Flaky {
        fails_left: Arc<Mutex<u32>>,
        url: Arc<Mutex<String>>,
        running: Arc<Mutex<bool>>,
        posts: Value,
        screenshot: Vec<u8>,
        calls: Arc<Mutex<Vec<String>>>,
    }

    #[async_trait]
    impl BrowserDriver for Flaky {
        async fn launch(&mut self, _: ChromeLaunchConfig) -> Result<(), BrowserError> {
            *self.running.lock().unwrap() = true;
            Ok(())
        }
        fn is_running(&self) -> bool {
            *self.running.lock().unwrap()
        }
        async fn navigate(&self, url: &str) -> Result<(), BrowserError> {
            self.calls.lock().unwrap().push(format!("navigate {url}"));
            let mut left = self.fails_left.lock().unwrap();
            if *left > 0 {
                *left -= 1;
                *self.url.lock().unwrap() = "chrome-error://chromewebdata/".into();
                return Err(BrowserError::Other("navigation failed: net::ERR_INVALID_RESPONSE".into()));
            }
            *self.url.lock().unwrap() = url.to_string();
            Ok(())
        }
        async fn current_url(&self) -> Result<String, BrowserError> {
            Ok(self.url.lock().unwrap().clone())
        }
        async fn eval_json(&self, expression: &str) -> Result<Value, BrowserError> {
            self.calls.lock().unwrap().push(format!("eval {}", expression.chars().take(40).collect::<String>()));
            if expression.contains("innerWidth") {
                return Ok(json!([100, 100]));
            }
            if expression.contains("location.assign") {
                let mut left = self.fails_left.lock().unwrap();
                if *left > 0 {
                    *left -= 1;
                    return Ok(json!(true));
                }
                if let Some(start) = expression.find("https://") {
                    let rest = &expression[start..];
                    let end = rest.find('"').unwrap_or(rest.len());
                    *self.url.lock().unwrap() = rest[..end].to_string();
                }
                return Ok(json!(true));
            }
            if expression.contains("location.reload") {
                return Ok(json!(true));
            }
            if self.url.lock().unwrap().starts_with("chrome-error:") {
                return Ok(json!([]));
            }
            Ok(self.posts.clone())
        }
        async fn screenshot_png(&self) -> Result<Vec<u8>, BrowserError> {
            Ok(self.screenshot.clone())
        }
        async fn ax_tree(&self, _: Option<u32>) -> Result<Value, BrowserError> {
            Ok(Value::Null)
        }
        async fn click_point(&self, x: f64, y: f64) -> Result<(), BrowserError> {
            self.calls.lock().unwrap().push(format!("click {x},{y}"));
            Ok(())
        }
        async fn wheel_scroll(&self, _: f64, _: f64, _: f64) -> Result<(), BrowserError> {
            Ok(())
        }
        async fn insert_text(&self, text: &str) -> Result<(), BrowserError> {
            self.calls.lock().unwrap().push(format!("insert {text}"));
            Ok(())
        }
        async fn set_bounds(&self, _: WindowBounds) -> Result<(), BrowserError> {
            Ok(())
        }
        async fn get_bounds(&self) -> Result<WindowBounds, BrowserError> {
            Ok(WindowBounds { left: 0, top: 0, width: 100, height: 100 })
        }
        async fn close_gracefully(&mut self) -> Result<(), BrowserError> {
            *self.running.lock().unwrap() = false;
            self.calls.lock().unwrap().push("close".into());
            Ok(())
        }
    }

    struct ClearOnRelaunch {
        fails: Arc<Mutex<u32>>,
        running: Arc<Mutex<bool>>,
        url: Arc<Mutex<String>>,
        times: AtomicU32,
    }

    #[async_trait]
    impl BrowserRelauncher for ClearOnRelaunch {
        async fn relaunch(&self) -> Result<(), String> {
            self.times.fetch_add(1, Ordering::SeqCst);
            *self.fails.lock().unwrap() = 0;
            *self.running.lock().unwrap() = true;
            *self.url.lock().unwrap() = "about:blank".into();
            Ok(())
        }
    }

    fn env<'a>(browser: &'a BrowserService, kill: &'a KillSwitch, relaunch: Option<&'a dyn BrowserRelauncher>, vision: Option<&'a dyn CompletionProvider>) -> ReadEnv<'a> {
        ReadEnv { browser, kill, relaunch, vision }
    }

    #[test]
    fn surfaces_prefer_publish_then_scout() {
        assert_eq!(
            surfaces_after(Some(PublishSurface::Publish)),
            vec![PublishSurface::Publish, PublishSurface::Scout, PublishSurface::Visible]
        );
        assert_eq!(surfaces_after(Some(PublishSurface::Scout)), vec![PublishSurface::Scout, PublishSurface::Visible]);
        assert_eq!(
            surfaces_after(None),
            vec![PublishSurface::Publish, PublishSurface::Scout, PublishSurface::Visible]
        );
    }

    #[tokio::test]
    async fn invalid_response_heals_then_returns_profile_posts() {
        let fails = Arc::new(Mutex::new(2u32));
        let running = Arc::new(Mutex::new(true));
        let url = Arc::new(Mutex::new("chrome-error://chromewebdata/".into()));
        let browser = BrowserService::new(Box::new(Flaky {
            fails_left: fails.clone(),
            url: url.clone(),
            running: running.clone(),
            posts: post_json("2134478339150651860", "webdevcody", "shipping"),
            screenshot: png(100, 100),
            calls: Arc::new(Mutex::new(vec![])),
        }));
        let relaunch = ClearOnRelaunch { fails, running, url, times: AtomicU32::new(0) };
        let kill = KillSwitch::new(false);
        let posts = browse(&env(&browser, &kill, Some(&relaunch), None), &QueryKind::Handle("webdevcody".into()))
            .await
            .unwrap();
        assert_eq!(posts[0].handle, "webdevcody");
        assert_eq!(posts[0].id, "2134478339150651860");
        assert!(!posts.is_empty());
    }

    #[tokio::test]
    async fn agent_reads_posts_when_scripted_navigate_keeps_failing() {
        let browser = BrowserService::new(Box::new(Flaky {
            fails_left: Arc::new(Mutex::new(100)),
            url: Arc::new(Mutex::new("chrome-error://chromewebdata/".into())),
            running: Arc::new(Mutex::new(true)),
            posts: json!([]),
            screenshot: png(100, 100),
            calls: Arc::new(Mutex::new(vec![])),
        }));
        let kill = KillSwitch::new(false);
        let vision = ScriptedProvider::new(vec![
            r#"{"action":"extract","posts":[{"id":"99","handle":"webdevcody","text":"from the agent","metrics":"10 likes, 2K views"}]}"#,
            r#"{"action":"extract","posts":[{"id":"99","handle":"webdevcody","text":"from the agent","metrics":"10 likes, 2K views"}]}"#,
        ]);
        let posts = browse(&env(&browser, &kill, None, Some(&vision)), &QueryKind::Handle("webdevcody".into()))
            .await
            .unwrap();
        assert_eq!(posts.len(), 1);
        assert_eq!(posts[0].text, "from the agent");
        assert!(vision.call_count() >= 1);
    }

    #[tokio::test]
    async fn scout_surface_returns_posts_when_publish_cannot_open_x() {
        let publish = BrowserService::new(Box::new(Flaky {
            fails_left: Arc::new(Mutex::new(100)),
            url: Arc::new(Mutex::new("chrome-error://chromewebdata/".into())),
            running: Arc::new(Mutex::new(true)),
            posts: json!([]),
            screenshot: png(100, 100),
            calls: Arc::new(Mutex::new(vec![])),
        }));
        let scout = BrowserService::new(Box::new(Flaky {
            fails_left: Arc::new(Mutex::new(0)),
            url: Arc::new(Mutex::new("https://x.com/home".into())),
            running: Arc::new(Mutex::new(true)),
            posts: post_json("1", "webdevcody", "scout can read this"),
            screenshot: png(100, 100),
            calls: Arc::new(Mutex::new(vec![])),
        }));
        let kill = KillSwitch::new(false);
        let kind = QueryKind::Handle("webdevcody".into());
        let posts = browse_first_working(
            &[env(&publish, &kill, None, None), env(&scout, &kill, None, None)],
            &kind,
        )
        .await
        .unwrap();
        assert_eq!(posts[0].text, "scout can read this");
    }

    #[tokio::test]
    async fn agent_path_never_inserts_text() {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let browser = BrowserService::new(Box::new(Flaky {
            fails_left: Arc::new(Mutex::new(100)),
            url: Arc::new(Mutex::new("chrome-error://chromewebdata/".into())),
            running: Arc::new(Mutex::new(true)),
            posts: json!([]),
            screenshot: png(100, 100),
            calls: calls.clone(),
        }));
        let kill = KillSwitch::new(false);
        let vision = ScriptedProvider::new(vec![
            r#"{"action":"extract","posts":[{"id":"7","handle":"webdevcody","text":"read only"}]}"#,
            r#"{"action":"extract","posts":[{"id":"7","handle":"webdevcody","text":"read only"}]}"#,
        ]);
        browse(&env(&browser, &kill, None, Some(&vision)), &QueryKind::Handle("webdevcody".into()))
            .await
            .unwrap();
        assert!(calls.lock().unwrap().iter().all(|c| !c.starts_with("insert ")));
    }
}
