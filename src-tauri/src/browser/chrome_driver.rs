//! `ChromeCdpDriver`: genuine Chrome in `--app` mode, controlled through [`CleanCdpSession`].
//!
//! Observation and input use only clean primitives. `Runtime.enable` is never sent; scripts run through
//! `Runtime.evaluate` inside a dedicated isolated world created with `Page.createIsolatedWorld`.

use super::cdp::CleanCdpSession;
use super::launcher::{self, SpawnedChrome, StaleRecord};
use super::{
    AnalyticsPageCapture, AnalyticsPageRequest, BrowserDriver, BrowserError, CapturedNetworkResponse,
    ChromeLaunchConfig, WindowBounds,
};
use base64::Engine;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;

const ENDPOINT_WAIT: Duration = Duration::from_secs(25);
const TARGET_WAIT: Duration = Duration::from_secs(15);
const CLOSE_WAIT: Duration = Duration::from_secs(10);
const WHEEL_TIMEOUT: Duration = Duration::from_secs(5);
const WORLD_NAME: &str = "sgh-isolated";

struct Live {
    session: Arc<CleanCdpSession>,
    target_id: String,
    page_session: String,
    profile_dir: std::path::PathBuf,
    /// Headless only: `Emulation.setUserAgentOverride` params. The override is per CDP session, so every tab
    /// this browser opens must apply it before its first request.
    ua_override: Option<Value>,
}

#[derive(Default)]
pub struct ChromeCdpDriver {
    live: Option<Live>,
    child: StdMutex<Option<SpawnedChrome>>,
    world: StdMutex<Option<i64>>,
}

impl ChromeCdpDriver {
    pub fn new() -> Self {
        Self::default()
    }

    /// Methods sent over the wire so far (for diagnostics and the live protocol-hygiene test).
    pub fn protocol_log(&self) -> Vec<String> {
        self.live.as_ref().map(|l| l.session.protocol_log()).unwrap_or_default()
    }

    fn live(&self) -> Result<&Live, BrowserError> {
        match &self.live {
            Some(l) if !l.session.is_closed() => Ok(l),
            _ => Err(BrowserError::Disconnected),
        }
    }

    async fn page_call(&self, method: &str, params: Value) -> Result<Value, BrowserError> {
        let l = self.live()?;
        l.session.send(method, params, Some(&l.page_session)).await
    }

    async fn page_call_with_timeout(&self, method: &str, params: Value, timeout: Duration) -> Result<Value, BrowserError> {
        let l = self.live()?;
        l.session.send_with_timeout(method, params, Some(&l.page_session), timeout).await
    }

    async fn wheel_scroll_with_timeout(&self, x: f64, y: f64, delta_y: f64, timeout: Duration) -> Result<(), BrowserError> {
        match self
            .page_call_with_timeout(
                "Input.dispatchMouseEvent",
                json!({ "type": "mouseWheel", "x": x, "y": y, "deltaX": 0, "deltaY": delta_y }),
                timeout,
            )
            .await
        {
            Ok(_) => Ok(()),
            Err(BrowserError::Timeout(_)) => {
                // Occluded/unfocused macOS windows pause compositor ACKs for Input.dispatchMouseEvent;
                // scrolling via the isolated world still advances X's virtualized timeline.
                let dy = if delta_y.is_finite() { delta_y } else { 0.0 };
                log::debug!("CDP Input.dispatchMouseEvent timed out; falling back to window.scrollBy({dy})");
                self.eval_json(&format!("window.scrollBy(0, {dy}); true")).await?;
                Ok(())
            }
            Err(e) => Err(e),
        }
    }

    async fn create_world(&self) -> Result<i64, BrowserError> {
        let tree = self.page_call("Page.getFrameTree", json!({})).await?;
        let frame_id = tree["frameTree"]["frame"]["id"]
            .as_str()
            .ok_or_else(|| BrowserError::Other("frame tree had no main frame".into()))?
            .to_string();
        let r = self
            .page_call("Page.createIsolatedWorld", json!({ "frameId": frame_id, "worldName": WORLD_NAME }))
            .await?;
        let ctx = r["executionContextId"]
            .as_i64()
            .ok_or_else(|| BrowserError::Other("no executionContextId from createIsolatedWorld".into()))?;
        *self.world.lock().unwrap() = Some(ctx);
        Ok(ctx)
    }

    async fn evaluate_in_world(&self, expression: &str, ctx: i64) -> Result<Value, BrowserError> {
        let r = self
            .page_call(
                "Runtime.evaluate",
                json!({ "expression": expression, "contextId": ctx, "returnByValue": true, "awaitPromise": true }),
            )
            .await?;
        if let Some(ex) = r.get("exceptionDetails") {
            let msg = ex["exception"]["description"]
                .as_str()
                .or_else(|| ex["text"].as_str())
                .unwrap_or("script threw")
                .to_string();
            return Err(BrowserError::Evaluation(msg));
        }
        Ok(r["result"]["value"].clone())
    }

