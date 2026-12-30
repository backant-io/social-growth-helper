use super::super::BrowserError;
use super::ChromeCdpDriver;
use serde_json::{json, Value};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

pub(super) fn is_stale_page_session(err: &BrowserError) -> bool {
    match err {
        BrowserError::CdpProtocol { code, message } => {
            *code == -32001 || message.to_ascii_lowercase().contains("session with given id")
        }
        _ => false,
    }
}

fn can_run_again(method: &str, err: &BrowserError) -> bool {
    let maybe_done_already = matches!(err, BrowserError::PageSessionLost(_));
    is_stale_page_session(err) || (maybe_done_already && !method.starts_with("Input."))
}

impl ChromeCdpDriver {
    pub(super) async fn page_call(&self, method: &str, params: Value) -> Result<Value, BrowserError> {
        match self.page_call_once(method, params.clone()).await {
            Ok(v) => Ok(v),
            Err(e) if can_run_again(method, &e) => {
                log::warn!("CDP page session stale on {method} ({e}); reattaching");
                self.reattach_page_session().await?;
                self.page_call_once(method, params).await
            }
            Err(e) => Err(e),
        }
    }

    pub(super) async fn page_call_with_timeout(
        &self,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> Result<Value, BrowserError> {
        match self.page_call_once_with_timeout(method, params.clone(), timeout).await {
            Ok(v) => Ok(v),
            Err(e) if can_run_again(method, &e) => {
                log::warn!("CDP page session stale on {method} ({e}); reattaching");
                self.reattach_page_session().await?;
                self.page_call_once_with_timeout(method, params, timeout).await
            }
            Err(e) => Err(e),
        }
    }

    async fn page_call_once(&self, method: &str, params: Value) -> Result<Value, BrowserError> {
        let l = self.live()?;
        let sid = l.page_session.lock().unwrap().clone();
        l.session.send(method, params, Some(&sid)).await
    }

    async fn page_call_once_with_timeout(
        &self,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> Result<Value, BrowserError> {
        let l = self.live()?;
        let sid = l.page_session.lock().unwrap().clone();
        l.session.send_with_timeout(method, params, Some(&sid), timeout).await
    }

    async fn reattach_page_session(&self) -> Result<(), BrowserError> {
        let l = self.live()?;
        let session = Arc::clone(&l.session);
        let known_target = l.target_id.lock().unwrap().clone();
        let attached = match session
            .send("Target.attachToTarget", json!({ "targetId": known_target, "flatten": true }), None)
            .await
        {
            Ok(v) => v,
            Err(e) => {
                log::warn!("reattach to known target failed ({e}); picking a live page target");
                let fresh = Self::find_page_target(&session, "").await?;
                *l.target_id.lock().unwrap() = fresh.clone();
                session
                    .send("Target.attachToTarget", json!({ "targetId": fresh, "flatten": true }), None)
                    .await?
            }
        };
        let page_session = attached["sessionId"]
            .as_str()
            .ok_or_else(|| BrowserError::Other("reattach attachToTarget returned no sessionId".into()))?
            .to_string();
        Self::prepare_page(&session, &page_session, l.ua_override.as_ref(), l.skip_workers.load(Ordering::SeqCst)).await?;
        *l.page_session.lock().unwrap() = page_session;
        *self.world.lock().unwrap() = None;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::cdp::{test_server, CleanCdpSession};
    use super::super::super::{BrowserDriver, BrowserError};
    use super::super::{ChromeCdpDriver, Live};
    use super::is_stale_page_session;
    use serde_json::json;
    use std::sync::{Arc, Mutex as StdMutex};

    #[test]
    fn stale_page_session_matches_minus_32001() {
        assert!(is_stale_page_session(&BrowserError::CdpProtocol {
            code: -32001,
            message: "Session with given id not found".into(),
        }));
        assert!(is_stale_page_session(&BrowserError::CdpProtocol {
            code: -1,
            message: "Session with given id not found".into(),
        }));
        assert!(!is_stale_page_session(&BrowserError::CdpProtocol {
            code: -32000,
            message: "Target window is not focused".into(),
        }));
        assert!(!is_stale_page_session(&BrowserError::Disconnected));
    }

    #[test]
    fn a_click_that_chrome_maybe_did_is_never_done_again() {
        let lost = |method: &str| super::can_run_again(method, &BrowserError::PageSessionLost(method.into()));
        assert!(lost("Page.navigate") && lost("Runtime.evaluate") && lost("Emulation.setUserAgentOverride"));
        assert!(!lost("Input.dispatchMouseEvent") && !lost("Input.insertText"));
    }

    async fn attached_driver(
        respond: impl Fn(&serde_json::Value) -> serde_json::Value + Send + Sync + 'static,
    ) -> (ChromeCdpDriver, Arc<StdMutex<Vec<serde_json::Value>>>) {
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

    fn methods(rec: &Arc<StdMutex<Vec<serde_json::Value>>>) -> Vec<String> {
        rec.lock()
            .unwrap()
            .iter()
            .map(|r| r["method"].as_str().unwrap().to_string())
            .collect()
    }

    #[tokio::test]
    async fn page_call_reattaches_after_stale_session_id() {
        let shots = Arc::new(StdMutex::new(0u32));
        let s2 = shots.clone();
        let (d, rec) = attached_driver(move |req| match req["method"].as_str().unwrap() {
            "Page.captureScreenshot" => {
                let mut n = s2.lock().unwrap();
                *n += 1;
                if *n == 1 {
                    assert_eq!(req["sessionId"], "S1");
                    json!({ "error": { "code": -32001, "message": "Session with given id not found" } })
                } else {
                    assert_eq!(req["sessionId"], "S_NEW");
                    json!({ "result": { "data": "iVBORw0K" } })
                }
            }
            "Target.attachToTarget" => json!({ "result": { "sessionId": "S_NEW" } }),
            _ => json!({ "result": {} }),
        })
        .await;
        assert_eq!(d.screenshot_png().await.unwrap(), vec![0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a]);
        assert_eq!(*d.live.as_ref().unwrap().page_session.lock().unwrap(), "S_NEW");
        let m = methods(&rec);
        assert!(m.contains(&"Target.attachToTarget".to_string()));
        assert_eq!(m.iter().filter(|x| *x == "Page.captureScreenshot").count(), 2);
    }

    #[tokio::test]
    async fn page_call_reattaches_via_fresh_target_when_known_target_is_gone() {
        let shots = Arc::new(StdMutex::new(0u32));
        let s2 = shots.clone();
        let attaches = Arc::new(StdMutex::new(0u32));
        let a2 = attaches.clone();
        let (d, rec) = attached_driver(move |req| match req["method"].as_str().unwrap() {
            "Page.bringToFront" => {
                let mut n = s2.lock().unwrap();
                *n += 1;
                if *n == 1 {
                    json!({ "error": { "code": -32001, "message": "Session with given id not found" } })
                } else {
                    assert_eq!(req["sessionId"], "S_FRESH");
                    json!({ "result": {} })
                }
            }
            "Target.attachToTarget" => {
                let mut n = a2.lock().unwrap();
                *n += 1;
                if *n == 1 {
                    assert_eq!(req["params"]["targetId"], "T1");
                    json!({ "error": { "code": -32000, "message": "No target with given id found" } })
                } else {
                    assert_eq!(req["params"]["targetId"], "T_FRESH");
                    json!({ "result": { "sessionId": "S_FRESH" } })
                }
            }
            "Target.getTargets" => json!({
                "result": {
                    "targetInfos": [{ "type": "page", "targetId": "T_FRESH", "url": "https://x.com/home" }]
                }
            }),
            _ => json!({ "result": {} }),
        })
        .await;
        d.bring_to_front().await.unwrap();
        assert_eq!(*d.live.as_ref().unwrap().page_session.lock().unwrap(), "S_FRESH");
        assert_eq!(*d.live.as_ref().unwrap().target_id.lock().unwrap(), "T_FRESH");
        assert!(methods(&rec).contains(&"Target.getTargets".to_string()));
    }
}
