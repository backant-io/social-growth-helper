use crate::browser::service::BrowserService;
use crate::control::KillSwitch;
use crate::scout::session::BrowserRelauncher;
use crate::scout::transient::{is_reconnectable_disconnect, is_transient_navigation, is_transient_page_load};
use std::sync::atomic::AtomicBool;
use std::time::Duration;

const MAX_ATTEMPTS: u32 = 8;
const REOPEN_AFTER: u32 = 3;

fn ride_out(err: &str) -> bool {
    is_transient_navigation(err) || is_transient_page_load(err) || is_reconnectable_disconnect(err)
}

pub async fn open_url(
    browser: &BrowserService,
    url: &str,
    kill: &KillSwitch,
    relaunch: Option<&dyn BrowserRelauncher>,
) -> Result<(), String> {
    let mut nav_failures: u32 = 0;
    let mut attempt: u32 = 0;
    let mut last = String::new();
    let stop = AtomicBool::new(false);

    loop {
        if kill.is_engaged() {
            return Err("Stopped by the kill switch before anything ran.".into());
        }
        attempt = attempt.saturating_add(1);
        if attempt > MAX_ATTEMPTS {
            return Err(format!("Could not open the post after {MAX_ATTEMPTS} retries ({last})"));
        }

        {
            let d = browser.lock().await;
            if !d.is_running() {
                drop(d);
                let Some(relaunch) = relaunch else {
                    return Err("The X window is not open. Open it from the sidebar and try again.".into());
                };
                log::warn!("publish: browser not running while opening {url}; reopening (attempt {attempt})");
                relaunch.relaunch().await?;
                continue;
            }
            match d.navigate(url).await {
                Ok(()) => return Ok(()),
                Err(e) => {
                    last = e.to_string();
                }
            }
        }

        if !ride_out(&last) {
            return Err(format!("Could not open the post: {last}"));
        }

        nav_failures = nav_failures.saturating_add(1);
        log::warn!("publish: navigation failed while opening {url} ({last}); retrying (attempt {nav_failures})");

        let base_ms: u64 = 400;
        let delay = (base_ms << (nav_failures - 1).min(4)).min(8_000);
        if !kill.sleep(Duration::from_millis(delay), &stop).await {
            return Err("Stopped by the kill switch before anything ran.".into());
        }

        if nav_failures >= REOPEN_AFTER {
            if let Some(relaunch) = relaunch {
                log::warn!("publish: navigation still failing after {nav_failures} tries; reopening managed Chrome");
                if let Err(e) = browser.close().await {
                    log::warn!("publish: close before reopen failed ({e})");
                }
                match relaunch.relaunch().await {
                    Ok(()) => continue,
                    Err(why) if ride_out(&why) => {
                        log::warn!("publish: relaunch failed while opening {url} ({why}); will retry reopen");
                        continue;
                    }
                    Err(why) => return Err(format!("Could not open the post: {why}")),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::browser::{BrowserDriver, BrowserError, ChromeLaunchConfig, WindowBounds};
    use crate::control::KillSwitch;
    use async_trait::async_trait;
    use serde_json::Value;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::{Arc, Mutex};

    fn bounds() -> WindowBounds {
        WindowBounds { left: 0, top: 0, width: 1, height: 1 }
    }

    struct SharedFlaky {
        fails_left: Arc<Mutex<u32>>,
        calls: Arc<Mutex<Vec<String>>>,
        running: Arc<Mutex<bool>>,
    }

    #[async_trait]
    impl BrowserDriver for SharedFlaky {
        async fn launch(&mut self, _cfg: ChromeLaunchConfig) -> Result<(), BrowserError> {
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
                return Err(BrowserError::Other("navigation failed: net::ERR_INVALID_RESPONSE".into()));
            }
            Ok(())
        }
        async fn current_url(&self) -> Result<String, BrowserError> {
            Ok("https://x.com/home".into())
        }
        async fn eval_json(&self, _: &str) -> Result<Value, BrowserError> {
            Ok(Value::Null)
        }
        async fn screenshot_png(&self) -> Result<Vec<u8>, BrowserError> {
            Ok(vec![])
        }
        async fn ax_tree(&self, _: Option<u32>) -> Result<Value, BrowserError> {
            Ok(Value::Null)
        }
        async fn click_point(&self, _: f64, _: f64) -> Result<(), BrowserError> {
            Ok(())
        }
        async fn wheel_scroll(&self, _: f64, _: f64, _: f64) -> Result<(), BrowserError> {
            Ok(())
        }
        async fn insert_text(&self, _: &str) -> Result<(), BrowserError> {
            Ok(())
        }
        async fn set_bounds(&self, _: WindowBounds) -> Result<(), BrowserError> {
            Ok(())
        }
        async fn get_bounds(&self) -> Result<WindowBounds, BrowserError> {
            Ok(bounds())
        }
        async fn close_gracefully(&mut self) -> Result<(), BrowserError> {
            *self.running.lock().unwrap() = false;
            self.calls.lock().unwrap().push("close".into());
            Ok(())
        }
    }

    struct ClearFailsOnRelaunch {
        fails: Arc<Mutex<u32>>,
        times: AtomicU32,
        running: Arc<Mutex<bool>>,
    }

    #[async_trait]
    impl BrowserRelauncher for ClearFailsOnRelaunch {
        async fn relaunch(&self) -> Result<(), String> {
            self.times.fetch_add(1, Ordering::SeqCst);
            *self.fails.lock().unwrap() = 0;
            *self.running.lock().unwrap() = true;
            Ok(())
        }
    }

    #[tokio::test]
    async fn invalid_response_retries_then_opens() {
        let browser = BrowserService::new(Box::new(SharedFlaky {
            fails_left: Arc::new(Mutex::new(2)),
            calls: Arc::new(Mutex::new(vec![])),
            running: Arc::new(Mutex::new(true)),
        }));
        let kill = KillSwitch::new(false);
        open_url(&browser, "https://x.com/naval/status/1", &kill, None).await.unwrap();
    }

    #[tokio::test]
    async fn invalid_response_reopens_managed_chrome_after_repeated_failures() {
        let fails = Arc::new(Mutex::new(10u32));
        let running = Arc::new(Mutex::new(true));
        let calls = Arc::new(Mutex::new(Vec::new()));
        let browser = BrowserService::new(Box::new(SharedFlaky {
            fails_left: fails.clone(),
            calls: calls.clone(),
            running: running.clone(),
        }));
        let relaunch = ClearFailsOnRelaunch {
            fails: fails.clone(),
            times: AtomicU32::new(0),
            running: running.clone(),
        };
        let kill = KillSwitch::new(false);
        open_url(&browser, "https://x.com/naval/status/1", &kill, Some(&relaunch)).await.unwrap();
        assert!(relaunch.times.load(Ordering::SeqCst) >= 1, "managed Chrome must reopen after repeated nav failures");
        let log = calls.lock().unwrap().clone();
        assert!(log.iter().any(|c| c == "close"), "close before reopen: {log:?}");
        assert!(log.iter().filter(|c| c.starts_with("navigate")).count() >= 4, "{log:?}");
    }

    #[tokio::test]
    async fn poisoned_session_recovers_only_after_relaunch_not_after_retries_alone() {
        let fails = Arc::new(Mutex::new(100u32));
        let running = Arc::new(Mutex::new(true));
        let calls = Arc::new(Mutex::new(Vec::new()));
        let browser = BrowserService::new(Box::new(SharedFlaky {
            fails_left: fails.clone(),
            calls: calls.clone(),
            running: running.clone(),
        }));
        let kill = KillSwitch::new(false);
        let err = open_url(&browser, "https://x.com/naval/status/1", &kill, None).await.unwrap_err();
        assert!(err.contains("after 8 retries"), "without relauncher, poison must exhaust retries: {err}");

        *fails.lock().unwrap() = 100;
        *running.lock().unwrap() = true;
        calls.lock().unwrap().clear();
        let relaunch = ClearFailsOnRelaunch {
            fails: fails.clone(),
            times: AtomicU32::new(0),
            running: running.clone(),
        };
        open_url(&browser, "https://x.com/naval/status/1", &kill, Some(&relaunch)).await.unwrap();
        assert!(relaunch.times.load(Ordering::SeqCst) >= 1);
        assert!(calls.lock().unwrap().iter().any(|c| c == "close"));
    }

    #[tokio::test]
    async fn hard_error_fails_immediately() {
        struct HardNav;
        #[async_trait]
        impl BrowserDriver for HardNav {
            async fn launch(&mut self, _: ChromeLaunchConfig) -> Result<(), BrowserError> {
                Ok(())
            }
            fn is_running(&self) -> bool {
                true
            }
            async fn navigate(&self, _: &str) -> Result<(), BrowserError> {
                Err(BrowserError::Other("selector missing".into()))
            }
            async fn current_url(&self) -> Result<String, BrowserError> {
                Ok(String::new())
            }
            async fn eval_json(&self, _: &str) -> Result<Value, BrowserError> {
                Ok(Value::Null)
            }
            async fn screenshot_png(&self) -> Result<Vec<u8>, BrowserError> {
                Ok(vec![])
            }
            async fn ax_tree(&self, _: Option<u32>) -> Result<Value, BrowserError> {
                Ok(Value::Null)
            }
            async fn click_point(&self, _: f64, _: f64) -> Result<(), BrowserError> {
                Ok(())
            }
            async fn wheel_scroll(&self, _: f64, _: f64, _: f64) -> Result<(), BrowserError> {
                Ok(())
            }
            async fn insert_text(&self, _: &str) -> Result<(), BrowserError> {
                Ok(())
            }
            async fn set_bounds(&self, _: WindowBounds) -> Result<(), BrowserError> {
                Ok(())
            }
            async fn get_bounds(&self) -> Result<WindowBounds, BrowserError> {
                Ok(bounds())
            }
            async fn close_gracefully(&mut self) -> Result<(), BrowserError> {
                Ok(())
            }
        }
        let browser = BrowserService::new(Box::new(HardNav));
        let kill = KillSwitch::new(false);
        let err = open_url(&browser, "https://x.com/x/status/1", &kill, None).await.unwrap_err();
        assert!(err.contains("Could not open the post: selector missing"), "{err}");
    }
}
