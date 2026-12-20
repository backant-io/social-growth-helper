use super::super::cdp::CleanCdpSession;
use super::super::{BrowserDriver, BrowserError};
use super::ChromeCdpDriver;
use serde_json::{json, Value};

pub(super) fn is_net_navigation_error(err: &str) -> bool {
    err.to_ascii_lowercase().contains("net::err_")
}

pub(super) fn origin_of(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    if scheme != "http" && scheme != "https" {
        return None;
    }
    let host = rest.split('/').next().filter(|h| !h.is_empty())?;
    Some(format!("{scheme}://{host}"))
}

pub(super) fn url_landed(requested: &str, landed: &str) -> bool {
    if landed.is_empty() || landed.starts_with("chrome-error:") {
        return false;
    }
    if requested == "about:blank" {
        return landed == "about:blank" || landed.starts_with("about:");
    }
    let host = requested.split("//").nth(1).and_then(|rest| rest.split('/').next()).unwrap_or("");
    !host.is_empty() && landed.contains(host)
}

impl ChromeCdpDriver {
    pub(super) async fn create_and_attach_page(
        session: &CleanCdpSession,
        url: &str,
        ua_override: Option<&Value>,
    ) -> Result<(String, String), BrowserError> {
        let created = session
            .send("Target.createTarget", json!({ "url": "about:blank" }), None)
            .await?;
        let target_id = created["targetId"]
            .as_str()
            .ok_or_else(|| BrowserError::Other("Target.createTarget returned no targetId".into()))?
            .to_string();
        let attached = session
            .send("Target.attachToTarget", json!({ "targetId": target_id, "flatten": true }), None)
            .await?;
        let page_session = attached["sessionId"]
            .as_str()
            .ok_or_else(|| BrowserError::Other("attachToTarget returned no sessionId".into()))?
            .to_string();
        if let Some(over) = ua_override {
            session
                .send("Emulation.setUserAgentOverride", over.clone(), Some(&page_session))
                .await?;
        }
        let nav = session.send("Page.navigate", json!({ "url": url }), Some(&page_session)).await?;
        if let Some(err) = nav["errorText"].as_str() {
            let _ = session.send("Target.closeTarget", json!({ "targetId": target_id }), None).await;
            return Err(BrowserError::Other(format!("navigation failed: {err}")));
        }
        Ok((target_id, page_session))
    }

    pub(super) async fn ensure_clean_user_agent(&self) -> Result<(), BrowserError> {
        let Some(over) = self.live()?.ua_override.clone() else {
            return Ok(());
        };
        self.page_call("Emulation.setUserAgentOverride", over).await?;
        Ok(())
    }

    pub(super) async fn drop_origin_service_workers(&self, url: &str) {
        let Some(origin) = origin_of(url) else {
            return;
        };
        if let Err(e) = self.page_call("Network.enable", json!({})).await {
            log::warn!("Network.enable before dropping service workers failed ({e})");
        }
        let Ok(live) = self.live() else {
            return;
        };
        if let Err(e) = live
            .session
            .send(
                "Storage.clearDataForOrigin",
                json!({ "origin": origin, "storageTypes": "service_workers,cache_storage" }),
                None,
            )
            .await
        {
            log::warn!("could not drop service workers for {origin} ({e})");
        }
    }

    pub(super) async fn navigate_bypassing_service_worker(&self, url: &str) -> Result<(), BrowserError> {
        self.drop_origin_service_workers(url).await;
        if let Err(e) = self.page_call("Network.enable", json!({})).await {
            log::warn!("Network.enable before service-worker bypass failed ({e})");
        }
        self.page_call("Network.setBypassServiceWorker", json!({ "bypass": true })).await?;
        self.ensure_clean_user_agent().await?;
        let r = self.page_call("Page.navigate", json!({ "url": url })).await?;
        if let Some(err) = r["errorText"].as_str() {
            return Err(BrowserError::Other(format!("navigation failed: {err}")));
        }
        *self.world.lock().unwrap() = None;
        self.wait_until_loaded().await
    }

    pub(super) async fn navigate_via_fresh_tab(&self, url: &str) -> Result<(), BrowserError> {
        let l = self.live()?;
        let old_target = l.target_id.lock().unwrap().clone();
        match Self::create_and_attach_page(&l.session, url, l.ua_override.as_ref()).await {
            Ok((target_id, page_session)) => {
                *l.target_id.lock().unwrap() = target_id;
                *l.page_session.lock().unwrap() = page_session;
                *self.world.lock().unwrap() = None;
                let _ = l.session.send("Target.closeTarget", json!({ "targetId": old_target }), None).await;
                self.wait_until_loaded().await
            }
            Err(fresh_err) => {
                log::warn!("fresh tab navigate to {url} failed ({fresh_err}); trying location.assign");
                self.navigate_via_location_assign(url).await.map_err(|_| fresh_err)
            }
        }
    }

