use super::model::parse_view_count;
use super::score::Candidate;
use super::session::ScoutEnv;
use crate::browser::service::BrowserService;
use crate::browser::AnalyticsPageRequest;
use std::time::Duration;

const READ_TIMEOUT: Duration = Duration::from_secs(20);
const SETTLE_MS: u64 = 2_500;
const VIEW_READ_ATTEMPTS: u32 = 3;

fn retry_delay() -> Duration {
    Duration::from_millis(if cfg!(test) { 1 } else { 800 })
}

pub(super) fn status_views_js(post_id: &str) -> String {
    let id = serde_json::to_string(post_id).unwrap_or_else(|_| "\"\"".into());
    format!(
        r#"(() => {{
const id = {id};
const needle = '/status/' + id;
const article = [...document.querySelectorAll('article')].find(el => el.querySelector('a[href*="' + needle + '"]'));
if (!article) return {{ views: null, marker: 'statusViews' }};
const groups = [...article.querySelectorAll('[role="group"]')].map(g => (g.getAttribute('aria-label') || '').trim());
const VIEW_KIND = /view|aufruf|impression|visualiz|\bvues?\b|ansicht|angezeigt/i;
const group = groups.find(label => /\d/.test(label) && VIEW_KIND.test(label));
const link = article.querySelector('a[href*="/analytics"]');
const linkText = link ? ((link.getAttribute('aria-label') || link.innerText || '').trim()) : '';
const named = /\d/.test(linkText) && !VIEW_KIND.test(linkText) ? linkText + ' views' : linkText;
return {{ views: group || named || null, marker: 'statusViews' }};
}})()"#
    )
}

pub(super) async fn read_status_page(browser: &BrowserService, handle: &str, id: &str, dom_script: String) -> Result<serde_json::Value, String> {
    let req = AnalyticsPageRequest {
        url: format!("https://x.com/{handle}/status/{id}"),
        network_url_filters: vec![],
        dom_script,
        settle_ms: SETTLE_MS,
        pre_click_locator_js: None,
        post_click_settle_ms: 0,
    };
    let capture = tokio::time::timeout(READ_TIMEOUT, async {
        let d = browser.lock().await;
        if !d.is_running() {
            return Err("the Scout browser is not open".to_string());
        }
        d.capture_analytics_page(req).await.map_err(|e| e.to_string())
    })
    .await
    .map_err(|_| "reading the status page timed out".to_string())??;
    Ok(capture.dom_result)
}

pub async fn read_status_views(browser: &BrowserService, handle: &str, id: &str) -> Result<u64, String> {
    let page = read_status_page(browser, handle, id, status_views_js(id)).await?;
    page["views"].as_str().and_then(parse_view_count).ok_or_else(|| "the status page did not show a view count".to_string())
}

async fn read_status_views_retrying(env: &ScoutEnv<'_>, session_id: &str, handle: &str, id: &str) -> Option<Result<u64, String>> {
    let mut last = String::new();
    for attempt in 1..=VIEW_READ_ATTEMPTS {
        let result = env.cancellable(read_status_views(env.browser, handle, id)).await?;
        match result {
            Ok(views) => return Some(Ok(views)),
            Err(e) => {
                last = e;
                if attempt < VIEW_READ_ATTEMPTS {
                    log::info!("scout {session_id}: status view read for {id} failed ({last}); retrying");
                    if !env.sleep(retry_delay()).await {
                        return None;
                    }
                }
            }
        }
    }
    Some(Err(last))
}

