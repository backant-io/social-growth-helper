use super::super::cdp::CleanCdpSession;
use super::super::BrowserError;
use super::ChromeCdpDriver;
use serde_json::{json, Value};
use std::sync::atomic::Ordering;

pub(super) fn is_net_navigation_error(err: &BrowserError) -> bool {
    err.to_string().to_ascii_lowercase().contains("net::err_")
}

pub(super) fn origin_of(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    if scheme != "http" && scheme != "https" {
        return None;
    }
    let host = rest.split('/').next().filter(|h| !h.is_empty())?;
    Some(format!("{scheme}://{host}"))
}

impl ChromeCdpDriver {
    pub(super) async fn prepare_page(session: &CleanCdpSession, page_session: &str, ua_override: Option<&Value>, skip_workers: bool) -> Result<(), BrowserError> {
        if let Some(over) = ua_override {
            session.send("Emulation.setUserAgentOverride", over.clone(), Some(page_session)).await?;
        }
        if skip_workers {
            Self::skip_service_workers_in_this_session(session, page_session).await?;
        }
        Ok(())
    }

    async fn skip_service_workers_in_this_session(session: &CleanCdpSession, page_session: &str) -> Result<(), BrowserError> {
        session.send("Network.enable", json!({ "maxTotalBufferSize": 0, "maxResourceBufferSize": 0 }), Some(page_session)).await?;
        session.send("Network.setBypassServiceWorker", json!({ "bypass": true }), Some(page_session)).await?;
        Ok(())
    }

    pub(super) async fn drop_site_data_from_the_page_session(session: &CleanCdpSession, page_session: &str, url: &str) -> Result<(), BrowserError> {
        if let Some(origin) = origin_of(url) {
            session
                .send("Storage.clearDataForOrigin", json!({ "origin": origin, "storageTypes": "service_workers,cache_storage" }), Some(page_session))
                .await?;
        }
        Self::skip_service_workers_in_this_session(session, page_session).await?;
        session.send("Network.clearBrowserCache", json!({}), Some(page_session)).await?;
        Ok(())
    }

    pub(super) async fn ensure_clean_user_agent(&self) -> Result<(), BrowserError> {
        let Some(over) = self.live()?.ua_override.clone() else {
            return Ok(());
        };
        self.page_call("Emulation.setUserAgentOverride", over).await?;
        Ok(())
    }

    pub(super) async fn open_page(&self, url: &str) -> Result<(), BrowserError> {
        let Err(first) = self.go_to(url).await else { return Ok(()) };
        if !is_net_navigation_error(&first) {
            return Err(first);
        }
        log::warn!("{url} did not open ({first}); removing the service workers and caches of the site and opening it again");
        let live = self.live()?;
        live.skip_workers.store(true, Ordering::SeqCst);
        let page_session = live.page_session.lock().unwrap().clone();
        if let Err(e) = Self::drop_site_data_from_the_page_session(&live.session, &page_session, url).await {
            log::warn!("the site data for {url} was not removed ({e})");
        }
        self.go_to(url).await
    }

