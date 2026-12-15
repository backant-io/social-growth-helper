use super::super::cdp::CleanCdpSession;
use super::super::{AnalyticsPageCapture, AnalyticsPageRequest, BrowserError, CapturedNetworkResponse};
use super::ChromeCdpDriver;
use base64::Engine;
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;

pub(super) struct CloseTabOnDrop {
    session: Arc<CleanCdpSession>,
    target_id: Option<String>,
}

impl CloseTabOnDrop {
    pub(super) fn new(session: Arc<CleanCdpSession>, target_id: String) -> Self {
        Self { session, target_id: Some(target_id) }
    }

    pub(super) async fn close(mut self) {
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

    pub(super) async fn run_analytics_tab(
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

pub(super) fn headless_user_agent_override(ua: &str) -> Option<Value> {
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