pub(crate) async fn fill_missing_views(env: &ScoutEnv<'_>, session_id: &str, candidates: &mut Vec<Candidate>) -> Option<u32> {
    for c in candidates.iter_mut() {
        if env.should_stop() {
            return None;
        }
        if c.metrics.views > 0 {
            continue;
        }
        let (Some(id), Some(handle)) = (c.post.id.clone(), c.post.handle.clone()) else { continue };
        let result = read_status_views_retrying(env, session_id, &handle, &id).await?;
        match result {
            Ok(views) => {
                c.metrics.views = views;
                c.outlier = super::session::outlier_for(&c.post, &c.metrics, c.age_minutes, c.author_followers, &[]);
            }
            Err(e) => log::info!("scout {session_id}: skipped storing {id} with views 0 after a failed status read: {e}"),
        }
    }
    let read = candidates.len();
    candidates.retain(|c| c.metrics.views > 0);
    u32::try_from(read - candidates.len()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::browser::mock::MockDriver;
    use crate::browser::ChromeLaunchConfig;
    use crate::completion::UnconfiguredProvider;
    use crate::control::{KillSwitch, StopSignal};
    use crate::drafts::repo::testutil::db;
    use crate::scout::hold::ActivityPause;
    use crate::scout::model::Metrics;
    use crate::scout::repo::{self, SessionParams};
    use crate::scout::session::{run_session, ScoutEnv};
    use serde_json::json;
    use std::sync::atomic::AtomicBool;
    use std::sync::{Arc, Mutex};

    #[test]
    fn status_views_script_reads_the_status_article() {
        let js = status_views_js("2134580820174377244");
        assert!(js.contains("statusViews"));
        assert!(js.contains("a[href*=\"/analytics\"]"));
        assert!(js.contains("2134580820174377244"));
    }

    #[tokio::test]
    async fn timeline_without_analytics_link_stores_status_page_views() {
        let mock = MockDriver::new().with_eval_fn(|js| {
            if js.contains("posts.push") {
                return json!({
                    "state": "ok", "me": "me", "url": "https://x.com/home",
                    "posts": [{
                        "id": "2134662057853124984", "handle": "thorstenball", "author": "Thorsten",
                        "text": "a timeline post?", "lang": "en", "promoted": false, "reply_restricted": false, "has_media": false,
                        "time": crate::util::now_rfc3339(),
                        "metrics_label": "3 replies, 2 reposts, 17 likes, 1 bookmark"
                    }]
                });
            }
            if js.contains("statusViews") {
                return json!({ "views": "5 replies, 3 reposts, 25 likes, 1 bookmark, 1471 views", "marker": "statusViews" });
            }
            json!(null)
        });
        let browser = BrowserService::new(Box::new(mock.clone()));
        browser
            .launch(ChromeLaunchConfig {
                binary_path: "/x".into(),
                profile_dir: "/p".into(),
                start_url: "https://x.com/home".into(),
                width: 1,
                height: 1,
                invisible: false,
            })
            .await
            .expect("launch");
        let (conn, profile) = db();
        let db = Mutex::new(conn);
        let kill = KillSwitch::default();
        let sink = crate::control::CollectSink::default();
        let stop = StopSignal::new();
        let pause = AtomicBool::new(false);
        let env = ScoutEnv {
            db: &db,
            browser: &browser,
            completion: Arc::new(UnconfiguredProvider),
            kill: &kill,
            sink: &sink,
            profile_id: &profile,
            stop: &stop,
            pause: &pause,
            thumbs_dir: None,
            idle_poll_ms: 2,
            pause_ms: (0, 0),
            relaunch: None,
            reply_reads: 0,
            activity_pause: ActivityPause::ManualOnly,
        };
        let params = SessionParams {
            feed_source: "for_you".into(),
            max_duration_sec: 60,
            max_posts: 1,
            stop_after_queued: None,
            threshold: 0.0,
            keywords: vec![],
        };
        let sid = repo::create_session(&db.lock().unwrap(), &profile, &params).expect("session");
        let summary = run_session(&env, &sid, &params).await;
        assert_eq!(summary.reason, "post_cap");
        let raw: String = db
            .lock()
            .unwrap()
            .query_row(
                "SELECT metrics_at_capture_json FROM observed_posts WHERE platform_post_id = '2134662057853124984'",
                [],
                |r| r.get(0),
            )
            .expect("stored metrics");
        let stored: Metrics = serde_json::from_str(&raw).expect("metrics json");
        assert_eq!((stored.replies, stored.likes, stored.views), (3, 17, 1471));
        assert!(mock.calls.lock().unwrap().iter().any(|c| c.contains("/thorstenball/status/2134662057853124984")));
    }

    #[tokio::test]
    async fn failed_status_read_that_later_succeeds_stores_the_view_count() {
        let reads = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let reads_for_eval = reads.clone();
        let mock = MockDriver::new().with_eval_fn(move |js| {
            if js.contains("posts.push") {
                return json!({
                    "state": "ok", "me": "me", "url": "https://x.com/home",
                    "posts": [{
                        "id": "2134618827686371624", "handle": "gouthamjay8", "author": "Goutham",
                        "text": "a timeline post?", "lang": "en", "promoted": false, "reply_restricted": false, "has_media": false,
                        "time": crate::util::now_rfc3339(),
                        "metrics_label": "1 like"
                    }]
                });
            }
            if js.contains("statusViews") {
                let n = reads_for_eval.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                if n == 0 {
                    return json!({ "views": null, "marker": "statusViews" });
                }
                return json!({ "views": "247 Views", "marker": "statusViews" });
            }
            json!(null)
        });
        let browser = BrowserService::new(Box::new(mock.clone()));
        browser
            .launch(ChromeLaunchConfig {
                binary_path: "/x".into(),
                profile_dir: "/p".into(),
                start_url: "https://x.com/home".into(),
                width: 1,
                height: 1,
                invisible: false,
            })
            .await
            .expect("launch");
        let (conn, profile) = db();
        let db = Mutex::new(conn);
        let kill = KillSwitch::default();
        let sink = crate::control::CollectSink::default();
        let stop = StopSignal::new();
        let pause = AtomicBool::new(false);
        let env = ScoutEnv {
            db: &db,
            browser: &browser,
            completion: Arc::new(UnconfiguredProvider),
            kill: &kill,
            sink: &sink,
            profile_id: &profile,
            stop: &stop,
            pause: &pause,
            thumbs_dir: None,
            idle_poll_ms: 2,
            pause_ms: (0, 0),
            relaunch: None,
            reply_reads: 0,
            activity_pause: ActivityPause::ManualOnly,
        };
        let params = SessionParams {
            feed_source: "for_you".into(),
            max_duration_sec: 60,
            max_posts: 1,
            stop_after_queued: None,
            threshold: 0.0,
            keywords: vec![],
        };
        let sid = repo::create_session(&db.lock().unwrap(), &profile, &params).expect("session");
        let summary = run_session(&env, &sid, &params).await;
        assert_eq!(summary.reason, "post_cap");
        assert!(reads.load(std::sync::atomic::Ordering::SeqCst) >= 2, "a missing status view count must be retried");
        let raw: String = db
            .lock()
            .unwrap()
            .query_row(
                "SELECT metrics_at_capture_json FROM observed_posts WHERE platform_post_id = '2134618827686371624'",
                [],
                |r| r.get(0),
            )
            .expect("stored metrics");
        let stored: Metrics = serde_json::from_str(&raw).expect("metrics json");
        assert_eq!((stored.replies, stored.likes, stored.views), (0, 1, 247));
    }

    #[tokio::test]
    async fn failed_status_read_does_not_store_views_zero_or_end_the_session() {
        let mock = MockDriver::new().with_eval_fn(|js| {
            if js.contains("posts.push") {
                return json!({
                    "state": "ok", "me": "me", "url": "https://x.com/home",
                    "posts": [{
                        "id": "2134618827686371624", "handle": "gouthamjay8", "author": "Goutham",
                        "text": "a timeline post?", "lang": "en", "promoted": false, "reply_restricted": false, "has_media": false,
                        "time": crate::util::now_rfc3339(),
                        "metrics_label": "1 like"
                    }]
                });
            }
            if js.contains("statusViews") {
                return json!({ "views": null, "marker": "statusViews" });
            }
            json!(null)
        });
        let browser = BrowserService::new(Box::new(mock.clone()));
        browser
            .launch(ChromeLaunchConfig {
                binary_path: "/x".into(),
                profile_dir: "/p".into(),
                start_url: "https://x.com/home".into(),
                width: 1,
                height: 1,
                invisible: false,
            })
            .await
            .expect("launch");
        let (conn, profile) = db();
        let db = Mutex::new(conn);
        let kill = KillSwitch::default();
        let sink = crate::control::CollectSink::default();
        let stop = StopSignal::new();
        let pause = AtomicBool::new(false);
        let env = ScoutEnv {
            db: &db,
            browser: &browser,
            completion: Arc::new(UnconfiguredProvider),
            kill: &kill,
            sink: &sink,
            profile_id: &profile,
            stop: &stop,
            pause: &pause,
            thumbs_dir: None,
            idle_poll_ms: 2,
            pause_ms: (0, 0),
            relaunch: None,
            reply_reads: 0,
            activity_pause: ActivityPause::ManualOnly,
        };
        let params = SessionParams {
            feed_source: "for_you".into(),
            max_duration_sec: 60,
            max_posts: 1,
            stop_after_queued: None,
            threshold: 0.0,
            keywords: vec![],
        };
        let sid = repo::create_session(&db.lock().unwrap(), &profile, &params).expect("session");
        let summary = run_session(&env, &sid, &params).await;
        assert_eq!(summary.reason, "post_cap");
        let stored: i64 = db
            .lock()
            .unwrap()
            .query_row(
                "SELECT COUNT(*) FROM observed_posts WHERE platform_post_id = '2134618827686371624'",
                [],
                |r| r.get(0),
            )
            .expect("count");
        assert_eq!(stored, 0, "a failed status view read must not store views 0");
        assert!(!sink.0.lock().unwrap().iter().any(|(e, _)| e == "scout:error"));
    }
}
