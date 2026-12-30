use super::super::cdp::CleanCdpSession;
use super::super::{AnalyticsPageCapture, AnalyticsPageRequest, BrowserError, CapturedNetworkResponse};
use super::nav_tab::is_net_navigation_error;
use super::ChromeCdpDriver;
use base64::Engine;
use serde_json::{json, Value};
use std::sync::atomic::Ordering;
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
    async fn activate_capture_tab(session: &CleanCdpSession, tab_target_id: &str) {
        let _ = session.send("Target.activateTarget", json!({ "targetId": tab_target_id }), None).await;
    }

    async fn navigate_capture_tab(
        session: &CleanCdpSession,
        sid: &str,
        tab_target_id: &str,
        url: &str,
    ) -> Result<(), BrowserError> {
        let answer = match session.send("Page.navigate", json!({ "url": url }), Some(sid)).await {
            Err(BrowserError::Timeout(_)) => {
                Self::activate_capture_tab(session, tab_target_id).await;
                session.send("Page.navigate", json!({ "url": url }), Some(sid)).await?
            }
            other => other?,
        };
        match answer["errorText"].as_str() {
            Some(err) => Err(BrowserError::Other(format!("analytics navigation failed: {err}"))),
            None => Ok(()),
        }
    }

    async fn click_range_if_needed(session: &CleanCdpSession, sid: &str, locator_js: &str) -> bool {
        let Ok(loc) = Self::eval_in_session(session, sid, locator_js).await else {
            return false;
        };
        let found = loc["found"].as_bool().unwrap_or(false);
        let already = loc["alreadySelected"].as_bool().unwrap_or(false);
        if !found || already {
            return false;
        }
        let (Some(x), Some(y)) = (loc["x"].as_f64(), loc["y"].as_f64()) else {
            return false;
        };
        if !x.is_finite() || !y.is_finite() {
            return false;
        }
        let click_timeout = Duration::from_secs(4);
        let _ = session
            .send_with_timeout(
                "Input.dispatchMouseEvent",
                json!({ "type": "mouseMoved", "x": x, "y": y }),
                Some(sid),
                click_timeout,
            )
            .await;
        let _ = session
            .send_with_timeout(
                "Input.dispatchMouseEvent",
                json!({ "type": "mousePressed", "x": x, "y": y, "button": "left", "clickCount": 1 }),
                Some(sid),
                click_timeout,
            )
            .await;
        let _ = session
            .send_with_timeout(
                "Input.dispatchMouseEvent",
                json!({ "type": "mouseReleased", "x": x, "y": y, "button": "left", "clickCount": 1 }),
                Some(sid),
                click_timeout,
            )
            .await;
        true
    }

    async fn settle_after_range_click(
        sid: &str,
        filters: &[String],
        events_rx: &mut tokio::sync::broadcast::Receiver<Value>,
        post_click_settle_ms: u64,
        matched: &mut Vec<(String, String, i64)>,
    ) {
        if post_click_settle_ms > 0 {
            let post_deadline = tokio::time::Instant::now() + Duration::from_millis(post_click_settle_ms);
            while tokio::time::Instant::now() < post_deadline {
                let remaining = post_deadline.saturating_duration_since(tokio::time::Instant::now());
                match tokio::time::timeout(remaining, events_rx.recv()).await {
                    Ok(Ok(ev)) => collect_network_event(&ev, sid, filters, matched),
                    Ok(Err(tokio::sync::broadcast::error::RecvError::Lagged(_))) => continue,
                    _ => break,
                }
            }
        }
        while let Ok(ev) = events_rx.try_recv() {
            collect_network_event(&ev, sid, filters, matched);
        }
    }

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
        Self::prepare_page(session, &sid, ua_override, self.live()?.skip_workers.load(Ordering::SeqCst)).await?;
        Self::activate_capture_tab(session, tab_target_id).await;

        let mut events_rx = session.subscribe_events();
        let filters: Vec<String> = req.network_url_filters.iter().map(|f| f.to_lowercase()).collect();

        
        if !filters.is_empty() {
            let _ = session.send("Network.enable", json!({}), Some(&sid)).await;
        }

        let mut opened = Self::navigate_capture_tab(session, &sid, tab_target_id, &req.url).await;
        if matches!(&opened, Err(e) if is_net_navigation_error(e)) {
            Self::drop_site_data_from_the_page_session(session, &sid, &req.url).await?;
            opened = Self::navigate_capture_tab(session, &sid, tab_target_id, &req.url).await;
        }
        if let Err(e) = opened {
            let _ = session.send("Network.disable", json!({}), Some(&sid)).await;
            return Err(e);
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
            Self::activate_capture_tab(session, tab_target_id).await;
            for _ in 0..2 {
                let clicked = Self::click_range_if_needed(session, &sid, locator_js).await;
                if !clicked {
                    break;
                }
                matched.clear();
                Self::settle_after_range_click(&sid, &filters, &mut events_rx, req.post_click_settle_ms, &mut matched).await;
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

#[cfg(test)]
mod tests {
    use super::super::headless::headless_user_agent_override;
    use super::super::super::cdp::{test_server, CleanCdpSession};
    use super::super::super::{AnalyticsPageRequest, BrowserDriver};
    use super::super::{ChromeCdpDriver, Live};
    use serde_json::{json, Value};
    use std::sync::{Arc, Mutex as StdMutex};
    use std::time::Duration;

    async fn attached_driver(
        respond: impl Fn(&Value) -> Value + Send + Sync + 'static,
    ) -> (ChromeCdpDriver, Arc<StdMutex<Vec<Value>>>) {
        let fake = test_server::spawn(respond).await;
        let session = Arc::new(CleanCdpSession::connect(&fake.url).await.unwrap());
        let mut driver = ChromeCdpDriver::new();
        driver.live = Some(Live {
            session,
            target_id: StdMutex::new("T1".into()),
            page_session: StdMutex::new("S1".into()),
            profile_dir: std::env::temp_dir().join("sgh-test-profile"),
            ua_override: None,
            skip_workers: std::sync::atomic::AtomicBool::new(false),
        });
        (driver, fake.received)
    }

    fn methods(rec: &Arc<StdMutex<Vec<Value>>>) -> Vec<String> {
        rec.lock().unwrap().iter().map(|r| r["method"].as_str().unwrap().to_string()).collect()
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
        assert!(sent.iter().all(|r| r.get("sessionId").and_then(Value::as_str) != Some("S1")));
    }

    #[tokio::test]
    async fn analytics_tab_is_closed_when_capture_times_out() {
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
        let clicks_done = Arc::new(StdMutex::new(0u32));
        let clicks_seen = clicks_done.clone();
        let (d, rec) = attached_driver(move |req| match req["method"].as_str().unwrap() {
            "Target.createTarget" => json!({ "result": { "targetId": "TAB_ANL" } }),
            "Target.attachToTarget" => json!({ "result": { "sessionId": "S_ANL" } }),
            "Target.getTargetInfo" => json!({ "result": { "targetInfo": { "url": "https://x.com/i/account_analytics" } } }),
            "Page.getFrameTree" => json!({ "result": { "frameTree": { "frame": { "id": "F_ANL" } } } }),
            "Page.createIsolatedWorld" => json!({ "result": { "executionContextId": 42 } }),
            "Input.dispatchMouseEvent" => {
                if req["params"]["type"] == "mouseReleased" {
                    *clicks_seen.lock().unwrap() += 1;
                }
                json!({ "result": {} })
            }
            "Runtime.evaluate" => {
                let expr = req["params"]["expression"].as_str().unwrap_or("");
                if expr == "document.readyState" {
                    json!({ "result": { "result": { "type": "string", "value": "complete" } } })
                } else if expr == "LOCATE_7D" {
                    let selected = *clicks_done.lock().unwrap() > 0;
                    json!({ "result": { "result": { "value": { "found": true, "alreadySelected": selected, "x": 320.5, "y": 140.0 } } } })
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
        let created = sent.iter().find(|r| r["method"] == "Target.createTarget").unwrap();
        assert_ne!(created["params"]["background"], true, "analytics capture must not open a background tab");
        let activate = sent.iter().position(|r| r["method"] == "Target.activateTarget").unwrap();
        let navigate = sent.iter().position(|r| r["method"] == "Page.navigate").unwrap();
        assert!(activate < navigate, "the capture tab must be active before Page.navigate");
    }

    #[tokio::test]
    async fn analytics_capture_retries_the_range_click_when_the_first_click_does_not_select() {
        let locates = Arc::new(StdMutex::new(0u32));
        let locates_seen = locates.clone();
        let (d, rec) = attached_driver(move |req| match req["method"].as_str().unwrap() {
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
                    *locates_seen.lock().unwrap() += 1;
                    json!({ "result": { "result": { "value": { "found": true, "alreadySelected": false, "x": 320.5, "y": 140.0 } } } })
                } else {
                    json!({ "result": { "result": { "value": { "selectedRangeDays": 7, "impressions": 31500 } } } })
                }
            }
            _ => json!({ "result": {} }),
        })
        .await;
        d.capture_analytics_page(AnalyticsPageRequest {
            url: "https://x.com/i/account_analytics".into(),
            dom_script: "READ_DOM".into(),
            pre_click_locator_js: Some("LOCATE_7D".into()),
            ..Default::default()
        })
        .await
        .unwrap();
        let clicks = methods(&rec).iter().filter(|m| *m == "Input.dispatchMouseEvent").count();
        assert_eq!(clicks, 6, "a range that stays unselected gets one retry click");
        assert_eq!(*locates.lock().unwrap(), 2);
    }

    #[test]
    fn range_locator_clicks_unless_the_control_is_explicitly_selected() {
        let js = crate::analytics::extract::account_analytics_range_locator_js(7);
        assert!(js.contains("alreadySelected: hit.explicit"));
        assert!(!js.contains("bgCounts"));
    }

}