    async fn navigate_via_location_assign(&self, url: &str) -> Result<(), BrowserError> {
        let encoded = serde_json::to_string(url).unwrap_or_else(|_| "\"about:blank\"".into());
        self.eval_json(&format!("location.assign({encoded}); true")).await?;
        *self.world.lock().unwrap() = None;
        self.wait_until_landed(url).await
    }

    async fn wait_until_landed(&self, url: &str) -> Result<(), BrowserError> {
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(25);
        loop {
            let href = match self.eval_json("location.href").await {
                Ok(v) => v,
                Err(e) => {
                    if tokio::time::Instant::now() >= deadline {
                        return Err(e);
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(250)).await;
                    continue;
                }
            };
            let landed = href.as_str().unwrap_or("");
            if landed.starts_with("chrome-error:") {
                return Err(BrowserError::Other(format!("navigation failed: location.assign stayed on {landed}")));
            }
            if url_landed(url, landed) {
                self.wait_until_loaded().await?;
                return Ok(());
            }
            if tokio::time::Instant::now() >= deadline {
                return Err(BrowserError::Other(format!("navigation failed: location.assign stayed on {landed}")));
            }
            tokio::time::sleep(std::time::Duration::from_millis(250)).await;
        }
    }

    pub(super) async fn replace_page_after_attach_nav_error(
        session: &CleanCdpSession,
        poisoned_target: &str,
        start_url: &str,
        ua_override: Option<&Value>,
    ) -> Result<(String, String), BrowserError> {
        log::warn!("attach navigate to {start_url} failed; opening a fresh tab before giving up attach");
        match Self::create_and_attach_page(session, start_url, ua_override).await {
            Ok((fresh_id, fresh_sid)) => {
                let _ = session.send("Target.closeTarget", json!({ "targetId": poisoned_target }), None).await;
                Ok((fresh_id, fresh_sid))
            }
            Err(e) => {
                log::warn!("fresh tab after attach navigate failure also failed ({e}); attach will reclaim/spawn");
                Err(e)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::cdp::test_server;
    use super::super::super::{BrowserDriver, BrowserError};
    use super::super::{ChromeCdpDriver, Live};
    use super::url_landed;
    use serde_json::{json, Value};
    use std::sync::{Arc, Mutex as StdMutex};

    async fn attached_driver(
        respond: impl Fn(&Value) -> Value + Send + Sync + 'static,
    ) -> (ChromeCdpDriver, Arc<StdMutex<Vec<Value>>>) {
        let fake = test_server::spawn(respond).await;
        let session = Arc::new(super::super::super::cdp::CleanCdpSession::connect(&fake.url).await.unwrap());
        let mut driver = ChromeCdpDriver::new();
        driver.live = Some(Live {
            session,
            target_id: StdMutex::new("T1".into()),
            page_session: StdMutex::new("S1".into()),
            profile_dir: std::env::temp_dir().join("sgh-test-profile"),
            ua_override: None,
        });
        (driver, fake.received)
    }

    fn methods(rec: &Arc<StdMutex<Vec<Value>>>) -> Vec<String> {
        rec.lock().unwrap().iter().map(|r| r["method"].as_str().unwrap().to_string()).collect()
    }

    #[tokio::test]
    async fn navigate_recovers_from_invalid_response_via_service_worker_bypass() {
        let navs = Arc::new(StdMutex::new(0u32));
        let n2 = navs.clone();
        let (d, rec) = attached_driver(move |req| match req["method"].as_str().unwrap() {
            "Page.navigate" => {
                let mut n = n2.lock().unwrap();
                *n += 1;
                if *n == 1 {
                    json!({ "result": { "errorText": "net::ERR_INVALID_RESPONSE" } })
                } else {
                    json!({ "result": {} })
                }
            }
            "Page.getFrameTree" => json!({ "result": { "frameTree": { "frame": { "id": "F1" } } } }),
            "Page.createIsolatedWorld" => json!({ "result": { "executionContextId": 7 } }),
            "Runtime.evaluate" => json!({ "result": { "result": { "type": "string", "value": "complete" } } }),
            _ => json!({ "result": {} }),
        })
        .await;

        d.navigate("https://x.com/home").await.unwrap();
        let m = methods(&rec);
        assert!(m.contains(&"Storage.clearDataForOrigin".to_string()), "poisoned X workers must be dropped: {m:?}");
        assert!(m.contains(&"Network.setBypassServiceWorker".to_string()), "{m:?}");
        assert!(!m.contains(&"Target.createTarget".to_string()), "bypass must retry before a fresh tab: {m:?}");
        assert_eq!(m.iter().filter(|x| *x == "Page.navigate").count(), 2);
    }

    #[tokio::test]
    async fn navigate_recovers_from_invalid_response_via_fresh_tab() {
        let navs = Arc::new(StdMutex::new(0u32));
        let n2 = navs.clone();
        let (d, rec) = attached_driver(move |req| match req["method"].as_str().unwrap() {
            "Page.navigate" => {
                let mut n = n2.lock().unwrap();
                *n += 1;
                if *n <= 2 {
                    json!({ "result": { "errorText": "net::ERR_INVALID_RESPONSE" } })
                } else {
                    assert_eq!(req["sessionId"], "S_FRESH");
                    json!({ "result": {} })
                }
            }
            "Target.createTarget" => json!({ "result": { "targetId": "T_FRESH" } }),
            "Target.attachToTarget" => json!({ "result": { "sessionId": "S_FRESH" } }),
            "Page.getFrameTree" => json!({ "result": { "frameTree": { "frame": { "id": "F1" } } } }),
            "Page.createIsolatedWorld" => json!({ "result": { "executionContextId": 7 } }),
            "Runtime.evaluate" => json!({ "result": { "result": { "type": "string", "value": "complete" } } }),
            _ => json!({ "result": {} }),
        })
        .await;

        d.navigate("https://x.com/naval/status/1").await.unwrap();
        assert_eq!(*d.live.as_ref().unwrap().target_id.lock().unwrap(), "T_FRESH");
        assert_eq!(*d.live.as_ref().unwrap().page_session.lock().unwrap(), "S_FRESH");
        let m = methods(&rec);
        assert!(m.contains(&"Network.setBypassServiceWorker".to_string()), "{m:?}");
        assert!(m.contains(&"Target.createTarget".to_string()), "{m:?}");
        assert!(m.contains(&"Target.closeTarget".to_string()), "old poisoned tab must close: {m:?}");
        assert_eq!(m.iter().filter(|x| *x == "Page.navigate").count(), 3);
    }

    #[tokio::test]
    async fn navigate_fresh_tab_failure_still_surfaces_net_error() {
        let (d, rec) = attached_driver(|req| match req["method"].as_str().unwrap() {
            "Page.navigate" => json!({ "result": { "errorText": "net::ERR_INVALID_RESPONSE" } }),
            "Target.createTarget" => json!({ "result": { "targetId": "T_BAD" } }),
            "Target.attachToTarget" => json!({ "result": { "sessionId": "S_BAD" } }),
            _ => json!({ "result": {} }),
        })
        .await;

        let err = d.navigate("https://x.com/home").await.unwrap_err();
        assert!(err.to_string().contains("navigation failed: net::ERR_INVALID_RESPONSE"), "{err}");
        assert!(methods(&rec).contains(&"Network.setBypassServiceWorker".to_string()));
        assert!(methods(&rec).contains(&"Target.createTarget".to_string()));
        assert!(
            methods(&rec).contains(&"Target.closeTarget".to_string()),
            "failed fresh tab must close: {:?}",
            methods(&rec)
        );
        assert!(matches!(err, BrowserError::Other(_)));
    }

    #[tokio::test]
    async fn navigate_falls_back_to_location_assign_when_fresh_tab_also_fails() {
        let assigned = Arc::new(StdMutex::new(false));
        let a2 = assigned.clone();
        let (d, rec) = attached_driver(move |req| match req["method"].as_str().unwrap() {
            "Page.navigate" => json!({ "result": { "errorText": "net::ERR_INVALID_RESPONSE" } }),
            "Target.createTarget" => json!({ "result": { "targetId": "T_BAD" } }),
            "Target.attachToTarget" => json!({ "result": { "sessionId": "S_BAD" } }),
            "Page.getFrameTree" => json!({ "result": { "frameTree": { "frame": { "id": "F1" } } } }),
            "Page.createIsolatedWorld" => json!({ "result": { "executionContextId": 7 } }),
            "Runtime.evaluate" => {
                let expr = req["params"]["expression"].as_str().unwrap_or("");
                if expr.contains("location.assign") {
                    *a2.lock().unwrap() = true;
                    json!({ "result": { "result": { "type": "boolean", "value": true } } })
                } else if expr == "document.readyState" {
                    json!({ "result": { "result": { "type": "string", "value": "complete" } } })
                } else if expr == "location.href" {
                    json!({ "result": { "result": { "type": "string", "value": "https://x.com/home" } } })
                } else {
                    json!({ "result": { "result": { "value": true } } })
                }
            }
            _ => json!({ "result": {} }),
        })
        .await;

        d.navigate("https://x.com/home").await.unwrap();
        assert!(*assigned.lock().unwrap());
        assert!(methods(&rec).iter().any(|m| m == "Runtime.evaluate"));
    }

    #[test]
    fn origin_of_keeps_scheme_and_host() {
        assert_eq!(super::origin_of("https://x.com/home").as_deref(), Some("https://x.com"));
        assert_eq!(super::origin_of("about:blank"), None);
    }

    #[test]
    fn url_landed_requires_the_requested_host() {
        assert!(url_landed("https://x.com/home", "https://x.com/home"));
        assert!(!url_landed("https://x.com/home", "about:blank"));
        assert!(!url_landed("https://x.com/home", "chrome-error://chromewebdata/"));
        assert!(!url_landed("https://x.com/home", ""));
    }
}