    async fn wait_until_loaded(&self) -> Result<(), BrowserError> {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(25);
        loop {
            if let Ok(Value::String(s)) = self.eval_json("document.readyState").await {
                if s == "complete" {
                    return Ok(());
                }
            }
            if tokio::time::Instant::now() >= deadline {
                return Err(BrowserError::Timeout("page load".into()));
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    }

    async fn window_id(&self, l: &Live) -> Result<i64, BrowserError> {
        let w = l.session.send("Browser.getWindowForTarget", json!({ "targetId": l.target_id }), None).await?;
        w["windowId"].as_i64().ok_or_else(|| BrowserError::Other("no windowId".into()))
    }

    fn take_child(&self) -> Option<SpawnedChrome> {
        self.child.lock().unwrap().take()
    }

    async fn wait_for_endpoint(&self, port: u16) -> Result<Value, BrowserError> {
        let deadline = tokio::time::Instant::now() + ENDPOINT_WAIT;
        loop {
            if let Some(child) = self.child.lock().unwrap().as_mut() {
                if let Some(status) = child.try_wait()? {
                    return Err(BrowserError::ChromeExitedEarly(status.to_string()));
                }
            }
            if let Ok(v) = super::http::get_json(port, "/json/version", Duration::from_secs(2)).await {
                if v["webSocketDebuggerUrl"].is_string() {
                    return Ok(v);
                }
            }
            if tokio::time::Instant::now() >= deadline {
                return Err(BrowserError::Timeout("Chrome's debugging endpoint".into()));
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    }

    async fn find_page_target(session: &CleanCdpSession, start_url: &str) -> Result<String, BrowserError> {
        let host = start_url.split("//").nth(1).and_then(|r| r.split('/').next()).unwrap_or("");
        let deadline = tokio::time::Instant::now() + TARGET_WAIT;
        let mut created = false;
        loop {
            let r = session.send("Target.getTargets", json!({}), None).await?;
            let pages: Vec<&Value> = r["targetInfos"]
                .as_array()
                .map(|a| a.iter().filter(|t| t["type"] == "page").collect())
                .unwrap_or_default();
            let pick = pages
                .iter()
                .find(|t| !host.is_empty() && t["url"].as_str().map(|u| u.contains(host)).unwrap_or(false))
                .or_else(|| pages.first());
            if let Some(t) = pick {
                if let Some(id) = t["targetId"].as_str() {
                    return Ok(id.to_string());
                }
            }
            // Stuck managed Chrome can answer CDP with zero page targets (e.g. empty login window).
            // Open a fresh page instead of failing attach and forcing the user to quit by hand.
            if pages.is_empty() && !created {
                created = true;
                match session
                    .send("Target.createTarget", json!({ "url": start_url }), None)
                    .await
                {
                    Ok(created_target) => {
                        if let Some(id) = created_target["targetId"].as_str() {
                            log::info!("Chrome had no page targets; created {id} at {start_url}");
                            return Ok(id.to_string());
                        }
                    }
                    Err(e) => log::warn!("Target.createTarget after empty target list failed: {e}"),
                }
            }
            if tokio::time::Instant::now() >= deadline {
                return Err(BrowserError::NoPageTarget);
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    }

    /// Connects to an already-running Chrome on `port` and builds a [`Live`] session.
    async fn connect_live(cfg: &ChromeLaunchConfig, port: u16) -> Result<Live, BrowserError> {
        let version = super::http::get_json(port, "/json/version", Duration::from_secs(2)).await?;
        let ws = version["webSocketDebuggerUrl"]
            .as_str()
            .ok_or_else(|| BrowserError::Other("Chrome debugging endpoint had no webSocketDebuggerUrl".into()))?;
        let session = Arc::new(CleanCdpSession::connect(ws).await?);
        let target_id = Self::find_page_target(&session, &cfg.start_url).await?;
        let attached = session
            .send("Target.attachToTarget", json!({ "targetId": target_id, "flatten": true }), None)
            .await?;
        let page_session = attached["sessionId"]
            .as_str()
            .ok_or_else(|| BrowserError::Other("attachToTarget returned no sessionId".into()))?
            .to_string();
        let mut ua_override = None;
        if cfg.invisible {
            let v = session.send("Browser.getVersion", json!({}), None).await?;
            ua_override = v["userAgent"].as_str().and_then(headless_user_agent_override);
            if let Some(over) = &ua_override {
                session.send("Emulation.setUserAgentOverride", over.clone(), Some(&page_session)).await?;
            }
        }
        // Always navigate on attach/reuse so a stuck login (or blank) page is replaced with start_url.
        let nav = session.send("Page.navigate", json!({ "url": cfg.start_url }), Some(&page_session)).await?;
        if let Some(err) = nav["errorText"].as_str() {
            return Err(BrowserError::Other(format!("navigation failed: {err}")));
        }
        Ok(Live {
            session,
            target_id,
            page_session,
            profile_dir: cfg.profile_dir.clone(),
            ua_override,
        })
    }

    /// Attaches to a Chrome that already holds this profile (CDP reuse). Returns `Ok(true)` when attached.
    async fn try_attach_existing(&mut self, cfg: &ChromeLaunchConfig) -> Result<bool, BrowserError> {
        let Some(found) = launcher::discover_attachable_chrome(&cfg.profile_dir).await else {
            return Ok(false);
        };
        log::info!(
            "reusing Chrome already on profile {} (pid={}, port={})",
            cfg.profile_dir.display(),
            found.pid,
            found.port
        );
        match Self::connect_live(cfg, found.port).await {
            Ok(live) => {
                let pid = if found.pid > 0 {
                    found.pid
                } else {
                    launcher::find_processes_for_profile(&cfg.profile_dir)
                        .into_iter()
                        .next()
                        .map(|(p, _)| p)
                        .unwrap_or(0)
                };
                if pid > 0 {
                    let _ = launcher::write_record(&StaleRecord {
                        pid,
                        port: found.port,
                        profile_dir: cfg.profile_dir.display().to_string(),
                    });
                    if let Some(child) = launcher::adopt_running_chrome(pid) {
                        *self.child.lock().unwrap() = Some(child);
                    } else {
                        *self.child.lock().unwrap() = None;
                    }
                } else {
                    *self.child.lock().unwrap() = None;
                }
                self.live = Some(live);
                Ok(true)
            }
            Err(e) => {
                log::warn!(
                    "attach to existing Chrome on port {} failed ({e}); will spawn if possible",
                    found.port
                );
                Ok(false)
            }
        }
    }
}

impl Drop for ChromeCdpDriver {
    fn drop(&mut self) {
        // Last resort only (panic or abrupt teardown). Normal exit goes through close_gracefully.
        if let Some(mut c) = self.child.lock().unwrap().take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

#[async_trait::async_trait]
impl BrowserDriver for ChromeCdpDriver {
    async fn launch(&mut self, cfg: ChromeLaunchConfig) -> Result<(), BrowserError> {
        if self.live.is_some() && self.is_running() {
            return Err(BrowserError::AlreadyRunning);
        }
        self.live = None;
        *self.child.lock().unwrap() = None;

        // Another Chrome already on this profile → attach to its CDP instead of spawning a doomed second process.
        // Soft-recovers stuck windows with zero page targets via Target.createTarget + navigate.
        if self.try_attach_existing(&cfg).await? {
            return Ok(());
        }

        // Dead leftovers / no-CDP holders first. If a CDP-alive Chrome still blocked attach (empty
        // targets that refused createTarget), force-reclaim so spawn is not exit-0 forever.
        launcher::reclaim_stale_chrome(&cfg.profile_dir).await;
        launcher::reclaim_unattachable_chrome(&cfg.profile_dir).await;
        if launcher::discover_attachable_chrome(&cfg.profile_dir).await.is_some() {
            log::warn!(
                "Chrome on {} still answers CDP but attach failed; force-reclaiming for a clean spawn",
                cfg.profile_dir.display()
            );
            launcher::force_reclaim_profile_owners(&cfg.profile_dir).await;
        }
        let cleared = launcher::clear_stale_profile_locks(&cfg.profile_dir);
        if cleared > 0 {
            log::info!(
                "cleared {cleared} stale Chrome profile lock(s) under {}",
                cfg.profile_dir.display()
            );
        }

        let port = launcher::allocate_loopback_port()?;
        let child = match launcher::spawn_clean_chrome(&cfg, port) {
            Ok(c) => c,
            Err(e) => {
                // Launch Services timeout / spawn failure while another Chrome grabbed the profile.
                if self.try_attach_existing(&cfg).await? {
                    return Ok(());
                }
                return Err(e);
            }
        };
        launcher::write_record(&StaleRecord {
            pid: child.id(),
            port,
            profile_dir: cfg.profile_dir.display().to_string(),
        })?;
        *self.child.lock().unwrap() = Some(child);

        let result: Result<Live, BrowserError> = async {
            let _version = self.wait_for_endpoint(port).await?;
            Self::connect_live(&cfg, port).await
        }
        .await;

        match result {
            Ok(live) => {
                self.live = Some(live);
                Ok(())
            }
            Err(e) => {
                // Profile lock → second Chrome exits 0 immediately; attach to the process that kept the profile.
                let early = matches!(
                    &e,
                    BrowserError::ChromeExitedEarly(_) | BrowserError::Timeout(_) | BrowserError::NoPageTarget
                );
                if early {
                    if let Some(mut c) = self.take_child() {
                        let _ = c.kill();
                        let _ = c.wait();
                    }
                    if self.try_attach_existing(&cfg).await.unwrap_or(false) {
                        return Ok(());
                    }
                } else if let Some(mut c) = self.take_child() {
                    let _ = c.kill();
                    let _ = c.wait();
                }
                launcher::clear_record(&cfg.profile_dir);
                Err(e)
            }
        }
    }

    fn is_running(&self) -> bool {
        self.live.as_ref().map(|l| !l.session.is_closed()).unwrap_or(false)
    }

    async fn navigate(&self, url: &str) -> Result<(), BrowserError> {
        let r = self.page_call("Page.navigate", json!({ "url": url })).await?;
        if let Some(err) = r["errorText"].as_str() {
            return Err(BrowserError::Other(format!("navigation failed: {err}")));
        }
        *self.world.lock().unwrap() = None;
        self.wait_until_loaded().await
    }

    async fn current_url(&self) -> Result<String, BrowserError> {
        let l = self.live()?;
        let r = l.session.send("Target.getTargetInfo", json!({ "targetId": l.target_id }), None).await?;
        Ok(r["targetInfo"]["url"].as_str().unwrap_or_default().to_string())
    }

    async fn eval_json(&self, expression: &str) -> Result<Value, BrowserError> {
        let cached = *self.world.lock().unwrap();
        if let Some(ctx) = cached {
            match self.evaluate_in_world(expression, ctx).await {
                Err(BrowserError::CdpProtocol { .. }) => {}
                other => return other,
            }
        }
        let ctx = self.create_world().await?;
        self.evaluate_in_world(expression, ctx).await
    }

    async fn screenshot_png(&self) -> Result<Vec<u8>, BrowserError> {
        let r = self.page_call("Page.captureScreenshot", json!({ "format": "png" })).await?;
        let data = r["data"].as_str().ok_or_else(|| BrowserError::Other("screenshot had no data".into()))?;
        base64::engine::general_purpose::STANDARD
            .decode(data)
            .map_err(|e| BrowserError::Other(format!("bad screenshot encoding: {e}")))
    }

    async fn ax_tree(&self, max_depth: Option<u32>) -> Result<Value, BrowserError> {
        let params = match max_depth {
            Some(d) => json!({ "depth": d }),
            None => json!({}),
        };
        self.page_call("Accessibility.getFullAXTree", params).await
    }

    async fn click_point(&self, x: f64, y: f64) -> Result<(), BrowserError> {
        self.page_call("Input.dispatchMouseEvent", json!({ "type": "mouseMoved", "x": x, "y": y })).await?;
        self.page_call(
            "Input.dispatchMouseEvent",
            json!({ "type": "mousePressed", "x": x, "y": y, "button": "left", "clickCount": 1 }),
        )
        .await?;
        self.page_call(
            "Input.dispatchMouseEvent",
            json!({ "type": "mouseReleased", "x": x, "y": y, "button": "left", "clickCount": 1 }),
        )
        .await?;
        Ok(())
    }

    async fn wheel_scroll(&self, x: f64, y: f64, delta_y: f64) -> Result<(), BrowserError> {
        self.wheel_scroll_with_timeout(x, y, delta_y, WHEEL_TIMEOUT).await
    }

    async fn insert_text(&self, text: &str) -> Result<(), BrowserError> {
        self.page_call("Input.insertText", json!({ "text": text })).await?;
        Ok(())
    }

    async fn bring_to_front(&self) -> Result<(), BrowserError> {
        self.page_call("Page.bringToFront", json!({})).await?;
        Ok(())
    }

    async fn export_cookies(&self) -> Result<Vec<Value>, BrowserError> {
        let l = self.live()?;
        let res = l.session.send("Storage.getCookies", json!({}), None).await?;
        Ok(res["cookies"].as_array().cloned().unwrap_or_default())
    }

    async fn import_cookies(&self, cookies: &[Value]) -> Result<(), BrowserError> {
        if cookies.is_empty() {
            return Ok(());
        }
        let l = self.live()?;
        let sanitized: Vec<Value> = cookies
            .iter()
            .filter_map(|c| {
                let name = c.get("name").and_then(Value::as_str)?;
                let value = c.get("value").and_then(Value::as_str)?;
                if name.is_empty() {
                    return None;
                }
                let mut obj = serde_json::Map::new();
                obj.insert("name".into(), json!(name));
                obj.insert("value".into(), json!(value));
                for key in ["domain", "path", "sameSite", "priority", "sourceScheme"] {
                    if let Some(v) = c.get(key).filter(|v| !v.is_null()) {
                        obj.insert(key.into(), v.clone());
                    }
                }
                for key in ["secure", "httpOnly", "sameParty"] {
                    if let Some(b) = c.get(key).and_then(Value::as_bool) {
                        obj.insert(key.into(), json!(b));
                    }
                }
                if let Some(exp) = c.get("expires").and_then(Value::as_f64) {
                    if exp > 0.0 {
                        obj.insert("expires".into(), json!(exp));
                    }
                }
                if let Some(pk) = c.get("partitionKey").filter(|v| !v.is_null()) {
                    obj.insert("partitionKey".into(), pk.clone());
                }
                Some(Value::Object(obj))
            })
            .collect();
        if !sanitized.is_empty() {
            l.session.send("Storage.setCookies", json!({ "cookies": sanitized }), None).await?;
        }
        Ok(())
    }

    async fn set_bounds(&self, bounds: WindowBounds) -> Result<(), BrowserError> {
        let l = self.live()?;
        let window_id = self.window_id(l).await?;
        l.session
            .send(
                "Browser.setWindowBounds",
                json!({
                    "windowId": window_id,
                    "bounds": {
                        "left": bounds.left, "top": bounds.top,
                        "width": bounds.width, "height": bounds.height,
                        "windowState": "normal"
                    }
                }),
                None,
            )
            .await?;
        Ok(())
    }

    async fn get_bounds(&self) -> Result<WindowBounds, BrowserError> {
        let l = self.live()?;
        let window_id = self.window_id(l).await?;
        let r = l.session.send("Browser.getWindowBounds", json!({ "windowId": window_id }), None).await?;
        let b = &r["bounds"];
        let num = |k: &str| b[k].as_i64().ok_or_else(|| BrowserError::Other(format!("window bounds had no {k}")));
        Ok(WindowBounds {
            left: num("left")? as i32,
            top: num("top")? as i32,
            width: num("width")?.max(0) as u32,
            height: num("height")?.max(0) as u32,
        })
    }

    async fn set_file_input_files(&self, selector: &str, paths: &[PathBuf]) -> Result<(), BrowserError> {
        let doc = self.page_call("DOM.getDocument", json!({ "depth": 0 })).await?;
        let root = doc["root"]["nodeId"].as_i64().ok_or_else(|| BrowserError::Other("DOM.getDocument returned no root".into()))?;
        let found = self.page_call("DOM.querySelector", json!({ "nodeId": root, "selector": selector })).await?;
        let node = found["nodeId"].as_i64().unwrap_or(0);
        if node == 0 {
            return Err(BrowserError::Other(format!("file input not found: {selector}")));
        }
        let files: Vec<String> = paths.iter().map(|p| p.display().to_string()).collect();
        self.page_call("DOM.setFileInputFiles", json!({ "files": files, "nodeId": node })).await?;
        Ok(())
    }

    async fn close_gracefully(&mut self) -> Result<(), BrowserError> {
        let Some(live) = self.live.take() else {
            if let Some(mut c) = self.take_child() {
                let _ = c.kill();
                let _ = c.wait();
            }
            return Ok(());
        };
        *self.world.lock().unwrap() = None;

        // Browser.close tears the socket down mid-reply, so a Disconnected error here means success.
        let _ = live.session.send("Browser.close", json!({}), None).await;

        let mut child = self.take_child();
        let mut exited_cleanly = child.is_none();
        if let Some(c) = child.as_mut() {
            let deadline = tokio::time::Instant::now() + CLOSE_WAIT;
            while tokio::time::Instant::now() < deadline {
                if c.try_wait()?.is_some() {
                    exited_cleanly = true;
                    break;
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            if !exited_cleanly {
                let _ = c.kill();
                let _ = c.wait();
            }
        }
        launcher::clear_record(&live.profile_dir);
        if exited_cleanly {
            Ok(())
        } else {
            Err(BrowserError::Timeout("Chrome did not exit after Browser.close; it was terminated".into()))
        }
    }

    async fn capture_analytics_page(&self, req: AnalyticsPageRequest) -> Result<AnalyticsPageCapture, BrowserError> {
        let l = self.live()?;
        let created = l
            .session
            .send("Target.createTarget", json!({ "url": "about:blank", "background": true }), None)
            .await?;
        let tab_target_id = created["targetId"]
            .as_str()
            .ok_or_else(|| BrowserError::Other("Target.createTarget returned no targetId".into()))?
            .to_string();

        // Scout reply reads wrap this in `tokio::time::timeout`. Cancel must still close the tab:
        // `CloseTabOnDrop` spawns `Target.closeTarget` if the future is dropped mid-flight.
        let closer = CloseTabOnDrop::new(Arc::clone(&l.session), tab_target_id.clone());
        let outcome = self.run_analytics_tab(&l.session, &tab_target_id, l.ua_override.as_ref(), req).await;
        closer.close().await;
        outcome
    }
}

/// Closes a background analytics/reply tab even when the capture future is cancelled.
///
/// Normal returns call [`CloseTabOnDrop::close`], which takes the id then awaits a spawned
/// `Target.closeTarget` (so cancelling that await still leaves the close running). Drop covers
/// the timeout path used by `scout::replies::read_reply_authors`.
struct CloseTabOnDrop {
    session: Arc<CleanCdpSession>,
    target_id: Option<String>,
}

impl CloseTabOnDrop {
    fn new(session: Arc<CleanCdpSession>, target_id: String) -> Self {
        Self { session, target_id: Some(target_id) }
    }

    async fn close(mut self) {
        let Some(id) = self.target_id.take() else { return };
        let session = Arc::clone(&self.session);
        let _ = tokio::spawn(async move {
            let _ = session.send("Target.closeTarget", json!({ "targetId": id }), None).await;
        })
        .await;
    }
}

impl Drop for CloseTabOnDrop {
    fn drop(&mut self) {
        let Some(id) = self.target_id.take() else { return };
        let session = Arc::clone(&self.session);
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn(async move {
                let _ = session.send("Target.closeTarget", json!({ "targetId": id }), None).await;
            });
        }
    }
}

impl ChromeCdpDriver {
    async fn eval_in_session(session: &CleanCdpSession, sid: &str, expression: &str) -> Result<Value, BrowserError> {
        let tree = session.send("Page.getFrameTree", json!({}), Some(sid)).await?;
        let frame_id = tree["frameTree"]["frame"]["id"]
            .as_str()
            .ok_or_else(|| BrowserError::Other("analytics tab had no main frame".into()))?;
        let world = session
            .send(
                "Page.createIsolatedWorld",
                json!({ "frameId": frame_id, "worldName": "sgh-analytics-isolated" }),
                Some(sid),
            )
            .await?;
        let ctx = world["executionContextId"]
            .as_i64()
            .ok_or_else(|| BrowserError::Other("no executionContextId for analytics tab".into()))?;
        let r = session
            .send(
                "Runtime.evaluate",
                json!({ "expression": expression, "contextId": ctx, "returnByValue": true, "awaitPromise": true }),
                Some(sid),
            )
            .await?;
        if let Some(ex) = r.get("exceptionDetails") {
            let msg = ex["exception"]["description"]
                .as_str()
                .or_else(|| ex["text"].as_str())
                .unwrap_or("analytics script threw")
                .to_string();
            return Err(BrowserError::Evaluation(msg));
        }
        Ok(r["result"]["value"].clone())
    }

    async fn run_analytics_tab(
        &self,
        session: &CleanCdpSession,
        tab_target_id: &str,
        ua_override: Option<&Value>,
        req: AnalyticsPageRequest,
    ) -> Result<AnalyticsPageCapture, BrowserError> {
        let attached = session
            .send("Target.attachToTarget", json!({ "targetId": tab_target_id, "flatten": true }), None)
            .await?;
        let sid = attached["sessionId"]
            .as_str()
            .ok_or_else(|| BrowserError::Other("attachToTarget on analytics tab returned no sessionId".into()))?
            .to_string();
        if let Some(over) = ua_override {
            session.send("Emulation.setUserAgentOverride", over.clone(), Some(&sid)).await?;
        }

        let mut events_rx = session.subscribe_events();
        let filters: Vec<String> = req.network_url_filters.iter().map(|f| f.to_lowercase()).collect();

        // Enable Network ONLY on this dedicated analytics tab (ANL-04).
        if !filters.is_empty() {
            let _ = session.send("Network.enable", json!({}), Some(&sid)).await;
        }

        let nav_res = session.send("Page.navigate", json!({ "url": req.url }), Some(&sid)).await;
        if let Err(e) = nav_res {
            let _ = session.send("Network.disable", json!({}), Some(&sid)).await;
            return Err(e);
        }
        if let Ok(r) = &nav_res {
            if let Some(err) = r["errorText"].as_str() {
                let _ = session.send("Network.disable", json!({}), Some(&sid)).await;
                return Err(BrowserError::Other(format!("analytics navigation failed: {err}")));
            }
        }

        let mut matched: Vec<(String, String, i64)> = Vec::new();
        let load_deadline = tokio::time::Instant::now() + Duration::from_secs(20);
        loop {
            while let Ok(ev) = events_rx.try_recv() {
                collect_network_event(&ev, &sid, &filters, &mut matched);
            }
            if let Ok(Value::String(state)) = Self::eval_in_session(session, &sid, "document.readyState").await {
                if state == "complete" {
                    break;
                }
            }
            if tokio::time::Instant::now() >= load_deadline {
                break;
            }
            tokio::time::sleep(Duration::from_millis(150)).await;
        }

        if req.settle_ms > 0 {
            let settle_deadline = tokio::time::Instant::now() + Duration::from_millis(req.settle_ms);
            while tokio::time::Instant::now() < settle_deadline {
                let remaining = settle_deadline.saturating_duration_since(tokio::time::Instant::now());
                match tokio::time::timeout(remaining, events_rx.recv()).await {
                    Ok(Ok(ev)) => collect_network_event(&ev, &sid, &filters, &mut matched),
                    Ok(Err(tokio::sync::broadcast::error::RecvError::Lagged(_))) => continue,
                    _ => break,
                }
            }
        }
        while let Ok(ev) = events_rx.try_recv() {
            collect_network_event(&ev, &sid, &filters, &mut matched);
        }

        // Optional read-only range-selector click (e.g. selecting 7D / 4W on X Creator Analytics).
        if let Some(locator_js) = &req.pre_click_locator_js {
            if let Ok(loc) = Self::eval_in_session(session, &sid, locator_js).await {
                let found = loc["found"].as_bool().unwrap_or(false);
                let already = loc["alreadySelected"].as_bool().unwrap_or(false);
                if found && !already {
                    if let (Some(x), Some(y)) = (loc["x"].as_f64(), loc["y"].as_f64()) {
                        if x.is_finite() && y.is_finite() {
                            matched.clear();
                            let click_timeout = Duration::from_secs(4);
                            let _ = session
                                .send_with_timeout(
                                    "Input.dispatchMouseEvent",
                                    json!({ "type": "mouseMoved", "x": x, "y": y }),
                                    Some(&sid),
                                    click_timeout,
                                )
                                .await;
                            let _ = session
                                .send_with_timeout(
                                    "Input.dispatchMouseEvent",
                                    json!({ "type": "mousePressed", "x": x, "y": y, "button": "left", "clickCount": 1 }),
                                    Some(&sid),
                                    click_timeout,
                                )
                                .await;
                            let _ = session
                                .send_with_timeout(
                                    "Input.dispatchMouseEvent",
                                    json!({ "type": "mouseReleased", "x": x, "y": y, "button": "left", "clickCount": 1 }),
                                    Some(&sid),
                                    click_timeout,
                                )
                                .await;

                            if req.post_click_settle_ms > 0 {
                                let post_deadline = tokio::time::Instant::now()
                                    + Duration::from_millis(req.post_click_settle_ms);
                                while tokio::time::Instant::now() < post_deadline {
                                    let remaining =
                                        post_deadline.saturating_duration_since(tokio::time::Instant::now());
                                    match tokio::time::timeout(remaining, events_rx.recv()).await {
                                        Ok(Ok(ev)) => collect_network_event(&ev, &sid, &filters, &mut matched),
                                        Ok(Err(tokio::sync::broadcast::error::RecvError::Lagged(_))) => continue,
                                        _ => break,
                                    }
                                }
                            }
                            while let Ok(ev) = events_rx.try_recv() {
                                collect_network_event(&ev, &sid, &filters, &mut matched);
                            }
                        }
                    }
                }
            }
        }

        let mut network_responses = Vec::new();
        for (request_id, url, status) in matched {
            if let Ok(body_val) = session
                .send("Network.getResponseBody", json!({ "requestId": request_id }), Some(&sid))
                .await
            {
                let raw_body = body_val["body"].as_str().unwrap_or_default();
                let body = if body_val["base64Encoded"].as_bool().unwrap_or(false) {
                    base64::engine::general_purpose::STANDARD
                        .decode(raw_body)
                        .ok()
                        .and_then(|bytes| String::from_utf8(bytes).ok())
                        .unwrap_or_default()
                } else {
                    raw_body.to_string()
                };
                network_responses.push(CapturedNetworkResponse { url, status, body });
            }
        }

        let dom_result = Self::eval_in_session(session, &sid, &req.dom_script)
            .await
            .unwrap_or(Value::Null);
        let final_url = session
            .send("Target.getTargetInfo", json!({ "targetId": tab_target_id }), None)
            .await
            .ok()
            .and_then(|v| v["targetInfo"]["url"].as_str().map(ToString::to_string))
            .filter(|u| !u.is_empty())
            .unwrap_or(req.url);

        let _ = session.send("Network.disable", json!({}), Some(&sid)).await;

        Ok(AnalyticsPageCapture {
            final_url,
            used_dedicated_tab: true,
            network_responses,
            dom_result,
        })
    }
}

fn collect_network_event(ev: &Value, sid: &str, filters: &[String], out: &mut Vec<(String, String, i64)>) {
    if ev.get("method").and_then(Value::as_str) != Some("Network.responseReceived") {
        return;
    }
    if let Some(ev_sid) = ev.get("sessionId").and_then(Value::as_str) {
        if ev_sid != sid {
            return;
        }
    }
    let Some(params) = ev.get("params") else { return };
    let Some(url) = params["response"]["url"].as_str() else { return };
    let lower = url.to_lowercase();
    if !filters.is_empty() && !filters.iter().any(|f| lower.contains(f)) {
        return;
    }
    let Some(req_id) = params["requestId"].as_str() else { return };
    let status = params["response"]["status"].as_i64().unwrap_or(0);
    if !out.iter().any(|(id, _, _)| id == req_id) {
        out.push((req_id.to_string(), url.to_string(), status));
    }
}

/// `Emulation.setUserAgentOverride` params that make headless Chrome look like the same desktop Chrome in both
/// the `User-Agent` header and the client hints; `None` when the user agent is already clean.
fn headless_user_agent_override(ua: &str) -> Option<Value> {
    if !ua.contains("HeadlessChrome/") {
        return None;
    }
    let clean = ua.replace("HeadlessChrome/", "Chrome/");
    let full = clean.split("Chrome/").nth(1).and_then(|r| r.split_whitespace().next()).unwrap_or("").to_string();
    let major = full.split('.').next().unwrap_or("").to_string();
    let (platform, platform_version, architecture) = if cfg!(target_os = "macos") {
        ("macOS", "15.0.0", if cfg!(target_arch = "aarch64") { "arm" } else { "x86" })
    } else if cfg!(target_os = "windows") {
        ("Windows", "10.0.0", "x86")
    } else {
        ("Linux", "", "x86")
    };
    Some(json!({
        "userAgent": clean,
        "userAgentMetadata": {
            "brands": [
                { "brand": "Chromium", "version": major },
                { "brand": "Google Chrome", "version": major },
                { "brand": "Not_A Brand", "version": "24" },
            ],
            "fullVersion": full,
            "platform": platform,
            "platformVersion": platform_version,
            "architecture": architecture,
            "model": "",
            "mobile": false,
        },
    }))
}

#[cfg(test)]
mod tests {
    use super::super::cdp::test_server;
    use super::*;

    #[test]
    fn headless_user_agent_is_replaced_in_header_and_client_hints() {
        let ua = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) HeadlessChrome/159.0.8154.59 Safari/537.36";
        let over = headless_user_agent_override(ua).unwrap();
        let clean = over["userAgent"].as_str().unwrap();
        assert!(!clean.contains("Headless") && clean.contains("Chrome/159.0.8154.59"));
        assert_eq!(over["userAgentMetadata"]["fullVersion"], "159.0.8154.59");
        let brands = over["userAgentMetadata"]["brands"].as_array().unwrap();
        assert!(brands.iter().all(|b| !b["brand"].as_str().unwrap().contains("Headless")));
        assert!(brands.iter().any(|b| b["brand"] == "Google Chrome" && b["version"] == "159"));
        assert!(headless_user_agent_override(clean).is_none());
    }

    /// Builds a driver already attached to a fake CDP endpoint, as `launch` would leave it.
    async fn attached_driver(
        respond: impl Fn(&Value) -> Value + Send + Sync + 'static,
    ) -> (ChromeCdpDriver, Arc<StdMutex<Vec<Value>>>) {
        let fake = test_server::spawn(respond).await;
        let session = Arc::new(CleanCdpSession::connect(&fake.url).await.unwrap());
        let mut driver = ChromeCdpDriver::new();
        driver.live = Some(Live {
            session,
            target_id: "T1".into(),
            page_session: "S1".into(),
            profile_dir: std::env::temp_dir().join("sgh-test-profile"),
            ua_override: None,
        });
        (driver, fake.received)
    }

    fn methods(rec: &Arc<StdMutex<Vec<Value>>>) -> Vec<String> {
        rec.lock().unwrap().iter().map(|r| r["method"].as_str().unwrap().to_string()).collect()
    }

    #[tokio::test]
    async fn eval_uses_isolated_world_without_runtime_enable() {
        let (d, rec) = attached_driver(|req| match req["method"].as_str().unwrap() {
            "Page.getFrameTree" => json!({ "result": { "frameTree": { "frame": { "id": "F1" } } } }),
            "Page.createIsolatedWorld" => json!({ "result": { "executionContextId": 7 } }),
            "Runtime.evaluate" => json!({ "result": { "result": { "type": "number", "value": 42 } } }),
            _ => json!({ "result": {} }),
        })
        .await;
        assert_eq!(d.eval_json("6*7").await.unwrap(), json!(42));
        assert_eq!(d.eval_json("6*7").await.unwrap(), json!(42));
        let m = methods(&rec);
        assert_eq!(m, vec!["Page.getFrameTree", "Page.createIsolatedWorld", "Runtime.evaluate", "Runtime.evaluate"]);
        assert!(!m.iter().any(|x| x == "Runtime.enable"));
        let eval = rec.lock().unwrap().iter().find(|r| r["method"] == "Runtime.evaluate").cloned().unwrap();
        assert_eq!(eval["sessionId"], "S1");
        assert_eq!(eval["params"]["contextId"], 7);
        assert_eq!(eval["params"]["returnByValue"], true);
    }

    #[tokio::test]
    async fn eval_recreates_world_after_navigation_invalidates_it() {
        let calls = Arc::new(StdMutex::new(0u32));
        let c2 = calls.clone();
        let (d, rec) = attached_driver(move |req| match req["method"].as_str().unwrap() {
            "Page.getFrameTree" => json!({ "result": { "frameTree": { "frame": { "id": "F1" } } } }),
            "Page.createIsolatedWorld" => json!({ "result": { "executionContextId": 9 } }),
            "Runtime.evaluate" => {
                let mut n = c2.lock().unwrap();
                *n += 1;
                if *n == 2 {
                    json!({ "error": { "code": -32000, "message": "Cannot find context with specified id" } })
                } else {
                    json!({ "result": { "result": { "value": "ok" } } })
                }
            }
            _ => json!({ "result": {} }),
        })
        .await;
        d.eval_json("1").await.unwrap();
        assert_eq!(d.eval_json("1").await.unwrap(), json!("ok"));
        assert_eq!(methods(&rec).iter().filter(|m| *m == "Page.createIsolatedWorld").count(), 2);
    }

    #[tokio::test]
    async fn script_exceptions_surface_as_errors() {
        let (d, _) = attached_driver(|req| match req["method"].as_str().unwrap() {
            "Page.getFrameTree" => json!({ "result": { "frameTree": { "frame": { "id": "F" } } } }),
            "Page.createIsolatedWorld" => json!({ "result": { "executionContextId": 1 } }),
            _ => json!({ "result": { "exceptionDetails": { "text": "Uncaught", "exception": { "description": "ReferenceError: nope" } } } }),
        })
        .await;
        let e = d.eval_json("nope").await.unwrap_err();
        assert!(e.to_string().contains("ReferenceError"));
    }

    #[tokio::test]
    async fn input_events_are_sent_on_the_page_session() {
        let (d, rec) = attached_driver(|_| json!({ "result": {} })).await;
        d.click_point(10.0, 20.0).await.unwrap();
        d.wheel_scroll(5.0, 5.0, 300.0).await.unwrap();
        d.insert_text("hello").await.unwrap();
        let sent = rec.lock().unwrap().clone();
        let types: Vec<_> = sent.iter().filter_map(|r| r["params"]["type"].as_str()).collect();
        assert_eq!(types, vec!["mouseMoved", "mousePressed", "mouseReleased", "mouseWheel"]);
        assert!(sent.iter().all(|r| r["sessionId"] == "S1"));
        assert_eq!(sent.last().unwrap()["method"], "Input.insertText");
    }

    #[tokio::test]
    async fn screenshot_decodes_base64() {
        let (d, _) = attached_driver(|_| json!({ "result": { "data": "iVBORw0K" } })).await;
        assert_eq!(d.screenshot_png().await.unwrap(), vec![0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a]);
    }

    #[tokio::test]
    async fn set_bounds_resolves_window_id_first() {
        let (d, rec) = attached_driver(|req| match req["method"].as_str().unwrap() {
            "Browser.getWindowForTarget" => json!({ "result": { "windowId": 3 } }),
            _ => json!({ "result": {} }),
        })
        .await;
        d.set_bounds(WindowBounds { left: 600, top: 40, width: 500, height: 800 }).await.unwrap();
        let sent = rec.lock().unwrap().clone();
        assert_eq!(sent[1]["method"], "Browser.setWindowBounds");
        assert_eq!(sent[1]["params"]["windowId"], 3);
        assert_eq!(sent[1]["params"]["bounds"]["width"], 500);
        assert!(sent[1].get("sessionId").is_none(), "browser-level call has no page session");
    }

    #[tokio::test]
    async fn get_bounds_reads_the_window_rect() {
        let (d, rec) = attached_driver(|req| match req["method"].as_str().unwrap() {
            "Browser.getWindowForTarget" => json!({ "result": { "windowId": 3 } }),
            "Browser.getWindowBounds" => {
                json!({ "result": { "bounds": { "left": 700, "top": 30, "width": 480, "height": 820, "windowState": "normal" } } })
            }
            _ => json!({ "result": {} }),
        })
        .await;
        assert_eq!(d.get_bounds().await.unwrap(), WindowBounds { left: 700, top: 30, width: 480, height: 820 });
        assert_eq!(methods(&rec), vec!["Browser.getWindowForTarget", "Browser.getWindowBounds"]);
    }

    #[tokio::test]
    async fn attaches_files_without_enabling_domains_or_runtime() {
        let (d, rec) = attached_driver(|req| match req["method"].as_str().unwrap() {
            "DOM.getDocument" => json!({ "result": { "root": { "nodeId": 1 } } }),
            "DOM.querySelector" => json!({ "result": { "nodeId": 9 } }),
            _ => json!({ "result": {} }),
        })
        .await;
        d.set_file_input_files("input[type=file]", &[PathBuf::from("/tmp/a.png")]).await.unwrap();
        let sent = rec.lock().unwrap().clone();
        let m = methods(&rec);
        assert_eq!(m, vec!["DOM.getDocument", "DOM.querySelector", "DOM.setFileInputFiles"]);
        assert_eq!(sent[2]["params"]["nodeId"], 9);
        assert_eq!(sent[2]["params"]["files"][0], "/tmp/a.png");
        assert_eq!(sent[2]["sessionId"], "S1");
    }

    #[tokio::test]
    async fn missing_file_input_is_an_error() {
        let (d, _rec) = attached_driver(|req| match req["method"].as_str().unwrap() {
            "DOM.getDocument" => json!({ "result": { "root": { "nodeId": 1 } } }),
            "DOM.querySelector" => json!({ "result": { "nodeId": 0 } }),
            _ => json!({ "result": {} }),
        })
        .await;
        assert!(d.set_file_input_files("input", &[PathBuf::from("/tmp/a.png")]).await.is_err());
    }

    #[tokio::test]
    async fn close_gracefully_sends_browser_close_and_clears_state() {
        let (mut d, rec) = attached_driver(|_| json!({ "result": {} })).await;
        d.close_gracefully().await.unwrap();
        assert_eq!(methods(&rec), vec!["Browser.close"]);
        assert!(!d.is_running());
        assert!(matches!(d.eval_json("1").await, Err(BrowserError::Disconnected)));
        d.close_gracefully().await.unwrap();
    }

    #[tokio::test]
    async fn unlaunched_driver_reports_disconnected() {
        let d = ChromeCdpDriver::new();
        assert!(!d.is_running());
        assert!(matches!(d.navigate("https://x.com").await, Err(BrowserError::Disconnected)));
    }

    #[tokio::test]
    async fn analytics_capture_uses_dedicated_tab_and_keeps_feed_untouched() {
        let (d, rec) = attached_driver(|req| match req["method"].as_str().unwrap() {
            "Target.createTarget" => json!({ "result": { "targetId": "TAB_ANL" } }),
            "Target.attachToTarget" => json!({ "result": { "sessionId": "S_ANL" } }),
            "Target.getTargetInfo" => json!({ "result": { "targetInfo": { "url": "https://x.com/i/account_analytics" } } }),
            "Page.getFrameTree" => json!({ "result": { "frameTree": { "frame": { "id": "F_ANL" } } } }),
            "Page.createIsolatedWorld" => json!({ "result": { "executionContextId": 42 } }),
            "Runtime.evaluate" => {
                if req["params"]["expression"] == "document.readyState" {
                    json!({ "result": { "result": { "type": "string", "value": "complete" } } })
                } else {
                    json!({ "result": { "result": { "value": { "impressions": 12000 } } } })
                }
            }
            _ => json!({ "result": {} }),
        })
        .await;

        let cap = d
            .capture_analytics_page(AnalyticsPageRequest {
                url: "https://x.com/i/account_analytics".into(),
                network_url_filters: vec!["AccountOverviewQuery".into()],
                dom_script: "({ impressions: 12000 })".into(),
                settle_ms: 0,
                ..Default::default()
            })
            .await
            .unwrap();

        assert!(cap.used_dedicated_tab);
        assert_eq!(cap.dom_result["impressions"], 12000);

        let sent = rec.lock().unwrap().clone();
        let m = methods(&rec);
        assert!(m.contains(&"Target.createTarget".to_string()));
        assert!(m.contains(&"Network.enable".to_string()));
        assert!(m.contains(&"Network.disable".to_string()));
        assert!(m.contains(&"Target.closeTarget".to_string()));
        assert!(!m.iter().any(|x| x == "Runtime.enable"));
        // Main feed session S1 was never touched!
        assert!(sent.iter().all(|r| r.get("sessionId").and_then(Value::as_str) != Some("S1")));
    }

    #[tokio::test]
    async fn analytics_tab_is_closed_when_capture_times_out() {
        // Mirrors scout/replies.rs: an outer timeout cancels capture mid-load. Before CloseTabOnDrop,
        // that skipped Target.closeTarget and leaked the status tab in the Scout browser.
        let (d, rec) = attached_driver(|req| match req["method"].as_str().unwrap() {
            "Target.createTarget" => json!({ "result": { "targetId": "TAB_TO" } }),
            "Target.attachToTarget" => json!({ "result": { "sessionId": "S_TO" } }),
            "Page.getFrameTree" => json!({ "result": { "frameTree": { "frame": { "id": "F_TO" } } } }),
            "Page.createIsolatedWorld" => json!({ "result": { "executionContextId": 3 } }),
            "Runtime.evaluate" => json!({ "result": { "result": { "type": "string", "value": "loading" } } }),
            _ => json!({ "result": {} }),
        })
        .await;

        let timed_out = tokio::time::timeout(
            Duration::from_millis(80),
            d.capture_analytics_page(AnalyticsPageRequest {
                url: "https://x.com/a/status/1".into(),
                dom_script: "[]".into(),
                settle_ms: 0,
                ..Default::default()
            }),
        )
        .await;
        assert!(timed_out.is_err(), "capture must still be loading when the outer timeout fires");

        let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
        loop {
            if methods(&rec).iter().any(|m| m == "Target.closeTarget") {
                break;
            }
            if tokio::time::Instant::now() >= deadline {
                panic!("timed-out capture must still send Target.closeTarget; got {:?}", methods(&rec));
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(methods(&rec).contains(&"Target.createTarget".to_string()));
    }

    #[tokio::test]
    async fn analytics_tab_is_closed_when_navigation_fails() {
        let (d, rec) = attached_driver(|req| match req["method"].as_str().unwrap() {
            "Target.createTarget" => json!({ "result": { "targetId": "TAB_ERR" } }),
            "Target.attachToTarget" => json!({ "result": { "sessionId": "S_ERR" } }),
            "Page.navigate" => json!({ "result": { "errorText": "net::ERR_ABORTED" } }),
            _ => json!({ "result": {} }),
        })
        .await;

        let err = d
            .capture_analytics_page(AnalyticsPageRequest {
                url: "https://x.com/a/status/1".into(),
                dom_script: "[]".into(),
                ..Default::default()
            })
            .await
            .unwrap_err();
        assert!(err.to_string().contains("analytics navigation failed"));
        assert!(
            methods(&rec).contains(&"Target.closeTarget".to_string()),
            "failed capture must still close the tab; got {:?}",
            methods(&rec)
        );
    }

    #[tokio::test]
    async fn headless_background_tab_gets_the_clean_user_agent_before_it_navigates() {
        let (mut d, rec) = attached_driver(|req| match req["method"].as_str().unwrap() {
            "Target.createTarget" => json!({ "result": { "targetId": "TAB_R" } }),
            "Target.attachToTarget" => json!({ "result": { "sessionId": "S_R" } }),
            "Page.getFrameTree" => json!({ "result": { "frameTree": { "frame": { "id": "F_R" } } } }),
            "Page.createIsolatedWorld" => json!({ "result": { "executionContextId": 5 } }),
            "Runtime.evaluate" => json!({ "result": { "result": { "type": "string", "value": "complete" } } }),
            _ => json!({ "result": {} }),
        })
        .await;
        let over = headless_user_agent_override("Mozilla/5.0 HeadlessChrome/159.0.8154.59 Safari/537.36").unwrap();
        d.live.as_mut().unwrap().ua_override = Some(over.clone());

        d.capture_analytics_page(AnalyticsPageRequest { url: "https://x.com/a/status/1".into(), dom_script: "[]".into(), ..Default::default() })
            .await
            .unwrap();

        let sent = rec.lock().unwrap().clone();
        let pos = |m: &str| sent.iter().position(|r| r["method"] == m && r["sessionId"] == "S_R").unwrap();
        assert!(pos("Emulation.setUserAgentOverride") < pos("Page.navigate"), "the first request of the tab carries the clean user agent");
        assert_eq!(sent[pos("Emulation.setUserAgentOverride")]["params"], over);
    }

    #[tokio::test]
    async fn visible_browser_tabs_keep_chrome_s_own_user_agent() {
        let (d, rec) = attached_driver(|req| match req["method"].as_str().unwrap() {
            "Target.createTarget" => json!({ "result": { "targetId": "TAB_R" } }),
            "Target.attachToTarget" => json!({ "result": { "sessionId": "S_R" } }),
            "Page.getFrameTree" => json!({ "result": { "frameTree": { "frame": { "id": "F_R" } } } }),
            "Page.createIsolatedWorld" => json!({ "result": { "executionContextId": 5 } }),
            "Runtime.evaluate" => json!({ "result": { "result": { "type": "string", "value": "complete" } } }),
            _ => json!({ "result": {} }),
        })
        .await;
        d.capture_analytics_page(AnalyticsPageRequest { url: "https://x.com/a/status/1".into(), dom_script: "[]".into(), ..Default::default() })
            .await
            .unwrap();
        assert!(!methods(&rec).iter().any(|m| m == "Emulation.setUserAgentOverride"));
    }

    #[tokio::test]
    async fn analytics_capture_clicks_range_locator_when_not_already_selected() {
        let (d, rec) = attached_driver(|req| match req["method"].as_str().unwrap() {
            "Target.createTarget" => json!({ "result": { "targetId": "TAB_ANL" } }),
            "Target.attachToTarget" => json!({ "result": { "sessionId": "S_ANL" } }),
            "Target.getTargetInfo" => json!({ "result": { "targetInfo": { "url": "https://x.com/i/account_analytics" } } }),
            "Page.getFrameTree" => json!({ "result": { "frameTree": { "frame": { "id": "F_ANL" } } } }),
            "Page.createIsolatedWorld" => json!({ "result": { "executionContextId": 42 } }),
            "Runtime.evaluate" => {
                let expr = req["params"]["expression"].as_str().unwrap_or("");
                if expr == "document.readyState" {
                    json!({ "result": { "result": { "type": "string", "value": "complete" } } })
                } else if expr == "LOCATE_7D" {
                    json!({ "result": { "result": { "value": { "found": true, "alreadySelected": false, "x": 320.5, "y": 140.0 } } } })
                } else {
                    json!({ "result": { "result": { "value": { "selectedRangeDays": 7, "impressions": 31500 } } } })
                }
            }
            _ => json!({ "result": {} }),
        })
        .await;

        let cap = d
            .capture_analytics_page(AnalyticsPageRequest {
                url: "https://x.com/i/account_analytics".into(),
                network_url_filters: vec![],
                dom_script: "READ_DOM".into(),
                settle_ms: 0,
                pre_click_locator_js: Some("LOCATE_7D".into()),
                post_click_settle_ms: 0,
            })
            .await
            .unwrap();

        assert_eq!(cap.dom_result["selectedRangeDays"], 7);
        let sent = rec.lock().unwrap().clone();
        let clicks: Vec<&Value> = sent
            .iter()
            .filter(|r| r["method"] == "Input.dispatchMouseEvent" && r["sessionId"] == "S_ANL")
            .collect();
        assert_eq!(clicks.len(), 3, "mouseMoved + mousePressed + mouseReleased on analytics tab");
        assert_eq!(clicks[1]["params"]["x"], 320.5);
        assert_eq!(clicks[1]["params"]["y"], 140.0);
        assert!(sent.iter().all(|r| r.get("sessionId").and_then(Value::as_str) != Some("S1")));
    }

    #[tokio::test]
    async fn wheel_scroll_falls_back_to_dom_scroll_on_input_timeout() {
        let fake = test_server::spawn_maybe(|req| match req["method"].as_str().unwrap() {
            "Input.dispatchMouseEvent" => None,
            "Page.getFrameTree" => Some(json!({ "result": { "frameTree": { "frame": { "id": "F1" } } } })),
            "Page.createIsolatedWorld" => Some(json!({ "result": { "executionContextId": 11 } })),
            "Runtime.evaluate" => Some(json!({ "result": { "result": { "type": "boolean", "value": true } } })),
            _ => Some(json!({ "result": {} })),
        })
        .await;
        let session = Arc::new(CleanCdpSession::connect(&fake.url).await.unwrap());
        let mut d = ChromeCdpDriver::new();
        d.live = Some(Live {
            session,
            target_id: "T1".into(),
            page_session: "S1".into(),
            profile_dir: std::env::temp_dir().join("sgh-test-profile"),
            ua_override: None,
        });

        d.wheel_scroll_with_timeout(640.0, 500.0, 850.0, Duration::from_millis(60)).await.unwrap();

        let sent = fake.received.lock().unwrap().clone();
        let m = methods(&fake.received);
        assert!(m.contains(&"Input.dispatchMouseEvent".to_string()));
        assert!(m.contains(&"Runtime.evaluate".to_string()));
        assert!(!m.iter().any(|x| x == "Runtime.enable"));
        let eval = sent.iter().find(|r| r["method"] == "Runtime.evaluate").unwrap();
        assert!(eval["params"]["expression"].as_str().unwrap().contains("window.scrollBy(0, 850)"));
    }
}
