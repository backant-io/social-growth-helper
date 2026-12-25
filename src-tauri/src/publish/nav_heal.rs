use crate::browser::service::BrowserService;
use crate::control::KillSwitch;
use crate::scout::session::BrowserRelauncher;
use crate::scout::stale_cdp::is_transient_stale_cdp_session;
use crate::scout::transient::{is_reconnectable_disconnect, is_transient_navigation, is_transient_page_load};
use std::sync::atomic::AtomicBool;
use std::time::Duration;

const TRIES: u32 = 4;
const FIRST_WAIT_MS: u64 = if cfg!(test) { 1 } else { 1000 };
const STOPPED: &str = "Stopped by the kill switch before anything ran.";

fn ride_out(err: &str) -> bool {
    is_transient_navigation(err)
        || is_transient_page_load(err)
        || is_reconnectable_disconnect(err)
        || is_transient_stale_cdp_session(err)
        || err.to_ascii_lowercase().contains("timed out: cdp page.navigate")
}

pub async fn open_url(
    browser: &BrowserService,
    url: &str,
    kill: &KillSwitch,
    relaunch: Option<&dyn BrowserRelauncher>,
) -> Result<(), String> {
    let stop = AtomicBool::new(false);
    let mut reopened = false;
    let mut last = String::new();
    for attempt in 0..TRIES {
        if kill.is_engaged() {
            return Err(STOPPED.into());
        }
        last = match try_open(browser, url, relaunch, &mut reopened).await {
            Ok(()) => return Ok(()),
            Err(Failure::Final(why)) => return Err(why),
            Err(Failure::TryAgain(why)) => why,
        };
        if !reopened && relaunch.is_some() {
            log::warn!("publish: {url} did not open ({last}); reopening managed Chrome with a clean profile");
            if let Err(e) = browser.close().await {
                log::warn!("publish: close before reopen failed ({e})");
            }
            continue;
        }
        log::warn!("publish: {url} did not open ({last}); try {} of {TRIES}", attempt + 1);
        if attempt + 1 < TRIES && !kill.sleep(Duration::from_millis(FIRST_WAIT_MS << attempt), &stop).await {
            return Err(STOPPED.into());
        }
    }
    Err(format!("Could not open the post after {TRIES} tries ({last})"))
}

enum Failure {
    TryAgain(String),
    Final(String),
}

fn failure(why: String) -> Failure {
    if ride_out(&why) {
        Failure::TryAgain(why)
    } else {
        Failure::Final(format!("Could not open the post: {why}"))
    }
}

async fn try_open(browser: &BrowserService, url: &str, relaunch: Option<&dyn BrowserRelauncher>, reopened: &mut bool) -> Result<(), Failure> {
    if !browser.is_running().await {
        let Some(relaunch) = relaunch else {
            return Err(Failure::Final("The X window is not open. Open it from the sidebar and try again.".into()));
        };
        *reopened = true;
        relaunch.relaunch().await.map_err(failure)?;
    }
    browser.navigate(url).await.map_err(|e| failure(e.to_string()))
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

    struct Rig {
        browser: BrowserService,
        fails: Arc<Mutex<u32>>,
        calls: Arc<Mutex<Vec<String>>>,
        relaunch: ClearFailsOnRelaunch,
    }

    fn rig(fails: u32, running: bool) -> Rig {
        let (fails, calls, running) = (Arc::new(Mutex::new(fails)), Arc::new(Mutex::new(vec![])), Arc::new(Mutex::new(running)));
        let browser = BrowserService::new(Box::new(SharedFlaky { fails_left: fails.clone(), calls: calls.clone(), running: running.clone() }));
        let relaunch = ClearFailsOnRelaunch { fails: fails.clone(), times: AtomicU32::new(0), running };
        Rig { browser, fails, calls, relaunch }
    }

    const POST: &str = "https://x.com/naval/status/1";

    #[tokio::test]
    async fn a_page_that_does_not_open_gets_one_clean_reopen_and_no_series() {
        let r = rig(100, true);
        open_url(&r.browser, POST, &KillSwitch::new(false), Some(&r.relaunch)).await.unwrap();
        assert_eq!(*r.calls.lock().unwrap(), [format!("navigate {POST}"), "close".into(), format!("navigate {POST}")]);
        assert_eq!(r.relaunch.times.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn a_dead_browser_opens_again_one_time() {
        let r = rig(100, false);
        open_url(&r.browser, POST, &KillSwitch::new(false), Some(&r.relaunch)).await.unwrap();
        assert_eq!(*r.calls.lock().unwrap(), [format!("navigate {POST}")]);
        assert_eq!(r.relaunch.times.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn a_network_that_is_down_ends_after_a_few_tries_and_reopens_chrome_only_once() {
        struct Offline(AtomicU32, Arc<Mutex<bool>>);
        #[async_trait]
        impl BrowserRelauncher for Offline {
            async fn relaunch(&self) -> Result<(), String> {
                self.0.fetch_add(1, Ordering::SeqCst);
                *self.1.lock().unwrap() = true;
                Ok(())
            }
        }
        let r = rig(100, true);
        let relaunch = Offline(AtomicU32::new(0), r.relaunch.running.clone());
        let err = open_url(&r.browser, POST, &KillSwitch::new(false), Some(&relaunch)).await.unwrap_err();
        assert!(err.contains("Could not open the post after 4 tries"), "{err}");
        assert_eq!(relaunch.0.load(Ordering::SeqCst), 1);
        assert_eq!(100 - *r.fails.lock().unwrap(), 4);
    }

    #[tokio::test]
    async fn a_short_fault_without_a_relauncher_is_waited_out() {
        let r = rig(1, true);
        open_url(&r.browser, POST, &KillSwitch::new(false), None).await.unwrap();
    }

    #[test]
    fn a_lost_cdp_session_and_a_hanging_open_are_not_final() {
        for e in ["cdp error -32001: Session with given id not found.", "browser not connected", "page session closed while Chrome worked on Page.navigate", "timed out: CDP Page.navigate", "timed out: page load"] {
            assert!(ride_out(e), "{e}");
        }
        assert!(!ride_out("selector missing"));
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