    async fn go_to(&self, url: &str) -> Result<(), BrowserError> {
        let r = self.page_call("Page.navigate", json!({ "url": url })).await?;
        *self.world.lock().unwrap() = None;
        match r["errorText"].as_str() {
            Some(err) => Err(BrowserError::Other(format!("navigation failed: {err}"))),
            None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::cdp::{test_server, CleanCdpSession};
    use super::super::super::BrowserDriver;
    use super::super::{ChromeCdpDriver, Live};
    use serde_json::{json, Value};
    use std::collections::HashSet;
    use std::sync::atomic::AtomicBool;
    use std::sync::{Arc, Mutex as StdMutex};

    #[derive(Default)]
    struct Chrome159WithABadWorker {
        gone: bool,
        no_repair_helps: bool,
        lost_sessions: HashSet<String>,
        network_on: HashSet<String>,
        bypass: HashSet<String>,
        attached: u32,
    }

    impl Chrome159WithABadWorker {
        fn answer(&mut self, req: &Value) -> Value {
            let sid = req["sessionId"].as_str().unwrap_or_default().to_string();
            if self.lost_sessions.contains(&sid) {
                return json!({ "error": { "code": -32001, "message": "Session with given id not found." } });
            }
            match req["method"].as_str().unwrap() {
                "Page.navigate" if self.no_repair_helps || (!self.gone && !(self.bypass.contains(&sid) && self.network_on.contains(&sid))) => {
                    json!({ "result": { "errorText": "net::ERR_INVALID_RESPONSE" } })
                }
                "Storage.clearDataForOrigin" if sid.is_empty() => json!({ "error": { "code": -32603, "message": "Internal error" } }),
                "Storage.clearDataForOrigin" => {
                    self.gone = true;
                    json!({ "result": {} })
                }
                "Network.enable" => {
                    self.network_on.insert(sid);
                    json!({ "result": {} })
                }
                "Network.setBypassServiceWorker" => {
                    self.bypass.insert(sid);
                    json!({ "result": {} })
                }
                "Target.attachToTarget" => {
                    self.attached += 1;
                    json!({ "result": { "sessionId": format!("S_NEW{}", self.attached) } })
                }
                "Page.getFrameTree" => json!({ "result": { "frameTree": { "frame": { "id": "F1" } } } }),
                "Page.createIsolatedWorld" => json!({ "result": { "executionContextId": 7 } }),
                "Runtime.evaluate" => json!({ "result": { "result": { "type": "string", "value": "complete" } } }),
                _ => json!({ "result": {} }),
            }
        }
    }

    async fn driver(site: Chrome159WithABadWorker, skip_workers: bool) -> (ChromeCdpDriver, Arc<StdMutex<Vec<Value>>>, Arc<StdMutex<Chrome159WithABadWorker>>) {
        let site = Arc::new(StdMutex::new(site));
        let answers = site.clone();
        let fake = test_server::spawn(move |req| answers.lock().unwrap().answer(req)).await;
        let session = Arc::new(CleanCdpSession::connect(&fake.url).await.unwrap());
        let mut driver = ChromeCdpDriver::new();
        driver.live = Some(Live {
            session,
            target_id: StdMutex::new("T1".into()),
            page_session: StdMutex::new("S1".into()),
            profile_dir: std::env::temp_dir().join("sgh-test-profile"),
            ua_override: None,
            skip_workers: AtomicBool::new(skip_workers),
        });
        (driver, fake.received, site)
    }

    fn count(rec: &Arc<StdMutex<Vec<Value>>>, method: &str) -> usize {
        rec.lock().unwrap().iter().filter(|r| r["method"] == method).count()
    }

    #[tokio::test]
    async fn a_bad_service_worker_needs_one_repair_and_never_a_second_one() {
        let (d, rec, site) = driver(Chrome159WithABadWorker::default(), false).await;
        d.navigate("https://x.com/home").await.unwrap();
        assert_eq!(count(&rec, "Page.navigate"), 2, "one failure, one repair, one good open");
        assert!(site.lock().unwrap().gone, "the bad worker must leave the profile, or it comes back in each new page session");
        assert_eq!(count(&rec, "Target.createTarget"), 0);

        d.navigate("https://x.com/naval/status/1").await.unwrap();
        assert_eq!(count(&rec, "Page.navigate"), 3, "the next page opens at the first try");
        assert_eq!(count(&rec, "Storage.clearDataForOrigin"), 1);
    }

    #[tokio::test]
    async fn a_lost_page_session_recovers_in_one_step_and_still_skips_the_bad_worker() {
        let site = Chrome159WithABadWorker { lost_sessions: HashSet::from(["S1".to_string()]), ..Default::default() };
        let (d, rec, _) = driver(site, true).await;
        d.navigate("https://x.com/home").await.unwrap();
        assert_eq!(count(&rec, "Target.attachToTarget"), 1);
        assert_eq!(count(&rec, "Page.navigate"), 2, "one call to the lost session and one good open");
        assert_eq!(count(&rec, "Storage.clearDataForOrigin"), 0, "the new session has the bypass, so the worker cannot answer");
    }

    #[tokio::test]
    async fn an_error_that_stays_after_the_repair_goes_to_the_caller() {
        let (d, rec, _) = driver(Chrome159WithABadWorker { no_repair_helps: true, ..Default::default() }, false).await;
        let err = d.navigate("https://x.com/home").await.unwrap_err();
        assert!(err.to_string().contains("navigation failed: net::ERR_INVALID_RESPONSE"), "{err}");
        assert_eq!(count(&rec, "Page.navigate"), 2, "no series of tries in one page");
    }

    #[test]
    fn origin_of_keeps_scheme_and_host() {
        assert_eq!(super::origin_of("https://x.com/home").as_deref(), Some("https://x.com"));
        assert_eq!(super::origin_of("about:blank"), None);
    }
}
