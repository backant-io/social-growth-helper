//! The scout loop: scroll the feed, read cards, filter locally, score in batches, fill the queue.

use super::filter::{classify, FilterConfig, FilterCounts, DEFAULT_MAX_AGE_SECS};
use super::model::{parse_metrics_label, parse_rfc3339_unix, velocity, FeedRead, Metrics, ScrapedPost};
use super::outlier::{evaluate_outlier, OutlierSignals};
use super::repo::{self, SessionParams};
use super::search::{self, Lane};
use super::score::{apply_outlier_and_preferences, build_scoring_prompt, calibration_note, heuristic_score, parse_scores, rubric_with_preferences, Candidate, Score, BATCH_SIZE};
use crate::drafts::edit::DEFAULT_MAX_CHARS;
use crate::drafts::generate::{self as draft_gen, GenRequest, Instruction};
use crate::drafts::repo as draft_repo;
use crate::browser::health::{report_halt, BrowserState};
use crate::browser::service::{BrowserService, X_FOLLOWING_URL, X_HOME_URL};
use crate::completion::{CompletionProvider, CompletionRequest, TaskSlot};
use crate::control::{EventSink, KillSwitch, StopSignal};
use crate::formats::detect::{PostMetrics, ViralThresholds};
use crate::formats::pipeline::{self, PostInput, PostSource};
use crate::selectors;
use crate::storage::repo::get_preferences;
use rusqlite::Connection;
use serde::Serialize;
use serde_json::json;
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use crate::phase3::get_watchlist;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// A feed is only "exhausted" after this many scrolls in a row that revealed nothing new. X loads more posts
/// lazily and sometimes stalls, so the loop waits, retries and reloads before it gives up.
const EXHAUSTED_AFTER_EMPTY_SCROLLS: u32 = 14;
/// After this many empty scrolls the feed page is reloaded once (the timeline is rebuilt from the top; posts
/// already seen are skipped).
const RELOAD_AFTER_EMPTY_SCROLLS: u32 = 7;
/// After this many empty scrolls Scout looks at the page (model-assisted when a browser model is routed) and
/// presses Retry, closes an overlay or reloads.
const RECOVER_AFTER_EMPTY_SCROLLS: u32 = 4;
/// The scout holds still while the user touched the page less than this long ago (SCT-14).
pub const USER_IDLE_MS: u64 = 5_000;
const MAX_THUMBS_PER_SESSION: usize = 12;

/// Reopens the managed X window when it disappears mid-session, so a crashed or closed Chrome does not end Scout.
/// It refuses (returns an error) when the window was closed on purpose.
#[async_trait::async_trait]
pub trait BrowserRelauncher: Send + Sync {
    async fn relaunch(&self) -> Result<(), String>;
}

/// Consecutive browser errors Scout rides out (with growing waits, reopening the window if needed) before it
/// gives up. Any successful read-and-scroll resets the count.
const MAX_SOFT_ERRORS: u32 = 8;
/// For You / Following never really run out; a stall there is reloaded (with a calm cooldown) this many times
/// in a row without a single new post before the session ends as `feed_exhausted`.
const MAX_FEED_RELOADS: u32 = 6;
/// Ceiling on cards inspected (including ones already evaluated in earlier sessions), so an all-seen timeline
/// cannot spin forever. `max_posts` bounds fresh evaluations only.
const SCANNED_CEILING_FACTOR: i64 = 5;
/// A session that has dropped this many posts as stale while nothing is queued widens the age window once, so a
/// slow feed does not produce an empty queue.
const WIDEN_AGE_AFTER_STALE: u32 = 30;
const WIDE_MAX_AGE_SECS: i64 = 12 * 3600;
/// Calm wait before another pass over sources that already ran dry, once every fallback has been tried.
const KEEP_GOING_PAUSE_MS: (u64, u64) = (60_000, 120_000);

pub struct ScoutEnv<'a> {
    pub db: &'a Mutex<Connection>,
    pub browser: &'a BrowserService,
    pub completion: Arc<dyn CompletionProvider>,
    pub kill: &'a KillSwitch,
    pub sink: &'a dyn EventSink,
    pub profile_id: &'a str,
    pub stop: &'a StopSignal,
    /// Set by the user (tray, UI) to hold the session without ending it.
    pub pause: &'a AtomicBool,
    /// Where post thumbnails are kept for the retention window; `None` keeps them in memory only.
    pub thumbs_dir: Option<std::path::PathBuf>,
    /// How often to re-check for user activity while paused. Tests use a few milliseconds.
    pub idle_poll_ms: u64,
    /// Random pause between scrolls in milliseconds. Tests use `(0, 0)`.
    pub pause_ms: (u64, u64),
    /// Reopens the X window if it vanishes; `None` only waits for it to come back.
    pub relaunch: Option<&'a dyn BrowserRelauncher>,
    /// Status pages the session may read for the reply-concentration check (0 turns it off).
    pub reply_reads: u32,
}

impl ScoutEnv<'_> {
    fn should_stop(&self) -> bool {
        self.kill.is_engaged() || self.stop.is_stopped()
    }

    async fn cancelled(&self) {
        tokio::select! {
            biased;
            _ = self.stop.cancelled() => {}
            _ = self.kill.engaged() => {}
        }
    }

    /// Runs `fut` unless stop or the kill switch fires first. Returns `None` if cancelled.
    async fn cancellable<F: std::future::Future>(&self, fut: F) -> Option<F::Output> {
        if self.should_stop() {
            return None;
        }
        tokio::select! {
            biased;
            _ = self.cancelled() => None,
            out = fut => Some(out),
        }
    }

    /// Sleeps for `total`, waking immediately if stop or the kill switch fires.
    /// Returns `true` if the full duration elapsed, `false` if cancelled.
    async fn sleep(&self, total: Duration) -> bool {
        if total.is_zero() {
            return !self.should_stop();
        }
        self.cancellable(tokio::time::sleep(total)).await.is_some()
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct SessionSummary {
    pub reason: String,
    pub scanned: i64,
    pub scored: i64,
    pub queued: i64,
    pub filtered: FilterCounts,
    pub model: String,
    pub heuristic_scored: i64,
    /// Over-performing posts newly stored as viral-format candidates during this session (OGC-06).
    #[serde(default)]
    pub format_candidates: i64,
    /// Per-keyword results of a keyword session.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keywords: Vec<KeywordStat>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct KeywordStat {
    pub keyword: String,
    pub read: i64,
    pub queued: i64,
}

/// Feeds every organic post the scout reads into continuous viral detection (OGC-06). It runs before the scout's
/// own filters, because a stale or already-scored post can still be a good format source. Never fails the session.
fn consider_for_formats(
    env: &ScoutEnv<'_>,
    thresholds: &ViralThresholds,
    post: &ScrapedPost,
    metrics: &Metrics,
    own_handle: Option<&str>,
    author_followers: Option<i64>,
) -> bool {
    let (Some(id), Some(handle)) = (post.id.as_deref(), post.handle.as_deref()) else { return false };
    if post.promoted || post.text.trim().is_empty() || own_handle.is_some_and(|me| me.eq_ignore_ascii_case(handle)) {
        return false;
    }
    let input = PostInput {
        platform_post_id: id.to_string(),
        author_handle: handle.to_string(),
        author_followers: author_followers.and_then(|f| u64::try_from(f).ok()),
        text: post.text.clone(),
        metrics: PostMetrics { likes: metrics.likes, reposts: metrics.reposts, replies: metrics.replies, bookmarks: metrics.bookmarks, views: (metrics.views > 0).then_some(metrics.views) },
        posted_at: post.time.clone(),
        author_name: post.author.clone(),
        avatar_url: post.avatar_url.clone(),
        media: post.resolved_media(),
    };
    let db = env.db.lock().unwrap();
    pipeline::consider_post(&db, env.profile_id, &input, PostSource::Scout, thresholds, false).map(|d| d.candidate.is_some()).unwrap_or(false)
}

fn now_unix() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

fn jitter(range: (u64, u64)) -> u64 {
    if range.1 <= range.0 {
        return range.0;
    }
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.subsec_nanos() as u64).unwrap_or(0);
    range.0 + nanos % (range.1 - range.0 + 1)
}

async fn score_batch(env: &ScoutEnv<'_>, rubric: &str, batch: &[Candidate], prefs: &crate::storage::repo::Preferences, heuristic_count: &mut i64, model_name: &mut String) -> Option<Vec<(Candidate, Score, String)>> {
    if env.should_stop() {
        return None;
    }
    let ids: Vec<String> = batch.iter().filter_map(|c| c.post.id.clone()).collect();
    let mut model = String::from("heuristic");
    let mut by_id: Vec<Score> = vec![];
    if env.completion.is_configured(TaskSlot::PostScoring) {
        let (system, user) = build_scoring_prompt(rubric, batch);
        let req = CompletionRequest::new(TaskSlot::PostScoring, system, user, true).with_slots(super::score::scoring_slots(rubric, batch)).with_images(super::score::batch_images(batch));
        let res = env.cancellable(env.completion.complete(req)).await?;
        if let Ok(c) = res {
            by_id = parse_scores(&c.text, &ids);
            model = c.model;
        }
    }
    if env.should_stop() {
        return None;
    }
    let mut out = vec![];
    for c in batch {
        let id = c.post.id.clone().unwrap_or_default();
        let (s, m) = match by_id.iter().find(|s| s.id == id) {
            Some(s) => (s.clone(), model.clone()),
            None => {
                *heuristic_count += 1;
                (heuristic_score(c, prefs), "heuristic".to_string())
            }
        };
        if m != "heuristic" {
            *model_name = m.clone();
        }
        out.push((c.clone(), apply_outlier_and_preferences(s, c, prefs), m));
    }
    Some(out)
}

async fn user_idle_ms(env: &ScoutEnv<'_>) -> u64 {
    let d = env.browser.lock().await;
    if !d.is_running() {
        return u64::MAX;
    }
    d.eval_json(&selectors::user_idle_js()).await.ok().and_then(|v| v.as_u64()).unwrap_or(u64::MAX)
}

fn outlier_for(post: &ScrapedPost, metrics: &Metrics, age_minutes: i64, author_followers: Option<i64>, reply_authors: &[String]) -> super::outlier::OutlierReport {
    evaluate_outlier(&OutlierSignals {
        metrics,
        age_minutes,
        author_followers,
        author_verified: post.author_verified,
        is_repost: post.is_repost,
        has_media: post.has_media || !post.resolved_media().is_empty(),
        text: &post.text,
        has_context: post.context_text().is_some(),
        is_reply: post.replying_to.is_some(),
        reply_authors,
    })
}

/// Reads the reply authors under the strongest candidates (bounded by `budget`) and re-scores them with the
/// reply-concentration check. A failed read only skips the check for that post; it never touches the session.
async fn read_reply_concentration(env: &ScoutEnv<'_>, session_id: &str, candidates: &mut [Candidate], budget: &mut u32) {
    use super::replies::{read_reply_authors, worth_reading};
    let mut order: Vec<usize> = (0..candidates.len()).filter(|&i| worth_reading(&candidates[i].outlier, candidates[i].metrics.replies, candidates[i].post.is_repost)).collect();
    order.sort_by(|&a, &b| candidates[b].outlier.outlier_score.total_cmp(&candidates[a].outlier.outlier_score));
    for i in order {
        if *budget == 0 || env.should_stop() {
            return;
        }
        let c = &mut candidates[i];
        let (Some(id), Some(handle)) = (c.post.id.clone(), c.post.handle.clone()) else { continue };
        *budget -= 1;
        let Some(res) = env.cancellable(read_reply_authors(env.browser, &handle, &id)).await else { return };
        match res {
            Ok(authors) => c.outlier = outlier_for(&c.post, &c.metrics, c.age_minutes, c.author_followers, &authors),
            Err(e) => log::info!("scout {session_id}: skipped the reply check for {id}: {e}"),
        }
    }
}

/// Holds while the user is working in the X window or has paused the scout, then resumes (SCT-14).
/// Time spent here does not count against the session duration.
async fn wait_until_clear(env: &ScoutEnv<'_>, session_id: &str, paused_total: &mut Duration) {
    let began = Instant::now();
    let mut announced = false;
    loop {
        if env.should_stop() {
            break;
        }
        let manual = env.pause.load(Ordering::SeqCst);
        if !manual {
            match env.cancellable(user_idle_ms(env)).await {
                None => break,
                Some(ms) if ms >= USER_IDLE_MS => break,
                Some(_) => {}
            }
        }
        if !announced {
            announced = true;
            env.sink.emit("scout:paused", json!({ "session_id": session_id, "reason": if manual { "manual" } else { "user_activity" } }));
        }
        if !env.sleep(Duration::from_millis(env.idle_poll_ms)).await {
            break;
        }
    }
    if announced {
        *paused_total += began.elapsed();
        if !env.should_stop() {
            env.sink.emit("scout:resumed", json!({ "session_id": session_id }));
        }
    }
}

/// Feed pages to visit, in order: the For You timeline, the Following timeline and/or each watchlist profile
/// (SCT-03, SCT-16). `both` stays For You + watchlist; `all` is every source.
pub fn targets(feed_source: &str, watchlist: &[String]) -> Vec<String> {
    let mut t = vec![];
    if matches!(feed_source, "for_you" | "both" | "all") {
        t.push(X_HOME_URL.to_string());
    }
    if matches!(feed_source, "following" | "all") {
        t.push(X_FOLLOWING_URL.to_string());
    }
    if matches!(feed_source, "watchlist" | "both" | "all") {
        t.extend(watchlist.iter().map(|h| format!("https://x.com/{h}")));
    }
    t
}

/// Sources Scout switches to when the chosen one runs dry before the target is met. The home timelines never
/// really run out, so they are always part of it; watchlist profiles stay in when the session had them.
pub fn fallback_targets(feed_source: &str, watchlist: &[String]) -> Vec<String> {
    let mut t = if feed_source == "following" { vec![X_FOLLOWING_URL.to_string(), X_HOME_URL.to_string()] } else { vec![X_HOME_URL.to_string(), X_FOLLOWING_URL.to_string()] };
    if matches!(feed_source, "watchlist" | "both" | "all") {
        t.extend(watchlist.iter().map(|h| format!("https://x.com/{h}")));
    }
    t
}

/// The `feed_source` label stored with a post read after a source switch.
fn source_label(target: &str) -> &'static str {
    match target {
        X_HOME_URL => "for_you",
        X_FOLLOWING_URL => "following",
        _ => "watchlist",
    }
}

/// Whether the session reads the Following timeline, so the home page's tab must be set explicitly.
fn uses_following(feed_source: &str) -> bool {
    matches!(feed_source, "following" | "all")
}

/// Opens a feed target. The home page remembers the last selected tab, so For You and Following are chosen
/// by clicking the tab (best effort; a missing tab leaves whatever X shows).
async fn visit(d: &dyn crate::browser::BrowserDriver, url: &str, following_in_play: bool) -> Result<(), crate::browser::BrowserError> {
    d.navigate(url).await?;
    let tab = if url == X_FOLLOWING_URL {
        "following"
    } else if url == X_HOME_URL && following_in_play {
        "for you"
    } else {
        return Ok(());
    };
    tokio::time::sleep(Duration::from_millis(800)).await;
    if let Ok(v) = d.eval_json(&selectors::rect_js(None, &selectors::sel::FEED_TAB, Some(tab))).await {
        if let (Some(x), Some(y)) = (v["x"].as_f64(), v["y"].as_f64()) {
            let _ = d.click_point(x, y).await;
        }
    }
    Ok(())
}

/// Fetches a small thumbnail for up to a few image posts per session and keeps a copy on disk (SCT-19).
async fn attach_thumbnails(env: &ScoutEnv<'_>, candidates: &mut [Candidate], budget: &mut usize) {
    if !env.completion.is_configured(TaskSlot::PostScoring) {
        return;
    }
    for c in candidates.iter_mut() {
        if *budget == 0 || env.should_stop() {
            return;
        }
        let Some(url) = c.post.image_urls.first().filter(|u| selectors::is_image_url(u)).cloned() else { continue };
        *budget -= 1;
        let Some(b64) = env
            .cancellable(async {
                let d = env.browser.lock().await;
                d.eval_json(&selectors::thumbnail_js(&url)).await.ok().and_then(|v| v.as_str().map(str::to_string)).filter(|s| !s.is_empty())
            })
            .await
        else {
            return;
        };
        let Some(b64) = b64 else { continue };
        if let (Some(dir), Some(id)) = (env.thumbs_dir.as_ref(), c.post.id.as_deref()) {
            use base64::Engine;
            if let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(&b64) {
                let _ = std::fs::create_dir_all(dir);
                let _ = std::fs::write(dir.join(format!("{id}.jpg")), bytes);
            }
        }
        c.image = Some(b64);
    }
}

fn record_activity(env: &ScoutEnv<'_>, kind: &str, title: &str, detail: Option<&str>, ok: Option<bool>) {
    let db = env.db.lock().unwrap();
    crate::activity::record(&db, env.profile_id, kind, title, detail, ok, None);
}

/// Errors caused by the managed Chrome window losing focus, being occluded or hovered, or being briefly busy:
/// CDP `Input.*` / `Runtime.evaluate` timeouts (macOS pauses compositor ACKs for hidden windows), the
/// `scrollBy` fallback timing out, and focus/visibility wording. Never end Scout over these: keep backing off
/// and retrying until focus returns, the user stops Scout, or the window is closed on purpose.
pub(crate) fn is_transient_input_timeout(err: &str) -> bool {
    let lower = err.to_ascii_lowercase();
    let timed_out = lower.contains("timed out") || lower.contains("timeout");
    let input_like = ["input.", "runtime.evaluate", "scroll", "mouse", "wheel", "page.getframetree", "createisolatedworld"].iter().any(|k| lower.contains(k));
    let focus_like = ["focus", "occlu", "not visible", "hidden", "backgrounded", "throttl", "compositor"].iter().any(|k| lower.contains(k));
    (timed_out && input_like) || focus_like
}

/// CDP / Chrome vanished mid-session: the websocket dropped, the driver reports disconnected, the window is
/// gone, or launch/attach flaps (`Chrome exited…` / `no page target…` / debugging-endpoint timeout). With a
/// [`BrowserRelauncher`] these must not burn the hard soft-error budget — reopen and keep going. Without a
/// relauncher they still count as hard failures (nothing to reconnect to).
pub(crate) fn is_reconnectable_disconnect(err: &str) -> bool {
    let lower = err.to_ascii_lowercase();
    [
        "browser not connected",
        "the browser window is not open",
        "websocket",
        "disconnected",
        "connection reset",
        "broken pipe",
        "connection closed",
        "target closed",
        "session closed",
        // Launch/attach flaps (`ChromeExitedEarly` / `NoPageTarget` / endpoint wait) — same ride-out class when a
        // relauncher exists.
        "chrome exited",
        "no page target",
        // `BrowserError::Timeout("Chrome's debugging endpoint")` → Display `timed out: Chrome's debugging endpoint`.
        "chrome's debugging endpoint",
        // Launch Services could not observe the new pid (often profile already held) — same reopen class.
        "chrome did not appear",
    ]
    .iter()
    .any(|k| lower.contains(k))
}

/// `ChromeCdpDriver::wait_until_loaded` gave up waiting for `document.readyState === "complete"`.
/// Display form of `BrowserError::Timeout("page load")`. Often the same flaky focus/slow-render class as
/// transient input timeouts, but renamed — must not burn the hard soft-error budget; always re-visit.
pub(crate) fn is_transient_page_load(err: &str) -> bool {
    err.to_ascii_lowercase().contains("timed out: page load")
}

/// `ChromeCdpDriver::navigate` / launch `Page.navigate` returned CDP `errorText` (net::ERR_*, aborted, etc.).
/// Display form of `BrowserError::Other("navigation failed: …")`. Same flaky class as page-load timeouts —
/// must not burn the hard soft-error budget; always re-visit.
pub(crate) fn is_transient_navigation(err: &str) -> bool {
    err.to_ascii_lowercase().contains("navigation failed")
}

/// `ChromeCdpDriver::create_world` got an empty frame tree or no isolated-world context id (Display forms of
/// `BrowserError::Other(...)`). Same flaky focus/half-rendered class as createIsolatedWorld *timeouts* (already
/// covered by [`is_transient_input_timeout`]), but renamed — must not burn the hard soft-error budget; always re-visit.
pub(crate) fn is_transient_isolated_world(err: &str) -> bool {
    let lower = err.to_ascii_lowercase();
    lower.contains("frame tree had no main frame") || lower.contains("no executioncontextid from createisolatedworld")
}

/// Handles a transient browser error: logs it, waits with growing delays, reopens the window if it is gone, reloads
/// the feed page, and tells the caller to carry on. Returns `false` only when the error is not recoverable
/// (retries used up, or the window cannot be reopened). The session is never finished by a single error.
/// Consecutive browser errors since the last full read-and-scroll cycle. Only `hard` errors count toward the
/// give-up limit; focus/occlusion timeouts only grow the backoff.
#[derive(Debug, Default, Clone, Copy)]
struct Strikes {
    hard: u32,
    transient: u32,
}

impl Strikes {
    fn any(&self) -> bool {
        self.hard > 0 || self.transient > 0
    }
}

async fn soft_fail(env: &ScoutEnv<'_>, session_id: &str, strikes: &mut Strikes, what: &str, err: &str, target: &str, following_in_play: bool) -> bool {
    if env.should_stop() {
        return true;
    }
    let transient_timeout = is_transient_input_timeout(err);
    // Only skip the hard budget when Scout can reopen the managed browser; otherwise disconnects still fail out.
    let reconnectable = env.relaunch.is_some() && is_reconnectable_disconnect(err);
    let page_load = is_transient_page_load(err);
    let navigation = is_transient_navigation(err);
    let isolated_world = is_transient_isolated_world(err);
    let ride_out = transient_timeout || reconnectable || page_load || navigation || isolated_world;
    let first_in_streak = !strikes.any();
    let attempt = if ride_out {
        strikes.transient = strikes.transient.saturating_add(1);
        if reconnectable {
            log::warn!("scout {session_id}: browser disconnected while trying to {what} ({err}); reopening (attempt {})", strikes.transient);
        } else if page_load {
            log::warn!("scout {session_id}: page load timed out while trying to {what} ({err}); reloading (attempt {})", strikes.transient);
        } else if navigation {
            log::warn!("scout {session_id}: navigation failed while trying to {what} ({err}); reloading (attempt {})", strikes.transient);
        } else if isolated_world {
            log::warn!("scout {session_id}: isolated world missing while trying to {what} ({err}); reloading (attempt {})", strikes.transient);
        } else {
            log::warn!("scout {session_id}: transient focus/input timeout while trying to {what} ({err}); backing off (attempt {})", strikes.transient);
        }
        strikes.transient
    } else {
        strikes.hard = strikes.hard.saturating_add(1);
        log::warn!("scout {session_id}: could not {what} ({err}); attempt {} of {MAX_SOFT_ERRORS}", strikes.hard);
        strikes.hard
    };
    if first_in_streak {
        record_activity(env, "scout", "Scout hit a browser hiccup and is retrying", Some(&format!("Could not {what}: {err}")), None);
    }
    env.sink.emit("scout:warning", json!({ "session_id": session_id, "message": format!("Could not {what}; retrying"), "attempt": attempt, "max": MAX_SOFT_ERRORS }));

    let give_up = |why: &str| {
        env.sink.emit("scout:error", json!({ "message": format!("Scout stopped: {why}") }));
        record_activity(env, "error", "Scout could not recover from a browser error", Some(why), Some(false));
    };
    if !ride_out && attempt > MAX_SOFT_ERRORS {
        give_up(&format!("could not {what} after {MAX_SOFT_ERRORS} retries ({err})"));
        if !env.browser.is_running().await {
            report_halt(env.sink, BrowserState::Crashed, "scout");
        }
        return false;
    }

    let base_ms: u64 = if env.pause_ms.1 == 0 { 1 } else { 1500 };
    let delay = (base_ms << (attempt - 1).min(5)).min(20_000);
    if !env.sleep(Duration::from_millis(delay)).await {
        return true;
    }
    let Some(running) = env.cancellable(env.browser.is_running()).await else {
        return true;
    };
    let mut relaunched = false;
    if !running {
        let Some(relaunch) = env.relaunch else { return true };
        let Some(res) = env.cancellable(relaunch.relaunch()).await else {
            return true;
        };
        if let Err(why) = res {
            // Profile-lock / empty-target / CDP flaps on reopen must not one-shot end Scout.
            if is_reconnectable_disconnect(&why) {
                strikes.transient = strikes.transient.saturating_add(1);
                log::warn!(
                    "scout {session_id}: relaunch failed while trying to {what} ({why}); will retry reopen (attempt {})",
                    strikes.transient
                );
                return true;
            }
            give_up(&why);
            report_halt(env.sink, BrowserState::Crashed, "scout");
            return false;
        }
        relaunched = true;
    }
    // Focus timeouts leave the feed where it is; disconnects, page-load/nav/world failures, and hard errors reload.
    if !transient_timeout || relaunched || reconnectable || page_load || navigation || isolated_world {
        let _ = env
            .cancellable(async {
                let d = env.browser.lock().await;
                if d.is_running() {
                    let _ = visit(&*d, target, following_in_play).await;
                }
            })
            .await;
    }
    true
}

/// Tries to unstick a timeline that stopped yielding posts: asks the browser-navigation model (when one is routed
/// and the budget allows) what is on screen, else walks the safe local steps. Returns whether the feed page was
/// reloaded, so the caller can reset its stall counters.
async fn recover_stall(env: &ScoutEnv<'_>, session_id: &str, target: &str, following_in_play: bool, model_budget: &mut u32) -> bool {
    use super::recover::{ask_model, Recovery};
    let mut choice = None;
    if *model_budget > 0 && env.completion.is_configured(TaskSlot::BrowserNavigation) {
        *model_budget -= 1;
        let png = env
            .cancellable(async {
                let d = env.browser.lock().await;
                if d.is_running() { d.screenshot_png().await.ok() } else { None }
            })
            .await
            .flatten();
        if let Some(png) = png {
            choice = env.cancellable(ask_model(&*env.completion, &png)).await.flatten();
        }
    }
    let label = choice.map(Recovery::as_str).unwrap_or("local");
    log::info!("scout {session_id}: feed stalled; recovery step {label}");
    let reloaded = env
        .cancellable(async {
            let d = env.browser.lock().await;
            if !d.is_running() {
                return false;
            }
            match choice {
                Some(Recovery::Continue) => false,
                Some(Recovery::Wait) => false,
                Some(Recovery::Retry) => {
                    let _ = d.eval_json(&selectors::retry_feed_js()).await;
                    false
                }
                Some(Recovery::DismissOverlay) => {
                    let _ = d.eval_json(&selectors::dismiss_overlay_js()).await;
                    false
                }
                Some(Recovery::Reload) => visit(&*d, target, following_in_play).await.is_ok(),
                None => {
                    let retried = d.eval_json(&selectors::retry_feed_js()).await.ok().and_then(|v| v.as_bool()).unwrap_or(false);
                    let dismissed = d.eval_json(&selectors::dismiss_overlay_js()).await.ok().and_then(|v| v.as_bool()).unwrap_or(false);
                    !retried && !dismissed && visit(&*d, target, following_in_play).await.is_ok()
                }
            }
        })
        .await
        .unwrap_or(false);
    if choice == Some(Recovery::Wait) {
        env.sleep(Duration::from_millis(if env.pause_ms.1 == 0 { 1 } else { 15_000 })).await;
    }
    reloaded
}

/// Switches to the 12h age window and lets posts dropped as stale be read again.
fn widen_age(max_age_secs: &mut i64, seen: &mut HashSet<String>, stale_ids: &mut Vec<String>) {
    *max_age_secs = WIDE_MAX_AGE_SECS;
    for id in stale_ids.drain(..) {
        seen.remove(&id);
    }
}

/// Whether the target is an endless home timeline (For You / Following) rather than a finite profile page.
fn is_endless(target: &str) -> bool {
    target == X_HOME_URL || target == X_FOLLOWING_URL
}

async fn eval_feed_read(d: &crate::browser::service::BrowserGuard<'_>, js: &str) -> Result<FeedRead, String> {
    let v = d.eval_json(js).await.map_err(|e| e.to_string())?;
    serde_json::from_value::<FeedRead>(v).map_err(|e| format!("unexpected page data: {e}"))
}

/// Stock extract, then on empty+DOM-signal: persisted / local resilient / Browser Navigation model.
/// Soft-fails calmly; never ends the session by itself. Updates `session_js` when a reusable extract works.
async fn read_feed_with_adapt(
    env: &ScoutEnv<'_>,
    session_id: &str,
    session_js: &mut Option<String>,
    model_adapts: &mut u32,
) -> Result<FeedRead, String> {
    use super::adapt::{
        ask_model, load_persisted_js, local_extract_js, persist_extract_js, probe_dom_js, should_adapt, AdaptPlan, DomSignal,
    };

    let primary = session_js.clone().unwrap_or_else(selectors::extract_feed_js);
    let read = {
        let d = env.browser.lock().await;
        if !d.is_running() {
            return Err("the browser window is not open".into());
        }
        eval_feed_read(&d, &primary).await?
    };

    if !should_adapt(&read) {
        return Ok(read);
    }

    // Probe without ending the session if it fails.
    let signal = {
        let d = env.browser.lock().await;
        if !d.is_running() {
            return Ok(read);
        }
        match d.eval_json(&probe_dom_js()).await {
            Ok(v) => serde_json::from_value::<DomSignal>(v).unwrap_or_default(),
            Err(e) => {
                log::info!("scout {session_id}: adapt probe failed ({e}); continuing");
                return Ok(read);
            }
        }
    };
    if !signal.looks_broken() {
        return Ok(read);
    }
    log::info!(
        "scout {session_id}: empty extract with {} status permalinks (articles={}, tweet_testids={}); adapting",
        signal.status_permalinks,
        signal.articles,
        signal.tweet_testids
    );

    // 1) Session override already empty → try persisted JS from a prior session (skip if same as primary).
    if session_js.is_none() {
        let persisted = {
            let db = env.db.lock().unwrap();
            load_persisted_js(&db)
        };
        if let Some(js) = persisted {
            let d = env.browser.lock().await;
            if d.is_running() {
                if let Ok(adapted) = eval_feed_read(&d, &js).await {
                    if !adapted.posts.is_empty() {
                        log::info!("scout {session_id}: recovered feed via persisted adaptive extract");
                        *session_js = Some(js);
                        return Ok(adapted);
                    }
                }
            }
        }
    }

    // 2) Local resilient extract (no model required).
    {
        let local = local_extract_js();
        let d = env.browser.lock().await;
        if d.is_running() {
            if let Ok(adapted) = eval_feed_read(&d, &local).await {
                if !adapted.posts.is_empty() {
                    log::info!("scout {session_id}: recovered feed via local adaptive extract");
                    if let Ok(()) = {
                        let db = env.db.lock().unwrap();
                        persist_extract_js(&db, &local)
                    } {
                        // kept across sessions
                    }
                    *session_js = Some(local);
                    return Ok(adapted);
                }
            }
        }
    }

    // 3) Browser Navigation model (in-app picker): reusable JS or one-shot cards.
    if *model_adapts > 0 && env.completion.is_configured(crate::completion::TaskSlot::BrowserNavigation) {
        *model_adapts -= 1;
        let plan = env.cancellable(ask_model(&*env.completion, &signal)).await.flatten();
        match plan {
            Some(AdaptPlan::ExtractJs(js)) => {
                let d = env.browser.lock().await;
                if d.is_running() {
                    match eval_feed_read(&d, &js).await {
                        Ok(adapted) if !adapted.posts.is_empty() => {
                            log::info!("scout {session_id}: recovered feed via model extract_js");
                            let _ = {
                                let db = env.db.lock().unwrap();
                                persist_extract_js(&db, &js)
                            };
                            *session_js = Some(js);
                            return Ok(adapted);
                        }
                        Ok(_) => log::info!("scout {session_id}: model extract_js still empty; continuing"),
                        Err(e) => log::info!("scout {session_id}: model extract_js failed ({e}); continuing"),
                    }
                }
            }
            Some(AdaptPlan::Cards(cards)) => {
                log::info!("scout {session_id}: recovered {} posts via model cards (one-shot)", cards.posts.len());
                // Seed session/local store with the resilient extract so the next scroll does not re-ask.
                if session_js.is_none() {
                    let local = local_extract_js();
                    let _ = {
                        let db = env.db.lock().unwrap();
                        persist_extract_js(&db, &local)
                    };
                    *session_js = Some(local);
                }
                return Ok(cards);
            }
            Some(AdaptPlan::GiveUp(reason)) => {
                log::info!("scout {session_id}: model gave up adapting ({reason}); continuing");
            }
            None => {
                log::info!("scout {session_id}: model adapt unavailable; continuing");
            }
        }
    }

    Ok(read)
}

pub async fn run_session(env: &ScoutEnv<'_>, session_id: &str, params: &SessionParams) -> SessionSummary {
    let started = Instant::now();
    let max_duration = Duration::from_secs(params.max_duration_sec.max(0) as u64);
    let mut seen_in_session: HashSet<String> = HashSet::new();
    let mut filtered = FilterCounts::default();
    let (mut scored, mut queued, mut heuristic_scored) = (0i64, 0i64, 0i64);
    let mut model_name = String::from("heuristic");
    let mut empty_scrolls = 0u32;
    let mut soft_errors = Strikes::default();
    let mut format_candidates = 0i64;
    let mut fresh_evaluated = 0i64;
    let mut last_scroll_ok = true;
    let mut model_recoveries = super::recover::MAX_MODEL_RECOVERIES;
    let mut model_adapts = super::adapt::MAX_MODEL_ADAPTS;
    // Set after a successful adaptive extract so later scrolls reuse it (also written to app_settings).
    let mut session_adapt_js: Option<String> = None;
    let mut new_this_cycle = 0usize;
    let mut idle_cycles = 0u32;
    let mut max_age_secs = DEFAULT_MAX_AGE_SECS;
    let scanned_ceiling = params.max_posts.saturating_mul(SCANNED_CEILING_FACTOR);
    let viral_thresholds = {
        let db = env.db.lock().unwrap();
        crate::formats::repo::get_thresholds(&db).unwrap_or_default()
    };

    let mut search_mode = params.feed_source == "keywords";
    let (prefs, rubric, rubric_version) = {
        let db = env.db.lock().unwrap();
        let mut prefs = get_preferences(&db, env.profile_id).ok().flatten().unwrap_or_default();
        if search_mode {
            // Session keywords are the niche for this run, so an added topic is not scored as off-niche.
            prefs.niche_topics = params.keywords.clone();
        }
        let (v, text) = repo::ensure_default_rubric(&db, env.profile_id).unwrap_or_else(|_| (0, super::score::DEFAULT_RUBRIC.to_string()));
        let rubric = format!("{}\n{}", rubric_with_preferences(&text, &prefs), calibration_note(params.threshold));
        (prefs, rubric, v)
    };

    let watchlist = get_watchlist(&env.db.lock().unwrap());
    let mut lanes: Vec<Lane> = if search_mode { search::lanes(&params.keywords) } else { vec![] };
    let mut targets: Vec<String> = if search_mode { lanes.iter().map(|l| l.url.clone()).collect() } else { targets(&params.feed_source, &watchlist) };
    let mut keyword_stats: Vec<KeywordStat> = params.keywords.iter().map(|k| KeywordStat { keyword: k.clone(), ..Default::default() }).collect();
    let (mut lane_evaluated, mut lane_scrolls, mut found_since_dry) = (0usize, 0u32, 0usize);
    let mut rechecks_left = search::DRY_RECHECKS;
    let mut following_in_play = uses_following(&params.feed_source);
    let per_target_for = |n: usize| ((params.max_posts as usize).div_ceil(n.max(1))).max(5);
    let quota_for = |n: usize| params.stop_after_queued.filter(|_| n > 1).map(|q| ((q + n as i64 - 1) / n as i64).max(1));
    let mut per_target = per_target_for(targets.len());
    let mut queued_quota = quota_for(targets.len());
    // Set where a source runs dry; handled at the top of the loop, which widens, switches source or keeps going
    // while the target is not met, and only otherwise ends the session with this reason.
    let mut ran_dry: Option<&'static str> = None;
    let mut switched_source = false;
    let mut stale_ids: Vec<String> = vec![];
    let (mut target_idx, mut target_new) = (0usize, 0usize);
    let mut target_queued_start = 0i64;
    let mut reloaded_this_target = false;
    let mut paused_total = Duration::ZERO;
    let mut thumb_budget = MAX_THUMBS_PER_SESSION;
    let mut reply_budget = env.reply_reads;
    let initial_url = targets.first().map(String::as_str).unwrap_or(X_HOME_URL);
    if env
        .cancellable(async {
            let d = env.browser.lock().await;
            if d.is_running() {
                let _ = visit(&*d, initial_url, following_in_play).await;
            }
        })
        .await
        .is_some()
        && env.pause_ms.1 > 0
    {
        env.sleep(Duration::from_millis(2500)).await;
    }

    let reason: String = 'main: loop {
        wait_until_clear(env, session_id, &mut paused_total).await;
        if env.kill.is_engaged() {
            break "killed".into();
        }
        if env.stop.is_stopped() {
            break "stopped".into();
        }
        if started.elapsed().saturating_sub(paused_total) >= max_duration {
            break "duration".into();
        }
        if fresh_evaluated >= params.max_posts || seen_in_session.len() as i64 >= scanned_ceiling {
            break "post_cap".into();
        }
        if params.stop_after_queued.is_some_and(|n| queued >= n) {
            break "queue_goal".into();
        }
        if targets.is_empty() && ran_dry.is_none() {
            ran_dry = Some("feed_exhausted");
        }
        if let Some(why) = ran_dry.take() {
            if !params.stop_after_queued.is_some_and(|n| queued < n) {
                break why.into();
            }
            let fallback = fallback_targets(if search_mode { "for_you" } else { &params.feed_source }, &watchlist);
            let step = if max_age_secs < WIDE_MAX_AGE_SECS {
                widen_age(&mut max_age_secs, &mut seen_in_session, &mut stale_ids);
                "widen_age"
            } else if !switched_source && fallback != targets {
                switched_source = true;
                search_mode = false;
                lanes.clear();
                targets = fallback;
                following_in_play = true;
                "switch_source"
            } else if targets.iter().any(|t| is_endless(t)) {
                "keep_going"
            } else {
                break why.into();
            };
            log::info!("scout {session_id}: {why} with {queued} queued, short of the target; {step}");
            env.sink.emit("scout:fallback", json!({ "session_id": session_id, "step": step, "after": why, "queued": queued }));
            if step != "keep_going" {
                let detail = if step == "widen_age" { "Now reading posts up to 12h old." } else { "Switched to the For You and Following timelines." };
                record_activity(env, "scout", "Scout ran dry and kept going", Some(detail), None);
            }
            (target_idx, target_new, empty_scrolls, lane_scrolls, lane_evaluated, found_since_dry) = (0, 0, 0, 0, 0, 0);
            (idle_cycles, new_this_cycle, rechecks_left) = (0, 0, search::DRY_RECHECKS);
            target_queued_start = queued;
            reloaded_this_target = false;
            per_target = per_target_for(targets.len());
            queued_quota = quota_for(targets.len());
            let pause = if step == "keep_going" && env.pause_ms.1 > 0 { jitter(KEEP_GOING_PAUSE_MS) } else { 0 };
            if !env.sleep(Duration::from_millis(pause)).await {
                continue 'main;
            }
            let Some(visited) = env
                .cancellable(async {
                    let d = env.browser.lock().await;
                    visit(&*d, &targets[0], following_in_play).await
                })
                .await
            else {
                continue 'main;
            };
            if let Err(e) = visited {
                if soft_fail(env, session_id, &mut soft_errors, "open the next feed", &e.to_string(), &targets[0], following_in_play).await {
                    continue;
                }
                break "browser_error".into();
            }
            if !env.sleep(Duration::from_millis(jitter(env.pause_ms).max(env.pause_ms.0))).await {
                continue 'main;
            }
            continue;
        }

        let Some(read) = env
            .cancellable(read_feed_with_adapt(env, session_id, &mut session_adapt_js, &mut model_adapts))
            .await
        else {
            continue 'main;
        };
        let read = match read {
            Ok(r) => r,
            Err(e) => {
                last_scroll_ok = false;
                if soft_fail(env, session_id, &mut soft_errors, "read the page", &e, &targets[target_idx], following_in_play).await {
                    continue;
                }
                break "browser_error".into();
            }
        };
        match read.state.as_str() {
            other => {
                if let Some(halt) = BrowserState::from_page_state(other) {
                    record_activity(env, "challenge", &format!("Scout stopped: {}", halt.message()), Some("Fix it in the X window, then press Resume."), Some(false));
                    report_halt(env.sink, halt, "scout");
                    break halt.as_str().into();
                }
            }
        }

        let cfg = FilterConfig {
            now_unix: now_unix(),
            max_age_secs,
            own_handle: read.me.clone(),
            avoid_accounts: prefs.avoid_accounts.clone(),
            languages: prefs.languages.clone(),
        };
        let read_empty = read.empty;
        let queued_before = queued;
        let mut new_ids = 0;
        let mut candidates: Vec<Candidate> = vec![];
        for post in read.posts {
            let Some(id) = post.id.clone() else {
                filtered.invalid += 1;
                continue;
            };
            if seen_in_session.contains(&id) {
                continue;
            }
            if fresh_evaluated >= params.max_posts || seen_in_session.len() as i64 >= scanned_ceiling {
                break;
            }
            seen_in_session.insert(id.clone());
            new_ids += 1;
            target_new += 1;
            new_this_cycle += 1;
            let metrics = post.metrics_label.as_deref().map(parse_metrics_label).unwrap_or_default();
            let author_followers = post.handle.as_deref().and_then(|h| {
                let db = env.db.lock().unwrap();
                repo::lookup_author_followers(&db, env.profile_id, h)
            });
            if consider_for_formats(env, &viral_thresholds, &post, &metrics, read.me.as_deref(), author_followers) {
                format_candidates += 1;
            }
            let drop = {
                let db = env.db.lock().unwrap();
                classify(&post, &cfg, &|pid| repo::has_evaluation(&db, env.profile_id, pid) || repo::already_engaged(&db, env.profile_id, pid))
            };
            if drop != Some(super::filter::Dropped::Seen) {
                fresh_evaluated += 1;
            }
            if let Some(d) = drop {
                if matches!(d, super::filter::Dropped::Stale) && max_age_secs < WIDE_MAX_AGE_SECS {
                    stale_ids.push(id);
                }
                filtered.record(d);
                continue;
            }
            let age_secs = post.time.as_deref().and_then(parse_rfc3339_unix).map(|t| (cfg.now_unix - t).max(0)).unwrap_or(3600);
            let v = velocity(&metrics, age_secs);
            let outlier = outlier_for(&post, &metrics, age_secs / 60, author_followers, &[]);
            candidates.push(Candidate { post, metrics, age_minutes: age_secs / 60, velocity: v, author_followers, outlier, image: None });
            if search_mode {
                lane_evaluated += 1;
                found_since_dry += 1;
            }
        }
        if max_age_secs == DEFAULT_MAX_AGE_SECS && queued == 0 && filtered.stale >= WIDEN_AGE_AFTER_STALE {
            widen_age(&mut max_age_secs, &mut seen_in_session, &mut stale_ids);
            log::info!("scout {session_id}: most posts were older than 6h and nothing is queued; widening to 12h");
        }
        read_reply_concentration(env, session_id, &mut candidates, &mut reply_budget).await;
        attach_thumbnails(env, &mut candidates, &mut thumb_budget).await;
        if env.should_stop() {
            continue 'main;
        }

        for batch in candidates.chunks(BATCH_SIZE) {
            if env.should_stop() {
                continue 'main;
            }
            let Some(results) = score_batch(env, &rubric, batch, &prefs, &mut heuristic_scored, &mut model_name).await else {
                continue 'main;
            };
            if env.should_stop() {
                continue 'main;
            }
            let mut to_draft: Vec<(String, String, String)> = vec![];
            {
                let db = env.db.lock().unwrap();
                for (c, s, model) in results {
                    let source = if switched_source { source_label(&targets[target_idx]) } else { params.feed_source.as_str() };
                    let Ok(obs) = repo::upsert_observed(&db, env.profile_id, &c.post, &c.metrics, c.velocity, source, c.author_followers) else { continue };
                    if let Ok(eval_id) = repo::insert_evaluation_with_outlier(
                        &db,
                        &obs,
                        session_id,
                        rubric_version,
                        &model,
                        s.score,
                        &s.angle,
                        &s.reasoning,
                        Some(c.outlier.outlier_score),
                        &c.outlier.breakout_flags,
                    ) {
                        scored += 1;
                        if s.score >= params.threshold {
                            queued += 1;
                            to_draft.push((eval_id, s.angle, s.reasoning));
                        }
                    }
                }
            }
            if env.completion.is_configured(TaskSlot::ReplyDrafting) && !to_draft.is_empty() {
                for (eval_id, angle, reasoning) in to_draft {
                    if env.should_stop() {
                        continue 'main;
                    }
                    let prep = {
                        let db = env.db.lock().unwrap();
                        let Ok(draft_id) = draft_repo::create_for_evaluation(&db, env.profile_id, &eval_id) else { continue };
                        let Ok(view) = draft_repo::get_view(&db, &draft_id) else { continue };
                        if !view.edited_text.trim().is_empty() || !view.variants.is_empty() {
                            continue;
                        }
                        let Ok(style) = draft_repo::load_style_for_generation(&db, env.profile_id, &view.post.text) else { continue };
                        let context = draft_repo::post_context(&db, &view.post.observed_id).ok().flatten();
                        Some((draft_id, view, style, context))
                    };
                    let Some((draft_id, view, style, context)) = prep else { continue };
                    let req = GenRequest {
                        quote: view.kind == "quote",
                        handle: &view.post.handle,
                        post_text: &view.post.text,
                        max_chars: DEFAULT_MAX_CHARS,
                        style: &style,
                        instruction: Instruction::Fresh,
                        current: None,
                        angle: (!angle.trim().is_empty()).then_some(angle.as_str()),
                        model_hint: None,
                        context: context.as_deref(),
                        why_working: (!reasoning.trim().is_empty()).then_some(reasoning.as_str()),
                    };
                    let Some(res) = env.cancellable(draft_gen::generate(&*env.completion, &req)).await else {
                        continue 'main;
                    };
                    if let Ok(gen) = res {
                        let db = env.db.lock().unwrap();
                        let _ = draft_repo::add_variants(&db, &draft_id, &gen.variants, &gen.model);
                    }
                }
            }
        }
        if env.should_stop() {
            continue 'main;
        }

        let lane = lanes.get(target_idx);
        if let Some(stat) = lane.and_then(|l| keyword_stats.iter_mut().find(|s| s.keyword == l.keyword)) {
            stat.read += new_ids as i64;
            stat.queued += queued - queued_before;
        }
        let scanned = seen_in_session.len() as i64;
        {
            let db = env.db.lock().unwrap();
            let _ = repo::update_progress(&db, session_id, scanned, queued);
        }
        env.sink.emit(
            "scout:progress",
            json!({
                "session_id": session_id, "scanned": scanned, "queued": queued, "target": params.stop_after_queued, "scored": scored,
                "elapsed_sec": started.elapsed().as_secs(), "filtered": filtered,
                "keyword": lane.map(|l| l.keyword.clone()), "search_tab": lane.map(|l| l.tab.as_str()),
            }),
        );

        if new_ids == 0 {
            // Only count an empty scroll when the previous iteration actually scrolled, and, on a search lane
            // revisited from the top, only once it is past the cards read on its earlier turn.
            if last_scroll_ok && lane.is_none_or(|l| lane_scrolls >= l.depth) {
                empty_scrolls += 1;
            }
        } else {
            empty_scrolls = 0;
        }
        // A search that stops yielding has run out of results, so search lanes rotate instead of recovering.
        if !search_mode && empty_scrolls == RECOVER_AFTER_EMPTY_SCROLLS {
            if recover_stall(env, session_id, &targets[target_idx], following_in_play, &mut model_recoveries).await {
                reloaded_this_target = true;
            }
            if env.should_stop() {
                continue 'main;
            }
        }

        if search_mode && !params.stop_after_queued.is_some_and(|n| queued >= n) {
            let dry = (read_empty && new_ids == 0) || empty_scrolls >= search::LANE_EMPTY_SCROLLS;
            let turn_over = lane_evaluated >= search::SLICE_EVALUATED || queued - target_queued_start >= search::SLICE_QUEUED || target_new >= search::SLICE_READ;
            if dry || turn_over {
                let idx = target_idx;
                lanes[idx].depth = lanes[idx].depth.max(lane_scrolls);
                lanes[idx].depleted |= dry;
                let next = match search::next_active(&lanes, idx) {
                    Some(n) => n,
                    None => {
                        if found_since_dry > 0 {
                            rechecks_left = search::DRY_RECHECKS;
                        }
                        if rechecks_left == 0 {
                            ran_dry = Some("keywords_checked");
                            continue 'main;
                        }
                        rechecks_left -= 1;
                        found_since_dry = 0;
                        env.sink.emit("scout:waiting", json!({ "session_id": session_id, "keywords_recheck": search::DRY_RECHECKS - rechecks_left }));
                        let wait = if env.pause_ms.1 > 0 { jitter(search::RECHECK_PAUSE_MS) } else { 0 };
                        if !env.sleep(Duration::from_millis(wait)).await {
                            continue 'main;
                        }
                        search::reopen_latest(&mut lanes);
                        match search::next_active(&lanes, idx) {
                            Some(n) => n,
                            None => {
                                ran_dry = Some("keywords_checked");
                                continue 'main;
                            }
                        }
                    }
                };
                (target_new, lane_evaluated) = (0, 0);
                target_queued_start = queued;
                if next != idx || dry {
                    target_idx = next;
                    (empty_scrolls, lane_scrolls) = (0, 0);
                    let switch = if env.pause_ms.1 > 0 { jitter(search::SWITCH_PAUSE_MS) } else { 0 };
                    if !env.sleep(Duration::from_millis(switch)).await {
                        continue 'main;
                    }
                    let Some(visited) = env
                        .cancellable(async {
                            let d = env.browser.lock().await;
                            visit(&*d, &targets[target_idx], false).await
                        })
                        .await
                    else {
                        continue 'main;
                    };
                    if let Err(e) = visited {
                        if soft_fail(env, session_id, &mut soft_errors, "open the next search", &e.to_string(), &targets[target_idx], false).await {
                            continue;
                        }
                        break 'main "browser_error".into();
                    }
                    if !env.sleep(Duration::from_millis(jitter(env.pause_ms).max(env.pause_ms.0))).await {
                        continue 'main;
                    }
                    continue;
                }
            }
        }
        if !search_mode && empty_scrolls == RELOAD_AFTER_EMPTY_SCROLLS && !reloaded_this_target {
            reloaded_this_target = true;
            let Some(visited) = env
                .cancellable(async {
                    let d = env.browser.lock().await;
                    visit(&*d, &targets[target_idx], following_in_play).await
                })
                .await
            else {
                continue 'main;
            };
            if let Err(e) = visited {
                if soft_fail(env, session_id, &mut soft_errors, "reload the feed", &e.to_string(), &targets[target_idx], following_in_play).await {
                    continue;
                }
                break 'main "browser_error".into();
            }
            if !env.sleep(Duration::from_millis(jitter(env.pause_ms).max(env.pause_ms.0))).await {
                continue 'main;
            }
            continue;
        }
        let quota_met = queued_quota.is_some_and(|q| queued - target_queued_start >= q);
        let target_done = !search_mode && (empty_scrolls >= EXHAUSTED_AFTER_EMPTY_SCROLLS || (targets.len() > 1 && (target_new >= per_target || quota_met)));
        if target_done {
            if target_idx + 1 >= targets.len() {
                // Home timelines keep producing posts: cool down, start the round again, and only give up after
                // several whole rounds in a row found nothing new.
                if !targets.iter().any(|t| is_endless(t)) {
                    ran_dry = Some("feed_exhausted");
                    continue 'main;
                }
                idle_cycles = if new_this_cycle == 0 { idle_cycles + 1 } else { 0 };
                new_this_cycle = 0;
                if idle_cycles >= MAX_FEED_RELOADS {
                    ran_dry = Some("feed_exhausted");
                    continue 'main;
                }
                log::info!("scout {session_id}: feed round finished with {queued} queued; cooling down and starting another round");
                env.sink.emit("scout:waiting", json!({ "session_id": session_id, "round_idle": idle_cycles }));
                let cooldown = if env.pause_ms.1 == 0 { 0 } else { jitter((20_000, 45_000)) * u64::from(idle_cycles.max(1)) };
                if !env.sleep(Duration::from_millis(cooldown)).await {
                    continue 'main;
                }
                target_idx = usize::MAX;
            }
            target_idx = target_idx.wrapping_add(1);
            (target_new, empty_scrolls) = (0, 0);
            target_queued_start = queued;
            reloaded_this_target = false;
            let Some(visited) = env
                .cancellable(async {
                    let d = env.browser.lock().await;
                    visit(&*d, &targets[target_idx], following_in_play).await
                })
                .await
            else {
                continue 'main;
            };
            if let Err(e) = visited {
                if soft_fail(env, session_id, &mut soft_errors, "open the next feed", &e.to_string(), &targets[target_idx], following_in_play).await {
                    continue;
                }
                break 'main "browser_error".into();
            }
            if !env.sleep(Duration::from_millis(jitter(env.pause_ms).max(env.pause_ms.0))).await {
                continue 'main;
            }
            continue;
        }

        if env.should_stop() {
            continue 'main;
        }
        let Some(scrolled) = env
            .cancellable(async {
                let d = env.browser.lock().await;
                let stalled = empty_scrolls.min(6) as f64;
                let delta = 700.0 + jitter((0, 400)) as f64 + stalled * 350.0;
                if empty_scrolls > 0 {
                    let _ = d.eval_json(&selectors::retry_feed_js()).await;
                }
                let c = d.eval_json(&selectors::viewport_center_js()).await.ok();
                let (x, y) = c.as_ref().and_then(|c| Some((c["x"].as_f64()?, c["y"].as_f64()?))).filter(|(x, y)| *x > 0.0 && *y > 0.0).unwrap_or((280.0, 450.0));
                let _ = d.eval_json(&selectors::set_busy_js(true)).await;
                let scrolled = d.wheel_scroll(x, y, delta).await;
                let _ = d.eval_json(&selectors::set_busy_js(false)).await;
                scrolled
            })
            .await
        else {
            continue 'main;
        };
        if let Err(e) = scrolled {
            last_scroll_ok = false;
            if soft_fail(env, session_id, &mut soft_errors, "scroll the feed", &e.to_string(), &targets[target_idx], following_in_play).await {
                continue;
            }
            break 'main "browser_error".into();
        }
        last_scroll_ok = true;
        lane_scrolls += 1;
        if soft_errors.any() {
            log::info!("scout {session_id}: recovered from a browser error and kept scrolling");
            soft_errors = Strikes::default();
        }
        if !env.sleep(Duration::from_millis(jitter(env.pause_ms))).await {
            continue;
        }
        if empty_scrolls > 0 && env.pause_ms.1 > 0 && !env.sleep(Duration::from_millis(1200 * u64::from(empty_scrolls.min(4)))).await {
            continue;
        }
    };

    let scanned = seen_in_session.len() as i64;
    let summary = SessionSummary { reason: reason.clone(), scanned, scored, queued, filtered, model: model_name, heuristic_scored, format_candidates, keywords: keyword_stats };
    {
        let db = env.db.lock().unwrap();
        let _ = repo::update_progress(&db, session_id, scanned, queued);
        let _ = repo::finish_session(&db, session_id, &reason, &serde_json::to_string(&summary).unwrap_or_default());
    }
    record_activity(
        env,
        "scout",
        &format!("Scout finished ({reason})"),
        Some(&format!("{scanned} scanned, {scored} scored, {queued} queued, {format_candidates} viral format candidates")),
        Some(!matches!(reason.as_str(), "browser_error" | "logged_out" | "challenge" | "suspended" | "locked")),
    );
    env.sink.emit("scout:finished", json!({ "session_id": session_id, "summary": summary }));
    summary
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::browser::mock::MockDriver;
    use crate::browser::ChromeLaunchConfig;
    use crate::completion::{ScriptedProvider, UnconfiguredProvider};
    use crate::control::CollectSink;
    use crate::drafts::repo::testutil::db;
    use serde_json::{json, Value};

    fn feed(n: usize, start: usize) -> Value {
        let posts: Vec<Value> = (start..start + n)
            .map(|i| {
                json!({
                    "id": format!("{}", 1000 + i), "handle": format!("user{i}"), "author": "U", "text": format!("post number {i}?"),
                    "lang": "en", "promoted": false, "reply_restricted": false, "has_media": false,
                    "time": crate::util::now_rfc3339(), "metrics_label": "2 replies, 3 reposts, 40 likes, 1 bookmarks, 900 views"
                })
            })
            .collect();
        json!({ "state": "ok", "me": "me", "url": "https://x.com/home", "posts": posts })
    }

    async fn browser(mock: &MockDriver) -> BrowserService {
        let svc = BrowserService::new(Box::new(mock.clone()));
        svc.launch(ChromeLaunchConfig { binary_path: "/x".into(), profile_dir: "/p".into(), start_url: X_HOME_URL.into(), width: 1, height: 1, invisible: false }).await.unwrap();
        svc
    }

    fn params(max_posts: i64, stop_after: Option<i64>) -> SessionParams {
        SessionParams { feed_source: "for_you".into(), max_duration_sec: 60, max_posts, stop_after_queued: stop_after, threshold: 0.0, keywords: vec![] }
    }

    fn keyword_params(keywords: &[&str], max_posts: i64, stop_after: Option<i64>) -> SessionParams {
        SessionParams { feed_source: "keywords".into(), keywords: keywords.iter().map(|k| k.to_string()).collect(), ..params(max_posts, stop_after) }
    }

    /// A mock whose page content depends on the last URL navigated to.
    fn search_mock(page: impl Fn(&str) -> Value + Send + Sync + 'static) -> MockDriver {
        let m = MockDriver::new();
        let calls = m.calls.clone();
        m.with_eval_fn(move |js| {
            if !js.contains("posts.push") {
                return json!(null);
            }
            let url = calls.lock().unwrap().iter().rev().find_map(|c| c.strip_prefix("navigate ").map(str::to_string)).unwrap_or_default();
            page(&url)
        })
    }

    fn search_feed(n: usize, start: usize) -> Value {
        let mut f = feed(n, start);
        f["url"] = json!("https://x.com/search");
        f
    }

    fn empty_search() -> Value {
        json!({ "state": "ok", "me": "me", "url": "https://x.com/search", "posts": [], "empty": true })
    }

    struct Fixture {
        db: Mutex<Connection>,
        profile: String,
        kill: KillSwitch,
        sink: CollectSink,
        stop: StopSignal,
        pause: AtomicBool,
    }

    fn fixture() -> Fixture {
        let (conn, profile) = db();
        Fixture { db: Mutex::new(conn), profile, kill: KillSwitch::default(), sink: CollectSink::default(), stop: StopSignal::new(), pause: AtomicBool::new(false) }
    }

    fn env<'a>(f: &'a Fixture, b: &'a BrowserService, p: Arc<dyn CompletionProvider>) -> ScoutEnv<'a> {
        ScoutEnv { db: &f.db, browser: b, completion: p, kill: &f.kill, sink: &f.sink, profile_id: &f.profile, stop: &f.stop, pause: &f.pause, thumbs_dir: None, idle_poll_ms: 2, pause_ms: (0, 0), relaunch: None, reply_reads: super::super::replies::REPLY_READS_PER_SESSION }
    }

    #[tokio::test]
    async fn stops_at_the_post_cap_and_scores_with_heuristic_when_no_model() {
        let mock = MockDriver::new().with_eval_fn(|_| feed(12, 0));
        let b = browser(&mock).await;
        let f = fixture();
        let p = params(8, None);
        let sid = repo::create_session(&f.db.lock().unwrap(), &f.profile, &p).unwrap();
        let s = run_session(&env(&f, &b, Arc::new(UnconfiguredProvider)), &sid, &p).await;
        assert_eq!((s.reason.as_str(), s.scanned, s.scored), ("post_cap", 8, 8));
        assert_eq!(s.heuristic_scored, 8);
        let n: i64 = f.db.lock().unwrap().query_row("SELECT COUNT(*) FROM scout_evaluations WHERE model_used = 'heuristic'", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 8);
        let events = f.sink.0.lock().unwrap();
        assert!(events.iter().any(|(e, _)| e == "scout:progress") && events.last().unwrap().0 == "scout:finished");
    }

    /// Stock extract empty + status permalinks → local adaptive extract recovers without ending the session.
    #[tokio::test]
    async fn empty_stock_extract_self_heals_via_local_adaptive_js() {
        let stock_empty = json!({ "state": "ok", "me": "me", "url": "https://x.com/home", "posts": [], "empty": false });
        let probe = json!({
            "articles": 19, "tweet_testids": 0, "status_permalinks": 5,
            "samples": [{ "href": "/a/status/1", "text": "hi" }]
        });
        let healed = feed(5, 0);
        let mock = MockDriver::new().with_eval_fn(move |js| {
            if super::super::adapt::is_probe_js(js) {
                return probe.clone();
            }
            if super::super::adapt::is_local_adapt_js(js) || js.contains("scout.adaptive") {
                return healed.clone();
            }
            // Stock extract_feed_js and unrelated page scripts.
            if js.contains("posts.push") {
                return stock_empty.clone();
            }
            json!(null)
        });
        let b = browser(&mock).await;
        let f = fixture();
        let p = params(4, None);
        let sid = repo::create_session(&f.db.lock().unwrap(), &f.profile, &p).unwrap();
        let s = run_session(&env(&f, &b, Arc::new(UnconfiguredProvider)), &sid, &p).await;
        assert!(s.scanned >= 4, "adaptive extract should surface posts: {s:?}");
        assert_ne!(s.reason, "browser_error");
        let persisted = crate::storage::repo::get_setting(&f.db.lock().unwrap(), super::super::adapt::SETTING_EXTRACT_JS)
            .unwrap()
            .expect("local adapt JS persisted for later sessions");
        assert!(super::super::adapt::is_local_adapt_js(&persisted));
    }

    /// Model cards path recovers one viewport and does not burn the session when stock is empty.
    #[tokio::test]
    async fn empty_stock_extract_uses_model_cards_when_local_also_empty() {
        let stock_empty = json!({ "state": "ok", "me": "me", "url": "https://x.com/home", "posts": [], "empty": false });
        let probe = json!({
            "articles": 12, "tweet_testids": 0, "status_permalinks": 4,
            "samples": [{ "href": "/b/status/2", "text": "yo" }]
        });
        let local_empty = json!({ "state": "ok", "me": "me", "posts": [], "empty": false });
        let mock = MockDriver::new().with_eval_fn(move |js| {
            if super::super::adapt::is_probe_js(js) {
                return probe.clone();
            }
            if super::super::adapt::is_local_adapt_js(js) {
                return local_empty.clone();
            }
            if js.contains("posts.push") {
                return stock_empty.clone();
            }
            json!(null)
        });
        let now = crate::util::now_rfc3339();
        let cards = format!(
            r#"{{"action":"cards","posts":[
            {{"id":"2001","handle":"n","author":"N","text":"adapted one?","lang":"en","promoted":false,"time":"{now}","metrics_label":"1 replies, 1 reposts, 10 likes, 1 bookmarks, 100 views"}},
            {{"id":"2002","handle":"n","author":"N","text":"adapted two?","lang":"en","promoted":false,"time":"{now}","metrics_label":"1 replies, 1 reposts, 10 likes, 1 bookmarks, 100 views"}},
            {{"id":"2003","handle":"n","author":"N","text":"adapted three?","lang":"en","promoted":false,"time":"{now}","metrics_label":"1 replies, 1 reposts, 10 likes, 1 bookmarks, 100 views"}}
        ]}}"#
        );
        // ScriptedProvider: first complete() gets the first vec entry (rev-collected then pop).
        let scores = r#"{"scores":[
            {"id":"2001","score":90,"angle":"a","reasoning":"r"},
            {"id":"2002","score":90,"angle":"a","reasoning":"r"},
            {"id":"2003","score":90,"angle":"a","reasoning":"r"}
        ]}"#;
        let provider = Arc::new(ScriptedProvider::new(vec![cards.as_str(), scores, scores]));
        let b = browser(&mock).await;
        let f = fixture();
        let p = params(3, Some(1));
        let sid = repo::create_session(&f.db.lock().unwrap(), &f.profile, &p).unwrap();
        let s = run_session(&env(&f, &b, provider.clone()), &sid, &p).await;
        assert!(provider.call_count() >= 1, "Browser Navigation slot should be asked");
        assert!(s.scanned >= 1, "model cards should queue: {s:?}");
        assert_ne!(s.reason, "browser_error");
    }

    #[tokio::test]
    async fn over_performing_feed_posts_become_format_candidates_during_a_normal_run() {
        let viral = |id: &str, handle: &str, promoted: bool| {
            json!({
                "id": id, "handle": handle, "author": "V", "text": format!("viral post {id}"), "lang": "en", "promoted": promoted,
                "reply_restricted": false, "has_media": false, "time": crate::util::now_rfc3339(),
                "metrics_label": "60 replies, 120 reposts, 900 likes, 80 bookmarks, 90000 views"
            })
        };
        let mock = MockDriver::new().with_eval_fn(move |_| {
            let mut f = feed(4, 0);
            let posts = f["posts"].as_array_mut().unwrap();
            posts.push(viral("5000", "star", false));
            posts.push(viral("5001", "me", false));
            posts.push(viral("5002", "paid", true));
            f
        });
        let b = browser(&mock).await;
        let f = fixture();
        let p = params(7, None);
        let sid = repo::create_session(&f.db.lock().unwrap(), &f.profile, &p).unwrap();
        let s = run_session(&env(&f, &b, Arc::new(UnconfiguredProvider)), &sid, &p).await;
        assert_eq!(s.format_candidates, 1, "ordinary, own and promoted posts are not candidates");
        let db = f.db.lock().unwrap();
        let cands = crate::formats::repo::list_candidates(&db, &f.profile, "pending", 10).unwrap();
        assert_eq!(cands.len(), 1);
        assert_eq!((cands[0].platform_post_id.as_str(), cands[0].source.as_str()), ("5000", "scout"));
    }

    #[tokio::test]
    async fn stops_when_the_queue_goal_is_reached() {
        let mock = MockDriver::new().with_eval_fn(|_| feed(10, 0));
        let b = browser(&mock).await;
        let f = fixture();
        let p = params(100, Some(3));
        let sid = repo::create_session(&f.db.lock().unwrap(), &f.profile, &p).unwrap();
        let s = run_session(&env(&f, &b, Arc::new(UnconfiguredProvider)), &sid, &p).await;
        assert_eq!(s.reason, "queue_goal");
        assert!(s.queued >= 3);
    }

    #[tokio::test]
    async fn repeated_empty_scrolls_end_the_session() {
        let mock = MockDriver::new().with_eval_fn(|_| feed(3, 0));
        let b = browser(&mock).await;
        let f = fixture();
        let p = params(100, None);
        let sid = repo::create_session(&f.db.lock().unwrap(), &f.profile, &p).unwrap();
        let s = run_session(&env(&f, &b, Arc::new(UnconfiguredProvider)), &sid, &p).await;
        assert_eq!((s.reason.as_str(), s.scanned), ("feed_exhausted", 3));
    }

    #[tokio::test]
    async fn keeps_scrolling_through_a_stall_until_the_target_is_found() {
        use std::sync::atomic::AtomicUsize;
        let reads = Arc::new(AtomicUsize::new(0));
        let rc = reads.clone();
        let mock = MockDriver::new().with_eval_fn(move |js| {
            if js.contains("posts.push") {
                let n = rc.fetch_add(1, Ordering::SeqCst);
                return if n < 9 { feed(3, 0) } else { feed(12, 0) };
            }
            feed(3, 0)
        });
        let b = browser(&mock).await;
        let f = fixture();
        let p = params(500, Some(8));
        let sid = repo::create_session(&f.db.lock().unwrap(), &f.profile, &p).unwrap();
        let s = run_session(&env(&f, &b, Arc::new(UnconfiguredProvider)), &sid, &p).await;
        assert_eq!(s.reason, "queue_goal", "a feed that stalls for several scrolls is not exhausted");
        assert!(s.queued >= 8);
    }

    #[tokio::test]
    async fn model_scores_are_used_and_malformed_batches_fall_back() {
        let mock = MockDriver::new().with_eval_fn(|_| feed(2, 0));
        let b = browser(&mock).await;
        let f = fixture();
        let p = params(100, None);
        let sid = repo::create_session(&f.db.lock().unwrap(), &f.profile, &p).unwrap();
        let provider = Arc::new(ScriptedProvider::new(vec![r#"{"scores":[{"id":"1000","score":91,"angle":"ask back","reasoning":"early"}]}"#]));
        let s = run_session(&env(&f, &b, provider.clone()), &sid, &p).await;
        assert_eq!(s.scored, 2);
        assert_eq!(s.heuristic_scored, 1, "the post the model skipped is scored locally");
        let top: (f64, String) = f.db.lock().unwrap().query_row(
            "SELECT potential_score, model_used FROM scout_evaluations e JOIN observed_posts o ON o.id = e.observed_post_id WHERE o.platform_post_id = '1000'", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        // Model returned 91. Like-heavy feed fixture (40 likes / 2 replies / 1 bookmark) no longer
        // clears outlier ≥ 68 after LIKE_WEIGHT 0.7, so apply_outlier_and_preferences adds no bonus.
        assert_eq!((top.0, top.1.as_str()), (91.0, "scripted"));
        assert!(provider.requests.lock().unwrap()[0].user.starts_with(crate::guard::FENCE_OPEN));
    }

    #[tokio::test]
    async fn kill_switch_ends_the_session_and_skips_remaining_work() {
        let mock = MockDriver::new().with_eval_fn(|_| feed(5, 0));
        let b = browser(&mock).await;
        let f = fixture();
        f.kill.engage();
        let p = params(100, None);
        let sid = repo::create_session(&f.db.lock().unwrap(), &f.profile, &p).unwrap();
        let t = Instant::now();
        let s = run_session(&env(&f, &b, Arc::new(UnconfiguredProvider)), &sid, &p).await;
        assert_eq!((s.reason.as_str(), s.scanned), ("killed", 0));
        assert!(t.elapsed() < Duration::from_secs(2));
    }

    #[tokio::test]
    async fn logged_out_page_stops_cleanly() {
        let mock = MockDriver::new().with_eval_fn(|_| json!({ "state": "logged_out", "me": null, "posts": [] }));
        let b = browser(&mock).await;
        let f = fixture();
        let p = params(100, None);
        let sid = repo::create_session(&f.db.lock().unwrap(), &f.profile, &p).unwrap();
        let s = run_session(&env(&f, &b, Arc::new(UnconfiguredProvider)), &sid, &p).await;
        assert_eq!(s.reason, "logged_out");
    }

    #[tokio::test]
    async fn own_and_seen_posts_are_filtered() {
        let mock = MockDriver::new().with_eval_fn(|_| {
            let mut f = feed(3, 0);
            f["posts"][0]["handle"] = json!("me");
            f
        });
        let b = browser(&mock).await;
        let f = fixture();
        let p = params(100, None);
        let sid = repo::create_session(&f.db.lock().unwrap(), &f.profile, &p).unwrap();
        let s = run_session(&env(&f, &b, Arc::new(UnconfiguredProvider)), &sid, &p).await;
        assert_eq!((s.filtered.own, s.scored), (1, 2));
        let sid2 = repo::create_session(&f.db.lock().unwrap(), &f.profile, &p).unwrap();
        let s2 = run_session(&env(&f, &b, Arc::new(UnconfiguredProvider)), &sid2, &p).await;
        assert_eq!(s2.scored, 0, "already evaluated posts are not scored twice");
    }

    #[tokio::test]
    async fn posts_we_already_replied_to_are_not_scored_or_queued() {
        let mock = MockDriver::new().with_eval_fn(|_| feed(3, 0));
        let b = browser(&mock).await;
        let f = fixture();
        crate::publish::repo::record_event(&f.db.lock().unwrap(), &f.profile, "1001", "reply", "publish", true).unwrap();
        let p = params(100, None);
        let sid = repo::create_session(&f.db.lock().unwrap(), &f.profile, &p).unwrap();
        let s = run_session(&env(&f, &b, Arc::new(UnconfiguredProvider)), &sid, &p).await;
        assert_eq!((s.filtered.seen, s.scored, s.queued), (1, 2, 2));
        let db = f.db.lock().unwrap();
        let mut ids: Vec<String> = repo::queue(&db, &f.profile, 0.0, crate::scout::model::parse_rfc3339_unix(&crate::util::now_rfc3339()).unwrap(), 50)
            .unwrap()
            .into_iter()
            .map(|q| q.post.platform_post_id)
            .collect();
        ids.sort();
        assert_eq!(ids, vec!["1000", "1002"]);
    }

    #[tokio::test]
    async fn holds_while_the_user_is_active_and_resumes_when_idle() {
        use std::sync::atomic::AtomicUsize;
        let polls = Arc::new(AtomicUsize::new(0));
        let pc = polls.clone();
        let mock = MockDriver::new().with_eval_fn(move |js| {
            if js.contains("__sghActivity") && js.contains("return window[k].last") {
                let n = pc.fetch_add(1, Ordering::SeqCst);
                return json!(if n < 3 { 200 } else { 1_000_000 });
            }
            feed(10, 0)
        });
        let b = browser(&mock).await;
        let f = fixture();
        let p = params(5, None);
        let sid = repo::create_session(&f.db.lock().unwrap(), &f.profile, &p).unwrap();
        let s = run_session(&env(&f, &b, Arc::new(UnconfiguredProvider)), &sid, &p).await;
        assert_eq!(s.reason, "post_cap");
        assert!(polls.load(Ordering::SeqCst) >= 4);
        let ev = f.sink.0.lock().unwrap();
        let names: Vec<&str> = ev.iter().map(|(e, _)| e.as_str()).collect();
        let paused = names.iter().position(|e| *e == "scout:paused").expect("paused event");
        let resumed = names.iter().position(|e| *e == "scout:resumed").expect("resumed event");
        assert!(paused < resumed);
        assert_eq!(ev[paused].1["reason"], "user_activity");
        let reads = mock.calls().iter().filter(|c| c.contains("eval") && c.contains("posts.push")).count();
        assert!(reads >= 1);
    }

    #[tokio::test]
    async fn manual_pause_holds_until_released() {
        let mock = MockDriver::new().with_eval_fn(|_| feed(10, 0));
        let b = browser(&mock).await;
        let f = fixture();
        f.pause.store(true, Ordering::SeqCst);
        let p = params(5, None);
        let sid = repo::create_session(&f.db.lock().unwrap(), &f.profile, &p).unwrap();
        let e = env(&f, &b, Arc::new(UnconfiguredProvider));
        let run = run_session(&e, &sid, &p);
        let release = async {
            tokio::time::sleep(Duration::from_millis(40)).await;
            f.pause.store(false, Ordering::SeqCst);
        };
        let (s, _) = tokio::join!(run, release);
        assert_eq!(s.reason, "post_cap");
        let ev = f.sink.0.lock().unwrap();
        assert_eq!(ev.iter().find(|(e, _)| e == "scout:paused").unwrap().1["reason"], "manual");
        assert!(ev.iter().any(|(e, _)| e == "scout:resumed"));
    }

    fn navigations(mock: &MockDriver) -> Vec<String> {
        mock.calls().iter().filter_map(|c| c.strip_prefix("navigate ").map(str::to_string)).collect()
    }

    #[tokio::test]
    async fn keyword_session_runs_top_then_latest_and_skips_empty_searches() {
        let quiet_top = search::url("quiet", search::Tab::Top);
        let quiet_latest = search::url("quiet", search::Tab::Latest);
        let busy_top = search::url("busy", search::Tab::Top);
        let busy_latest = search::url("busy", search::Tab::Latest);
        let bt = busy_top.clone();
        let mock = search_mock(move |url| {
            if url.contains("quiet") {
                empty_search()
            } else if url == bt {
                search_feed(10, 0)
            } else {
                search_feed(10, 5)
            }
        });
        let b = browser(&mock).await;
        let f = fixture();
        let p = keyword_params(&["quiet", "busy"], 200, Some(15));
        let sid = repo::create_session(&f.db.lock().unwrap(), &f.profile, &p).unwrap();
        let s = run_session(&env(&f, &b, Arc::new(UnconfiguredProvider)), &sid, &p).await;
        assert_eq!(s.reason, "queue_goal", "an empty keyword never ends the session");
        assert_eq!(navigations(&mock), vec![quiet_top, busy_top, quiet_latest, busy_latest]);
        assert_eq!((s.scored, s.queued), (15, 15), "a post found on Top and Latest is scored once");
        let db = f.db.lock().unwrap();
        let evals: i64 = db.query_row("SELECT COUNT(*) FROM scout_evaluations", [], |r| r.get(0)).unwrap();
        assert_eq!(evals, 15);
        let src: String = db.query_row("SELECT DISTINCT feed_source FROM observed_posts", [], |r| r.get(0)).unwrap();
        assert_eq!(src, "keywords");
        let busy = s.keywords.iter().find(|k| k.keyword == "busy").unwrap();
        assert_eq!((busy.read, busy.queued), (15, 15));
        assert_eq!(s.keywords.iter().find(|k| k.keyword == "quiet").unwrap().read, 0);
        drop(db);
        let wheels_on_empty = mock.calls().iter().skip_while(|c| !c.contains("quiet")).take_while(|c| !c.contains("busy")).filter(|c| c.starts_with("wheel")).count();
        assert_eq!(wheels_on_empty, 0, "a no-results page is left without scrolling");
    }

    fn fallback_steps(f: &Fixture) -> Vec<String> {
        f.sink.0.lock().unwrap().iter().filter(|(e, _)| e == "scout:fallback").map(|(_, v)| v["step"].as_str().unwrap_or_default().to_string()).collect()
    }

    /// Fresh posts on every read of `url`, nothing anywhere else.
    fn fresh_only_on(url: &'static str) -> MockDriver {
        let n = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        search_mock(move |u| {
            if u == url {
                feed(3, 100 + n.fetch_add(1, Ordering::SeqCst) * 3)
            } else {
                json!({ "state": "ok", "me": "me", "url": u, "posts": [], "empty": true })
            }
        })
    }

    #[tokio::test]
    async fn dry_keywords_get_two_latest_rechecks_then_widen_then_fall_back_to_the_home_timeline() {
        let n = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let mock = search_mock(move |u| if u == X_HOME_URL { feed(3, 100 + n.fetch_add(1, Ordering::SeqCst) * 3) } else { search_feed(3, 0) });
        let b = browser(&mock).await;
        let f = fixture();
        let p = keyword_params(&["rust"], 200, Some(12));
        let sid = repo::create_session(&f.db.lock().unwrap(), &f.profile, &p).unwrap();
        let s = run_session(&env(&f, &b, Arc::new(UnconfiguredProvider)), &sid, &p).await;
        assert_eq!(s.reason, "queue_goal", "a dry keyword set never ends the session short of the target");
        assert!(s.queued >= 12);
        assert_eq!(fallback_steps(&f), vec!["widen_age", "switch_source"]);
        let latest = search::url("rust", search::Tab::Latest);
        let navs = navigations(&mock);
        let first_home = navs.iter().position(|u| u == X_HOME_URL).expect("falls back to For You");
        assert_eq!(navs[..first_home].iter().filter(|u| **u == latest).count(), 5, "Latest once and two re-checks, then two more after widening");
        let waits = f.sink.0.lock().unwrap().iter().filter(|(e, v)| e == "scout:waiting" && v.get("keywords_recheck").is_some()).count();
        assert_eq!(waits, 4);
        let db = f.db.lock().unwrap();
        let home: i64 = db.query_row("SELECT COUNT(*) FROM observed_posts WHERE feed_source = 'for_you'", [], |r| r.get(0)).unwrap();
        assert!(home >= 9, "posts read after the switch are labelled with the feed they came from");
    }

    #[tokio::test]
    async fn sessions_without_a_queue_target_still_finish_when_the_keywords_are_dry() {
        let mock = search_mock(|_| search_feed(3, 0));
        let b = browser(&mock).await;
        let f = fixture();
        let p = keyword_params(&["rust"], 200, None);
        let sid = repo::create_session(&f.db.lock().unwrap(), &f.profile, &p).unwrap();
        let s = run_session(&env(&f, &b, Arc::new(UnconfiguredProvider)), &sid, &p).await;
        assert_eq!((s.reason.as_str(), s.scored), ("keywords_checked", 3));
        assert!(fallback_steps(&f).is_empty());
    }

    #[tokio::test]
    async fn an_empty_for_you_falls_back_to_following_and_meets_the_target() {
        let mock = fresh_only_on(X_FOLLOWING_URL);
        let b = browser(&mock).await;
        let f = fixture();
        let p = params(500, Some(6));
        let sid = repo::create_session(&f.db.lock().unwrap(), &f.profile, &p).unwrap();
        let s = run_session(&env(&f, &b, Arc::new(UnconfiguredProvider)), &sid, &p).await;
        assert_eq!(s.reason, "queue_goal", "an empty For You never ends Scout with nothing queued");
        assert!(s.queued >= 6);
        assert_eq!(fallback_steps(&f), vec!["widen_age", "switch_source"]);
        assert!(navigations(&mock).iter().any(|u| u == X_FOLLOWING_URL));
        assert!(activity_titles(&f).iter().any(|(t, _)| t == "Scout ran dry and kept going"));
    }

    #[tokio::test]
    async fn a_feed_that_stays_empty_keeps_going_until_time_runs_out() {
        let mock = search_mock(|u| json!({ "state": "ok", "me": "me", "url": u, "posts": [], "empty": true }));
        let b = browser(&mock).await;
        let f = fixture();
        let p = SessionParams { max_duration_sec: 2, ..params(500, Some(5)) };
        let sid = repo::create_session(&f.db.lock().unwrap(), &f.profile, &p).unwrap();
        let s = run_session(&env(&f, &b, Arc::new(UnconfiguredProvider)), &sid, &p).await;
        assert_eq!(s.reason, "duration", "only the session clock or the user ends it");
        assert_eq!(&fallback_steps(&f)[..2], ["widen_age", "switch_source"]);
    }

    #[tokio::test]
    async fn an_empty_watchlist_profile_falls_back_and_then_keeps_going() {
        let mock = search_mock(|u| json!({ "state": "ok", "me": "me", "url": u, "posts": [], "empty": true }));
        let b = browser(&mock).await;
        let f = fixture();
        crate::storage::repo::set_setting(&f.db.lock().unwrap(), "scout_watchlist", r#"["naval"]"#).unwrap();
        let p = SessionParams { feed_source: "watchlist".into(), max_duration_sec: 600, ..params(500, Some(5)) };
        let sid = repo::create_session(&f.db.lock().unwrap(), &f.profile, &p).unwrap();
        let e = env(&f, &b, Arc::new(UnconfiguredProvider));
        let stopper = async {
            while !fallback_steps(&f).iter().any(|s| s == "keep_going") {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            f.stop.stop();
        };
        let (s, _) = tokio::time::timeout(Duration::from_secs(120), async { tokio::join!(run_session(&e, &sid, &p), stopper) }).await.expect("reaches keep_going");
        assert_eq!(s.reason, "stopped");
        assert_eq!(&fallback_steps(&f)[..3], ["widen_age", "switch_source", "keep_going"]);
    }

    #[tokio::test]
    async fn stop_ends_a_session_that_is_waiting_for_a_dry_feed() {
        let mock = search_mock(|u| json!({ "state": "ok", "me": "me", "url": u, "posts": [], "empty": true }));
        let b = browser(&mock).await;
        let f = fixture();
        let p = SessionParams { max_duration_sec: 600, ..params(500, Some(5)) };
        let sid = repo::create_session(&f.db.lock().unwrap(), &f.profile, &p).unwrap();
        let e = env(&f, &b, Arc::new(UnconfiguredProvider));
        let stopper = async {
            tokio::time::sleep(Duration::from_millis(200)).await;
            f.stop.stop();
        };
        let (s, _) = tokio::join!(run_session(&e, &sid, &p), stopper);
        assert_eq!(s.reason, "stopped");
    }

    fn aged_feed(n: usize, start: usize, hours: i64) -> Value {
        let t = crate::util::format_unix(crate::util::now_epoch_secs() - hours * 3600);
        let mut f = feed(n, start);
        for p in f["posts"].as_array_mut().unwrap() {
            p["time"] = json!(t);
        }
        f
    }

    #[tokio::test]
    async fn a_feed_of_8h_old_posts_widens_to_12h_and_queues_them() {
        let n = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let mock = MockDriver::new().with_eval_fn(move |js| {
            if js.contains("posts.push") {
                return aged_feed(5, n.fetch_add(1, Ordering::SeqCst) * 5, 8);
            }
            json!(null)
        });
        let b = browser(&mock).await;
        let f = fixture();
        let p = params(500, Some(5));
        let sid = repo::create_session(&f.db.lock().unwrap(), &f.profile, &p).unwrap();
        let s = run_session(&env(&f, &b, Arc::new(UnconfiguredProvider)), &sid, &p).await;
        assert_eq!(s.reason, "queue_goal");
        assert!(s.queued >= 5);
        assert!(s.filtered.stale >= WIDEN_AGE_AFTER_STALE, "6h window first: {} stale", s.filtered.stale);
    }

    #[tokio::test]
    async fn posts_dropped_as_stale_are_read_again_after_widening() {
        let mock = MockDriver::new().with_eval_fn(move |js| if js.contains("posts.push") { aged_feed(4, 0, 9) } else { json!(null) });
        let b = browser(&mock).await;
        let f = fixture();
        let p = params(500, Some(4));
        let sid = repo::create_session(&f.db.lock().unwrap(), &f.profile, &p).unwrap();
        let s = run_session(&env(&f, &b, Arc::new(UnconfiguredProvider)), &sid, &p).await;
        assert_eq!(s.reason, "queue_goal", "the same 9h-old posts queue once the window is 12h");
        assert_eq!((s.filtered.stale, s.queued), (4, 4));
        assert_eq!(fallback_steps(&f), vec!["widen_age"]);
    }

    const READ_REPLIES: &str = "data-testid=\"tweetText\"";

    /// `n` strong posts (worth a status-page read) and a reply page written by `repliers`.
    fn thread_mock(n: usize, repliers: &'static [&'static str]) -> MockDriver {
        MockDriver::new().with_eval_fn(move |js| {
            if js.contains("posts.push") {
                let mut f = feed(n, 0);
                for p in f["posts"].as_array_mut().unwrap() {
                    p["metrics_label"] = json!("14 replies, 10 reposts, 120 likes, 10 bookmarks, 6000 views");
                    p["text"] = json!("Shipped the new parser today");
                }
                return f;
            }
            if js.contains(READ_REPLIES) && !js.contains("posts.push") {
                return json!(repliers.iter().enumerate().map(|(i, h)| json!({ "id": format!("9{i}"), "handle": h, "text": "r", "promoted": false, "metrics": "" })).collect::<Vec<_>>());
            }
            json!(null)
        })
    }

    const POD: &[&str] = &["a", "b", "c", "a", "b", "c", "x", "y", "z", "a", "b"];
    const SPREAD: &[&str] = &["a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k"];

    async fn stored_outlier(mock: MockDriver, reply_reads: u32) -> (f64, Fixture, MockDriver) {
        let b = browser(&mock).await;
        let f = fixture();
        let p = params(1, None);
        let sid = repo::create_session(&f.db.lock().unwrap(), &f.profile, &p).unwrap();
        let s = run_session(&ScoutEnv { reply_reads, ..env(&f, &b, Arc::new(UnconfiguredProvider)) }, &sid, &p).await;
        assert_eq!(s.scored, 1);
        let score: f64 = f.db.lock().unwrap().query_row("SELECT outlier_score FROM scout_evaluations", [], |r| r.get(0)).unwrap();
        (score, f, mock)
    }

    fn status_reads(mock: &MockDriver) -> Vec<String> {
        navigations(mock).into_iter().filter(|u| u.contains("/status/")).collect()
    }

    #[tokio::test]
    async fn a_pod_thread_under_a_strong_candidate_costs_five_points() {
        let (spread, _, m1) = stored_outlier(thread_mock(1, SPREAD), 6).await;
        let (pod, _, m2) = stored_outlier(thread_mock(1, POD), 6).await;
        let (unread, _, m3) = stored_outlier(thread_mock(1, POD), 0).await;
        assert!(spread >= super::super::replies::REPLY_READ_MIN_OUTLIER && spread < 100.0, "candidate is strong but unclamped: {spread}");
        assert_eq!(((spread - pod) * 10.0).round() / 10.0, super::super::outlier::REPLY_CONCENTRATION_PENALTY);
        assert_eq!(unread, spread, "without a read there is no evidence and no delta");
        assert_eq!(status_reads(&m1), vec!["https://x.com/user0/status/1000".to_string()]);
        assert_eq!(status_reads(&m2).len(), 1);
        assert!(status_reads(&m3).is_empty(), "visible-window sessions never open status pages");
    }

    #[tokio::test]
    async fn weak_or_quiet_candidates_are_never_read() {
        let mock = MockDriver::new().with_eval_fn(|js| if js.contains("posts.push") { feed(5, 0) } else { json!(null) });
        let b = browser(&mock).await;
        let f = fixture();
        let p = params(5, None);
        let sid = repo::create_session(&f.db.lock().unwrap(), &f.profile, &p).unwrap();
        run_session(&env(&f, &b, Arc::new(UnconfiguredProvider)), &sid, &p).await;
        assert!(status_reads(&mock).is_empty(), "2-reply posts do not earn a status-page read");
    }

    #[tokio::test]
    async fn status_page_reads_are_capped_per_session() {
        let mock = thread_mock(10, POD);
        let b = browser(&mock).await;
        let f = fixture();
        let p = params(10, None);
        let sid = repo::create_session(&f.db.lock().unwrap(), &f.profile, &p).unwrap();
        let s = run_session(&env(&f, &b, Arc::new(UnconfiguredProvider)), &sid, &p).await;
        assert_eq!(s.scored, 10);
        assert_eq!(status_reads(&mock).len(), super::super::replies::REPLY_READS_PER_SESSION as usize);
    }

    #[tokio::test]
    async fn a_failed_reply_read_never_ends_or_warns_the_session() {
        let mock = thread_mock(3, POD).with_eval_failure(|js| js.contains(READ_REPLIES) && !js.contains("posts.push"));
        let b = browser(&mock).await;
        let f = fixture();
        let p = params(50, Some(3));
        let sid = repo::create_session(&f.db.lock().unwrap(), &f.profile, &p).unwrap();
        let s = run_session(&env(&f, &b, Arc::new(UnconfiguredProvider)), &sid, &p).await;
        assert_eq!((s.reason.as_str(), s.queued), ("queue_goal", 3));
        assert_eq!(status_reads(&mock).len(), 3);
        assert!(!f.sink.0.lock().unwrap().iter().any(|(e, _)| e == "scout:warning" || e == "scout:error"));
    }

    #[test]
    fn fallback_sources_always_include_both_home_timelines() {
        let w = vec!["naval".to_string()];
        assert_eq!(fallback_targets("for_you", &w), vec![X_HOME_URL.to_string(), X_FOLLOWING_URL.to_string()]);
        assert_eq!(fallback_targets("following", &w), vec![X_FOLLOWING_URL.to_string(), X_HOME_URL.to_string()]);
        assert_eq!(fallback_targets("watchlist", &w).last().unwrap(), "https://x.com/naval");
        assert!(fallback_targets("watchlist", &w).iter().any(|t| is_endless(t)));
    }

    #[tokio::test]
    async fn posts_scored_in_earlier_runs_do_not_use_up_a_keyword_session() {
        let f = fixture();
        let fy = MockDriver::new().with_eval_fn(|_| feed(8, 0));
        let b1 = browser(&fy).await;
        let p1 = params(8, None);
        let sid1 = repo::create_session(&f.db.lock().unwrap(), &f.profile, &p1).unwrap();
        assert_eq!(run_session(&env(&f, &b1, Arc::new(UnconfiguredProvider)), &sid1, &p1).await.scored, 8);

        let mock = search_mock(|_| {
            let mut page = search_feed(8, 0);
            let more = search_feed(5, 1000);
            page["posts"].as_array_mut().unwrap().extend(more["posts"].as_array().unwrap().iter().cloned());
            page
        });
        let b = browser(&mock).await;
        let p = keyword_params(&["rust"], 5, None);
        let sid = repo::create_session(&f.db.lock().unwrap(), &f.profile, &p).unwrap();
        let s = run_session(&env(&f, &b, Arc::new(UnconfiguredProvider)), &sid, &p).await;
        assert_eq!((s.reason.as_str(), s.scored, s.filtered.seen), ("post_cap", 5, 8));
    }

    #[tokio::test]
    async fn session_keywords_are_the_niche_in_the_scoring_prompt() {
        let mock = search_mock(|_| search_feed(2, 0));
        let b = browser(&mock).await;
        let f = fixture();
        let p = keyword_params(&["tauri v2"], 200, Some(2));
        let sid = repo::create_session(&f.db.lock().unwrap(), &f.profile, &p).unwrap();
        let provider = Arc::new(ScriptedProvider::new(vec![r#"{"scores":[{"id":"1000","score":90,"angle":"a","reasoning":"r"},{"id":"1001","score":90,"angle":"a","reasoning":"r"}]}"#]));
        let s = run_session(&env(&f, &b, provider.clone()), &sid, &p).await;
        assert_eq!(s.reason, "queue_goal");
        assert!(provider.requests.lock().unwrap()[0].system.contains("Niche topics: tauri v2."));
        let saved = crate::storage::repo::get_preferences(&f.db.lock().unwrap(), &f.profile).unwrap().unwrap_or_default();
        assert!(!saved.niche_topics.iter().any(|t| t == "tauri v2"), "session keywords never change saved niches");
    }

    #[test]
    fn feed_targets_cover_home_and_watchlist() {
        let w = vec!["naval".to_string(), "paulg".to_string()];
        assert_eq!(targets("for_you", &w), vec![X_HOME_URL.to_string()]);
        assert_eq!(targets("watchlist", &w), vec!["https://x.com/naval".to_string(), "https://x.com/paulg".to_string()]);
        assert_eq!(targets("both", &w).len(), 3);
    }

    #[test]
    fn following_is_its_own_feed_target() {
        let w = vec!["naval".to_string()];
        assert_eq!(targets("following", &w), vec![X_FOLLOWING_URL.to_string()]);
        assert_eq!(targets("all", &w), vec![X_HOME_URL.to_string(), X_FOLLOWING_URL.to_string(), "https://x.com/naval".to_string()]);
        assert_eq!(targets("both", &w), vec![X_HOME_URL.to_string(), "https://x.com/naval".to_string()]);
    }

    #[tokio::test]
    async fn following_session_selects_the_following_tab_and_labels_the_source() {
        let mock = MockDriver::new().with_eval_fn(|js| if js.contains("[role=\\\"tab\\\"]") || js.contains("role=\\\"tab") { json!({ "x": 120.0, "y": 48.0 }) } else { feed(12, 0) });
        let b = browser(&mock).await;
        let f = fixture();
        let p = SessionParams { feed_source: "following".into(), ..params(100, None) };
        let sid = repo::create_session(&f.db.lock().unwrap(), &f.profile, &p).unwrap();
        run_session(&env(&f, &b, Arc::new(UnconfiguredProvider)), &sid, &p).await;
        let calls = mock.calls();
        assert!(calls.iter().any(|c| *c == format!("navigate {X_FOLLOWING_URL}")));
        assert!(!calls.iter().any(|c| *c == format!("navigate {X_HOME_URL}")), "following-only sessions skip the For You target");
        assert!(calls.iter().any(|c| c == "click 120,48"), "the Following tab is clicked");
        let src: String = f.db.lock().unwrap().query_row("SELECT feed_source FROM observed_posts LIMIT 1", [], |r| r.get(0)).unwrap();
        assert_eq!(src, "following");
    }

    #[tokio::test]
    async fn missing_following_tab_does_not_abort_the_session() {
        let mock = MockDriver::new().with_eval_fn(|js| if js.contains("role=\\\"tab") { json!(null) } else { feed(12, 0) });
        let b = browser(&mock).await;
        let f = fixture();
        let p = SessionParams { feed_source: "following".into(), ..params(100, None) };
        let sid = repo::create_session(&f.db.lock().unwrap(), &f.profile, &p).unwrap();
        let s = run_session(&env(&f, &b, Arc::new(UnconfiguredProvider)), &sid, &p).await;
        assert!(!mock.calls().iter().any(|c| c.starts_with("click ")));
        assert_ne!(s.reason, "browser_error");
    }

    #[tokio::test]
    async fn watchlist_session_visits_each_profile_and_labels_the_source() {
        let mock = MockDriver::new().with_eval_fn(|_| feed(12, 0));
        let b = browser(&mock).await;
        let f = fixture();
        crate::storage::repo::set_setting(&f.db.lock().unwrap(), "scout_watchlist", r#"["naval","paulg"]"#).unwrap();
        let p = SessionParams { feed_source: "watchlist".into(), ..params(100, None) };
        let sid = repo::create_session(&f.db.lock().unwrap(), &f.profile, &p).unwrap();
        run_session(&env(&f, &b, Arc::new(UnconfiguredProvider)), &sid, &p).await;
        let calls = mock.calls();
        let nav = |u: &str| calls.iter().any(|c| *c == format!("navigate {u}"));
        assert!(nav("https://x.com/naval") && nav("https://x.com/paulg"));
        assert!(!nav("https://x.com/home"), "watchlist-only sessions skip the home feed");
        let src: String = f.db.lock().unwrap().query_row("SELECT feed_source FROM observed_posts LIMIT 1", [], |r| r.get(0)).unwrap();
        assert_eq!(src, "watchlist");
    }

    #[tokio::test]
    async fn thumbnails_reach_the_scoring_request_and_sensitive_posts_are_dropped() {
        let mock = MockDriver::new().with_eval_fn(|js| {
            if js.contains("createImageBitmap") {
                return json!("QUJD");
            }
            let mut f = feed(3, 0);
            f["posts"][0]["image_urls"] = json!(["https://pbs.twimg.com/media/a.jpg"]);
            f["posts"][1]["sensitive"] = json!(true);
            f["posts"][2]["quoted"] = json!("the quoted take");
            f
        });
        let b = browser(&mock).await;
        let f = fixture();
        let dir = tempfile::tempdir().unwrap();
        let p = params(100, None);
        let sid = repo::create_session(&f.db.lock().unwrap(), &f.profile, &p).unwrap();
        let provider = Arc::new(ScriptedProvider::new(vec![r#"{"scores":[]}"#]));
        let mut e = env(&f, &b, provider.clone());
        e.thumbs_dir = Some(dir.path().to_path_buf());
        let s = run_session(&e, &sid, &p).await;
        assert_eq!(s.filtered.sensitive, 1);
        let req = &provider.requests.lock().unwrap()[0];
        assert_eq!(req.images, vec!["QUJD".to_string()]);
        assert!(req.user.contains("the quoted take"));
        assert!(dir.path().join("1000.jpg").exists());
        let ctx: Option<String> = f.db.lock().unwrap().query_row("SELECT context_json FROM observed_posts WHERE platform_post_id = '1002'", [], |r| r.get(0)).unwrap();
        assert_eq!(ctx.as_deref(), Some("Quoted post: the quoted take"));
    }

    #[tokio::test]
    async fn challenge_and_finish_are_written_to_the_activity_log() {
        let mock = MockDriver::new().with_eval_fn(|_| json!({ "state": "challenge", "me": null, "posts": [] }));
        let b = browser(&mock).await;
        let f = fixture();
        let p = params(100, None);
        let sid = repo::create_session(&f.db.lock().unwrap(), &f.profile, &p).unwrap();
        run_session(&env(&f, &b, Arc::new(UnconfiguredProvider)), &sid, &p).await;
        let l = crate::activity::list(&f.db.lock().unwrap(), &f.profile, 10).unwrap();
        assert!(l.iter().any(|e| e.kind == "challenge") && l.iter().any(|e| e.kind == "scout" && e.ok == Some(false)));
        assert!(f.sink.0.lock().unwrap().iter().any(|(e, p)| e == "notify" && p["kind"] == "attention"));
    }

    #[tokio::test]
    async fn every_blocking_page_state_halts_scout_and_reports_the_halt() {
        for page in ["logged_out", "challenge", "suspended", "locked"] {
            let mock = MockDriver::new().with_eval_fn(move |_| json!({ "state": page, "me": null, "posts": [] }));
            let b = browser(&mock).await;
            let f = fixture();
            let p = params(100, None);
            let sid = repo::create_session(&f.db.lock().unwrap(), &f.profile, &p).unwrap();
            let s = run_session(&env(&f, &b, Arc::new(UnconfiguredProvider)), &sid, &p).await;
            assert_eq!(s.reason, page);
            let ev = f.sink.0.lock().unwrap();
            assert!(ev.iter().any(|(e, v)| e == "browser:halt" && v["state"] == page && v["source"] == "scout"), "{page}");
            assert!(ev.iter().any(|(e, v)| e == "notify" && v["kind"] == "attention"), "{page}");
        }
    }

    #[tokio::test]
    async fn a_closed_window_reports_a_crash_halt() {
        let mock = MockDriver::new();
        let b = BrowserService::new(Box::new(mock));
        let f = fixture();
        let p = params(100, None);
        let sid = repo::create_session(&f.db.lock().unwrap(), &f.profile, &p).unwrap();
        let s = run_session(&env(&f, &b, Arc::new(UnconfiguredProvider)), &sid, &p).await;
        assert_eq!(s.reason, "browser_error");
        assert!(f.sink.0.lock().unwrap().iter().any(|(e, v)| e == "browser:halt" && v["state"] == "crashed"));
    }

    fn reads_fail_first(n: u32) -> impl Fn(&str) -> bool + Send + Sync + 'static {
        let seen = Arc::new(std::sync::atomic::AtomicU32::new(0));
        move |js: &str| js.contains("const REPLYING") && seen.fetch_add(1, Ordering::SeqCst) < n
    }

    fn activity_titles(f: &Fixture) -> Vec<(String, Option<bool>)> {
        let db = f.db.lock().unwrap();
        crate::activity::list(&db, &f.profile, 50).unwrap().into_iter().map(|a| (a.title, a.ok)).collect()
    }

    #[tokio::test]
    async fn transient_read_errors_do_not_end_the_session() {
        let mock = MockDriver::new().with_eval_fn(|_| feed(12, 0)).with_eval_failure(reads_fail_first(3));
        let b = browser(&mock).await;
        let f = fixture();
        let p = params(8, None);
        let sid = repo::create_session(&f.db.lock().unwrap(), &f.profile, &p).unwrap();
        let s = run_session(&env(&f, &b, Arc::new(UnconfiguredProvider)), &sid, &p).await;
        assert_eq!((s.reason.as_str(), s.scanned), ("post_cap", 8));
        let ev = f.sink.0.lock().unwrap();
        assert_eq!(ev.iter().filter(|(e, _)| e == "scout:warning").count(), 3);
        assert!(!ev.iter().any(|(e, _)| e == "scout:error"));
        drop(ev);
        let titles = activity_titles(&f);
        assert_eq!(titles.iter().filter(|(t, _)| t.contains("hiccup")).count(), 1, "one log line per streak: {titles:?}");
        assert!(titles.iter().all(|(t, ok)| !t.contains("hiccup") || ok.is_none()), "a soft error is neither success nor failure");
        assert!(titles.iter().any(|(t, ok)| t == "Scout finished (post_cap)" && *ok == Some(true)));
    }

    #[tokio::test]
    async fn transient_scroll_errors_are_retried() {
        let n = std::sync::atomic::AtomicU32::new(0);
        let mock = MockDriver::new().with_eval_fn(move |_| feed(3, (n.fetch_add(1, Ordering::SeqCst) as usize) * 3));
        mock.fail_next_wheels(3);
        let b = browser(&mock).await;
        let f = fixture();
        let p = params(100, Some(9));
        let sid = repo::create_session(&f.db.lock().unwrap(), &f.profile, &p).unwrap();
        let s = run_session(&env(&f, &b, Arc::new(UnconfiguredProvider)), &sid, &p).await;
        assert_eq!(s.reason, "queue_goal");
        assert_eq!(f.sink.0.lock().unwrap().iter().filter(|(e, _)| e == "scout:warning").count(), 3);
    }

    struct Reopen {
        svc: Arc<BrowserService>,
        times: Arc<std::sync::atomic::AtomicU32>,
        /// When set, every relaunch returns this error instead of launching.
        fail: Option<&'static str>,
    }

    #[async_trait::async_trait]
    impl BrowserRelauncher for Reopen {
        async fn relaunch(&self) -> Result<(), String> {
            self.times.fetch_add(1, Ordering::SeqCst);
            if let Some(why) = self.fail {
                return Err(why.into());
            }
            let cfg = ChromeLaunchConfig { binary_path: "/x".into(), profile_dir: "/p".into(), start_url: X_HOME_URL.into(), width: 1, height: 1, invisible: false };
            self.svc.launch(cfg).await.map(|_| ()).map_err(|e| e.to_string())
        }
    }

    #[tokio::test]
    async fn a_crashed_window_is_reopened_and_the_session_continues() {
        let mock = MockDriver::new();
        let m = mock.clone();
        let reads = std::sync::atomic::AtomicU32::new(0);
        let mock = mock.with_eval_fn(move |js| {
            if js.contains("const REPLYING") && reads.fetch_add(1, Ordering::SeqCst) == 1 {
                m.crash();
            }
            feed(3, (reads.load(Ordering::SeqCst) as usize) * 3)
        });
        let svc = Arc::new(browser(&mock).await);
        let times = Arc::new(std::sync::atomic::AtomicU32::new(0));
        let reopen = Reopen { svc: svc.clone(), times: times.clone(), fail: None };
        let f = fixture();
        let p = params(100, Some(12));
        let sid = repo::create_session(&f.db.lock().unwrap(), &f.profile, &p).unwrap();
        let e = ScoutEnv { relaunch: Some(&reopen), ..env(&f, &svc, Arc::new(UnconfiguredProvider)) };
        let s = run_session(&e, &sid, &p).await;
        assert_eq!(s.reason, "queue_goal");
        assert_eq!(times.load(Ordering::SeqCst), 1);
        assert!(mock.calls().iter().filter(|c| c.starts_with("launch")).count() >= 2);
    }

    #[tokio::test]
    async fn repeated_cdp_disconnects_with_relaunch_never_burn_the_hard_budget() {
        // Flaky CDP: Chrome disappears more times than MAX_SOFT_ERRORS. With a relauncher those
        // must not consume the hard budget — only intentional close / hard failures do.
        let mock = MockDriver::new().with_eval_fn(|_| feed(12, 0));
        let svc = Arc::new(browser(&mock).await);
        let times = Arc::new(std::sync::atomic::AtomicU32::new(0));
        let reopen = Reopen { svc: svc.clone(), times: times.clone(), fail: None };
        let f = fixture();
        let p = params(100, None);
        let sid = repo::create_session(&f.db.lock().unwrap(), &f.profile, &p).unwrap();
        let e = ScoutEnv { relaunch: Some(&reopen), ..env(&f, &svc, Arc::new(UnconfiguredProvider)) };
        let mut strikes = Strikes::default();
        for _ in 0..MAX_SOFT_ERRORS + 4 {
            mock.crash();
            assert!(
                soft_fail(&e, &sid, &mut strikes, "read the page", "browser not connected", X_HOME_URL, false).await,
                "reconnectable disconnect must keep going"
            );
        }
        assert_eq!(strikes.hard, 0);
        assert_eq!(times.load(Ordering::SeqCst), MAX_SOFT_ERRORS + 4);
        assert!(
            soft_fail(&e, &sid, &mut strikes, "scroll the feed", "mock wheel failure", X_HOME_URL, false).await,
            "a hard error after a reconnect burst still gets its full retries"
        );
        assert_eq!(strikes.hard, 1);
    }

    #[tokio::test]
    async fn disconnect_without_relauncher_still_uses_the_hard_budget() {
        let mock = MockDriver::new();
        let m = mock.clone();
        let reads = std::sync::atomic::AtomicU32::new(0);
        let mock = mock.with_eval_fn(move |js| {
            if js.contains("const REPLYING") && reads.fetch_add(1, Ordering::SeqCst) >= 1 {
                m.crash();
            }
            feed(12, 0)
        });
        let b = browser(&mock).await;
        let f = fixture();
        let p = params(100, None);
        let sid = repo::create_session(&f.db.lock().unwrap(), &f.profile, &p).unwrap();
        // No relauncher: same wording as a CDP drop, but nothing to reopen → hard budget applies.
        let s = run_session(&env(&f, &b, Arc::new(UnconfiguredProvider)), &sid, &p).await;
        assert_eq!(s.reason, "browser_error");
        assert!(f.sink.0.lock().unwrap().iter().any(|(e, _)| e == "scout:error"));
    }

    #[tokio::test]
    async fn a_window_closed_on_purpose_ends_the_session_as_a_hard_failure() {
        let mock = MockDriver::new();
        let svc = Arc::new(BrowserService::new(Box::new(mock)));
        let times = Arc::new(std::sync::atomic::AtomicU32::new(0));
        let reopen = Reopen {
            svc: svc.clone(),
            times: times.clone(),
            fail: Some("the X window was closed on purpose"),
        };
        let f = fixture();
        let p = params(100, None);
        let sid = repo::create_session(&f.db.lock().unwrap(), &f.profile, &p).unwrap();
        let e = ScoutEnv { relaunch: Some(&reopen), ..env(&f, &svc, Arc::new(UnconfiguredProvider)) };
        let s = run_session(&e, &sid, &p).await;
        assert_eq!(s.reason, "browser_error");
        assert_eq!(times.load(Ordering::SeqCst), 1, "no retry loop once the window is known to be closed on purpose");
        assert!(f.sink.0.lock().unwrap().iter().any(|(e, _)| e == "scout:error"));
    }

    #[tokio::test]
    async fn persistent_errors_stop_only_after_all_retries() {
        let mock = MockDriver::new().with_eval_fn(|_| feed(12, 0)).with_eval_failure(|js| js.contains("const REPLYING"));
        let b = browser(&mock).await;
        let f = fixture();
        let p = params(100, None);
        let sid = repo::create_session(&f.db.lock().unwrap(), &f.profile, &p).unwrap();
        let s = run_session(&env(&f, &b, Arc::new(UnconfiguredProvider)), &sid, &p).await;
        assert_eq!(s.reason, "browser_error");
        let ev = f.sink.0.lock().unwrap();
        assert_eq!(ev.iter().filter(|(e, _)| e == "scout:warning").count() as u32, MAX_SOFT_ERRORS + 1);
        assert!(ev.iter().any(|(e, v)| e == "scout:error" && v["message"].as_str().unwrap().contains("retries")));
        drop(ev);
        assert!(activity_titles(&f).iter().any(|(t, ok)| t == "Scout finished (browser_error)" && *ok == Some(false)));
    }

    struct BlockingProvider {
        block_slot: TaskSlot,
        entered: Arc<tokio::sync::Notify>,
        scoring_response: Option<String>,
        draft_calls: Arc<std::sync::atomic::AtomicU32>,
    }

    #[async_trait::async_trait]
    impl CompletionProvider for BlockingProvider {
        fn is_configured(&self, _task: TaskSlot) -> bool {
            true
        }
        async fn complete(&self, req: CompletionRequest) -> Result<crate::completion::Completion, crate::completion::CompletionError> {
            if req.task == TaskSlot::ReplyDrafting {
                self.draft_calls.fetch_add(1, Ordering::SeqCst);
            }
            if req.task == self.block_slot {
                self.entered.notify_one();
                tokio::time::sleep(Duration::from_secs(30)).await;
                return Ok(crate::completion::Completion { text: "{}".into(), model: "slow".into() });
            }
            Ok(crate::completion::Completion {
                text: self.scoring_response.clone().unwrap_or_else(|| "{}".into()),
                model: "scripted".into(),
            })
        }
    }

    #[tokio::test]
    async fn stop_cancels_in_flight_scoring_immediately_without_scrolling() {
        let mock = MockDriver::new().with_eval_fn(|_| feed(3, 0));
        let b = browser(&mock).await;
        let f = fixture();
        let p = params(100, Some(20));
        let sid = repo::create_session(&f.db.lock().unwrap(), &f.profile, &p).unwrap();
        let entered = Arc::new(tokio::sync::Notify::new());
        let provider = Arc::new(BlockingProvider {
            block_slot: TaskSlot::PostScoring,
            entered: entered.clone(),
            scoring_response: None,
            draft_calls: Arc::default(),
        });
        let e = env(&f, &b, provider);
        let t = Instant::now();
        let run = run_session(&e, &sid, &p);
        let trigger = async {
            entered.notified().await;
            f.stop.stop();
        };
        let (s, _) = tokio::join!(run, trigger);
        assert!(t.elapsed() < Duration::from_secs(1), "Stop must interrupt in-flight scoring immediately");
        assert_eq!((s.reason.as_str(), s.scored, s.queued), ("stopped", 0, 0));
        assert!(!mock.calls().iter().any(|c| c.starts_with("wheel ")), "must not scroll after Stop");
        assert_eq!(f.sink.0.lock().unwrap().last().unwrap().0, "scout:finished");
    }

    #[tokio::test]
    async fn stop_cancels_in_flight_reply_drafting_immediately_without_scrolling() {
        let mock = MockDriver::new().with_eval_fn(|_| feed(3, 0));
        let b = browser(&mock).await;
        let f = fixture();
        let p = params(100, Some(20));
        let sid = repo::create_session(&f.db.lock().unwrap(), &f.profile, &p).unwrap();
        let entered = Arc::new(tokio::sync::Notify::new());
        let draft_calls = Arc::new(std::sync::atomic::AtomicU32::new(0));
        let provider = Arc::new(BlockingProvider {
            block_slot: TaskSlot::ReplyDrafting,
            entered: entered.clone(),
            scoring_response: Some(
                r#"{"scores":[{"id":"1000","score":92,"angle":"a","reasoning":"r"},{"id":"1001","score":91,"angle":"a","reasoning":"r"}]}"#
                    .into(),
            ),
            draft_calls: draft_calls.clone(),
        });
        let e = env(&f, &b, provider);
        let t = Instant::now();
        let run = run_session(&e, &sid, &p);
        let trigger = async {
            entered.notified().await;
            f.stop.stop();
        };
        let (s, _) = tokio::join!(run, trigger);
        assert!(t.elapsed() < Duration::from_secs(1), "Stop must interrupt in-flight drafting immediately");
        assert_eq!(s.reason, "stopped");
        assert_eq!(draft_calls.load(Ordering::SeqCst), 1, "must not start drafting remaining posts after Stop");
        assert!(!mock.calls().iter().any(|c| c.starts_with("wheel ")), "must not scroll after Stop during drafting");
        let ev = f.sink.0.lock().unwrap();
        assert!(!ev.iter().any(|(name, _)| name == "scout:progress"), "must not emit progress after Stop");
        assert_eq!(ev.last().unwrap().0, "scout:finished");
    }

    #[tokio::test]
    async fn stop_cancels_while_paused_without_resuming_or_scrolling() {
        let mock = MockDriver::new().with_eval_fn(|_| feed(5, 0));
        let b = browser(&mock).await;
        let f = fixture();
        f.pause.store(true, Ordering::SeqCst);
        let p = params(100, Some(20));
        let sid = repo::create_session(&f.db.lock().unwrap(), &f.profile, &p).unwrap();
        let mut e = env(&f, &b, Arc::new(UnconfiguredProvider));
        e.idle_poll_ms = 30_000;
        let t = Instant::now();
        let run = run_session(&e, &sid, &p);
        let trigger = async {
            tokio::time::sleep(Duration::from_millis(30)).await;
            f.stop.stop();
        };
        let (s, _) = tokio::join!(run, trigger);
        assert!(t.elapsed() < Duration::from_secs(1));
        assert_eq!((s.reason.as_str(), s.scanned), ("stopped", 0));
        assert!(!mock.calls().iter().any(|c| c.starts_with("wheel ")));
        let ev = f.sink.0.lock().unwrap();
        assert!(!ev.iter().any(|(name, _)| name == "scout:resumed"));
        assert_eq!(ev.last().unwrap().0, "scout:finished");
    }

    #[tokio::test]
    async fn stop_cancels_during_initial_settle_before_reading_feed() {
        let mock = MockDriver::new().with_eval_fn(|_| feed(5, 0));
        let b = browser(&mock).await;
        let f = fixture();
        let p = params(100, Some(20));
        let sid = repo::create_session(&f.db.lock().unwrap(), &f.profile, &p).unwrap();
        let mut e = env(&f, &b, Arc::new(UnconfiguredProvider));
        e.pause_ms = (20_000, 20_000);
        let t = Instant::now();
        let run = run_session(&e, &sid, &p);
        let trigger = async {
            tokio::time::sleep(Duration::from_millis(30)).await;
            f.stop.stop();
        };
        let (s, _) = tokio::join!(run, trigger);
        assert!(t.elapsed() < Duration::from_secs(1));
        assert_eq!((s.reason.as_str(), s.scanned), ("stopped", 0));
        assert!(!mock.calls().iter().any(|c| c.contains("posts.push") || c.starts_with("wheel ")));
    }

    #[tokio::test]
    async fn input_dispatch_mouse_event_timeouts_do_not_end_scout_session() {
        let reads = std::sync::atomic::AtomicU32::new(0);
        // Exceed both MAX_SOFT_ERRORS (8) and EXHAUSTED_AFTER_EMPTY_SCROLLS (14) to prove
        // focus-loss scroll timeouts never terminate Scout as browser_error or feed_exhausted.
        let timeouts = EXHAUSTED_AFTER_EMPTY_SCROLLS + 2;
        let mock = MockDriver::new().with_eval_fn(move |js| {
            if js.contains("posts.push") {
                let n = reads.fetch_add(1, Ordering::SeqCst);
                // While scrolling times out, the same 3 posts remain on screen; once scrolling
                // recovers after `timeouts` attempts, new posts scroll into view.
                let page = if n <= timeouts { 0 } else { (n - timeouts) as usize };
                return feed(3, page * 3);
            }
            json!(null)
        });
        mock.fail_next_wheels_with_timeout(timeouts);
        let b = browser(&mock).await;
        let f = fixture();
        let p = params(100, Some(9));
        let sid = repo::create_session(&f.db.lock().unwrap(), &f.profile, &p).unwrap();
        let s = run_session(&env(&f, &b, Arc::new(UnconfiguredProvider)), &sid, &p).await;
        assert_eq!(s.reason, "queue_goal", "repeated CDP Input.dispatchMouseEvent timeouts must not end Scout");
        let ev = f.sink.0.lock().unwrap();
        assert_eq!(ev.iter().filter(|(e, _)| e == "scout:warning").count() as u32, timeouts);
        assert!(!ev.iter().any(|(e, _)| e == "scout:error"));
        // Only the initial navigation happened; focus timeouts must not reload the feed to the top.
        assert_eq!(mock.calls().iter().filter(|c| c.starts_with("navigate ")).count(), 1);
    }

    #[test]
    fn focus_and_occlusion_errors_are_transient_but_real_failures_are_not() {
        for e in [
            "timed out: CDP Input.dispatchMouseEvent",
            "timed out: CDP Runtime.evaluate",
            "timed out: CDP Page.getFrameTree",
            "window.scrollBy fallback timed out",
            "cdp error -32000: Target window is not focused",
            "the window is occluded",
            "renderer is backgrounded and throttled",
        ] {
            assert!(is_transient_input_timeout(e), "{e}");
        }
        for e in ["mock evaluation failure", "mock wheel failure", "the browser window is not open", "browser not connected", "timed out: page load"] {
            assert!(!is_transient_input_timeout(e), "{e}");
        }
    }

    #[test]
    fn cdp_disconnect_wording_is_reconnectable() {
        for e in [
            "browser not connected",
            "the browser window is not open",
            "websocket connect failed: Connection reset by peer",
            "Disconnected",
            "broken pipe",
            "Target closed",
            "session closed",
            "connection closed",
            "Chrome exited immediately (exit 0). A leftover Social Growth Helper Chrome may still hold the managed profile — close that managed window (your personal Chrome is separate) and try again",
            "no page target found in Chrome",
            "NO PAGE TARGET found in Chrome",
            "timed out: Chrome's debugging endpoint",
            "TIMED OUT: CHROME'S DEBUGGING ENDPOINT",
            "Timed Out: Chrome's Debugging Endpoint",
            "timed out: Chrome did not appear after Launch Services open",
        ] {
            assert!(is_reconnectable_disconnect(e), "{e}");
            assert!(!is_transient_input_timeout(e), "disconnects are reconnectable, not focus timeouts: {e}");
            assert!(!is_transient_page_load(e), "launch/target flaps are not page-load timeouts: {e}");
            assert!(!is_transient_navigation(e), "launch/target flaps are not navigation failures: {e}");
        }
        for e in [
            "mock evaluation failure",
            "mock wheel failure",
            "timed out: page load",
            "cdp error -32000: Target window is not focused",
            "navigation failed: net::ERR_ABORTED",
            "timed out: CDP Input.dispatchMouseEvent",
        ] {
            assert!(!is_reconnectable_disconnect(e), "{e}");
        }
    }

    #[tokio::test]
    async fn repeated_chrome_exited_with_relaunch_never_burn_the_hard_budget() {
        // Profile-lock / early-exit flaps more times than MAX_SOFT_ERRORS. With a relauncher those
        // must not consume the hard budget — reopen and keep going.
        let mock = MockDriver::new().with_eval_fn(|_| feed(12, 0));
        let svc = Arc::new(browser(&mock).await);
        let times = Arc::new(std::sync::atomic::AtomicU32::new(0));
        let reopen = Reopen { svc: svc.clone(), times: times.clone(), fail: None };
        let f = fixture();
        let p = params(100, None);
        let sid = repo::create_session(&f.db.lock().unwrap(), &f.profile, &p).unwrap();
        let e = ScoutEnv { relaunch: Some(&reopen), ..env(&f, &svc, Arc::new(UnconfiguredProvider)) };
        let mut strikes = Strikes::default();
        let chrome_exited =
            "Chrome exited immediately (exit 0). A leftover Social Growth Helper Chrome may still hold the managed profile — close that managed window (your personal Chrome is separate) and try again";
        for _ in 0..MAX_SOFT_ERRORS + 4 {
            mock.crash();
            assert!(
                soft_fail(&e, &sid, &mut strikes, "open the next feed", chrome_exited, X_HOME_URL, false).await,
                "chrome-exited must keep going with a relauncher"
            );
        }
        assert_eq!(strikes.hard, 0);
        assert_eq!(times.load(Ordering::SeqCst), MAX_SOFT_ERRORS + 4);
        assert!(
            soft_fail(&e, &sid, &mut strikes, "scroll the feed", "mock wheel failure", X_HOME_URL, false).await,
            "a hard error after a chrome-exited burst still gets its full retries"
        );
        assert_eq!(strikes.hard, 1);
    }

    #[tokio::test]
    async fn repeated_no_page_target_with_relaunch_never_burn_the_hard_budget() {
        let mock = MockDriver::new().with_eval_fn(|_| feed(12, 0));
        let svc = Arc::new(browser(&mock).await);
        let times = Arc::new(std::sync::atomic::AtomicU32::new(0));
        let reopen = Reopen { svc: svc.clone(), times: times.clone(), fail: None };
        let f = fixture();
        let p = params(100, None);
        let sid = repo::create_session(&f.db.lock().unwrap(), &f.profile, &p).unwrap();
        let e = ScoutEnv { relaunch: Some(&reopen), ..env(&f, &svc, Arc::new(UnconfiguredProvider)) };
        let mut strikes = Strikes::default();
        for _ in 0..MAX_SOFT_ERRORS + 4 {
            mock.crash();
            assert!(
                soft_fail(&e, &sid, &mut strikes, "open the next feed", "no page target found in Chrome", X_HOME_URL, false)
                    .await,
                "no page target must keep going with a relauncher"
            );
        }
        assert_eq!(strikes.hard, 0);
        assert_eq!(times.load(Ordering::SeqCst), MAX_SOFT_ERRORS + 4);
    }

    #[tokio::test]
    async fn relaunch_err_chrome_exited_rides_out_instead_of_one_shot_stop() {
        // AppRelauncher → ensure_scout_browser_ready mapped ChromeExitedEarly to String; soft_fail must
        // not give_up on first relaunch Err when the wording is reconnectable.
        let mock = MockDriver::new().with_eval_fn(|_| feed(12, 0));
        let svc = Arc::new(browser(&mock).await);
        let times = Arc::new(std::sync::atomic::AtomicU32::new(0));
        let chrome_exited =
            "Chrome exited immediately (exit 0). A leftover Social Growth Helper Chrome may still hold the managed profile — close that managed window (your personal Chrome is separate) and try again";
        let reopen = Reopen { svc: svc.clone(), times: times.clone(), fail: Some(chrome_exited) };
        let f = fixture();
        let p = params(100, None);
        let sid = repo::create_session(&f.db.lock().unwrap(), &f.profile, &p).unwrap();
        let e = ScoutEnv { relaunch: Some(&reopen), ..env(&f, &svc, Arc::new(UnconfiguredProvider)) };
        let mut strikes = Strikes::default();
        for _ in 0..MAX_SOFT_ERRORS + 4 {
            mock.crash();
            assert!(
                soft_fail(&e, &sid, &mut strikes, "open the next feed", "browser not connected", X_HOME_URL, false).await,
                "reconnectable relaunch Err must ride out, not one-shot stop"
            );
        }
        assert_eq!(strikes.hard, 0);
        assert_eq!(times.load(Ordering::SeqCst), MAX_SOFT_ERRORS + 4);
        // Hard wording still gets a full hard budget (give_up fires before relaunch when hard is exhausted).
        for _ in 0..MAX_SOFT_ERRORS {
            assert!(
                soft_fail(&e, &sid, &mut strikes, "scroll the feed", "mock wheel failure", X_HOME_URL, false).await,
                "hard error under hard budget must continue"
            );
        }
        assert_eq!(strikes.hard, MAX_SOFT_ERRORS);
        assert!(
            !soft_fail(&e, &sid, &mut strikes, "scroll the feed", "mock wheel failure", X_HOME_URL, false).await,
            "hard budget exhaustion must still stop Scout"
        );
        assert!(f.sink.0.lock().unwrap().iter().any(|(ev, _)| ev == "scout:error"));
    }

    #[tokio::test]
    async fn chrome_exited_without_relauncher_still_uses_the_hard_budget() {
        let mock = MockDriver::new().with_eval_fn(|_| feed(12, 0));
        let b = browser(&mock).await;
        let f = fixture();
        let p = params(100, None);
        let sid = repo::create_session(&f.db.lock().unwrap(), &f.profile, &p).unwrap();
        // No relauncher: same Chrome-exited wording, but nothing to reopen → hard budget applies.
        let e = env(&f, &b, Arc::new(UnconfiguredProvider));
        let mut strikes = Strikes::default();
        let chrome_exited =
            "Chrome exited immediately (exit 0). A leftover Social Growth Helper Chrome may still hold the managed profile — close that managed window (your personal Chrome is separate) and try again";
        for _ in 0..MAX_SOFT_ERRORS {
            assert!(
                soft_fail(&e, &sid, &mut strikes, "open the next feed", chrome_exited, X_HOME_URL, false).await,
                "under hard budget must continue"
            );
        }
        assert_eq!(strikes.hard, MAX_SOFT_ERRORS);
        assert!(
            !soft_fail(&e, &sid, &mut strikes, "open the next feed", chrome_exited, X_HOME_URL, false).await,
            "without relauncher, chrome-exited must burn hard and stop"
        );
        assert!(f.sink.0.lock().unwrap().iter().any(|(ev, _)| ev == "scout:error"));
    }

    #[tokio::test]
    async fn repeated_debugging_endpoint_timeout_with_relaunch_never_burn_the_hard_budget() {
        // Hung Chrome that never exposes CDP flaps more times than MAX_SOFT_ERRORS. With a relauncher
        // those must not consume the hard budget — reopen and keep going.
        let mock = MockDriver::new().with_eval_fn(|_| feed(12, 0));
        let svc = Arc::new(browser(&mock).await);
        let times = Arc::new(std::sync::atomic::AtomicU32::new(0));
        let reopen = Reopen { svc: svc.clone(), times: times.clone(), fail: None };
        let f = fixture();
        let p = params(100, None);
        let sid = repo::create_session(&f.db.lock().unwrap(), &f.profile, &p).unwrap();
        let e = ScoutEnv { relaunch: Some(&reopen), ..env(&f, &svc, Arc::new(UnconfiguredProvider)) };
        let mut strikes = Strikes::default();
        let endpoint_timeout = "timed out: Chrome's debugging endpoint";
        for _ in 0..MAX_SOFT_ERRORS + 4 {
            mock.crash();
            assert!(
                soft_fail(&e, &sid, &mut strikes, "open the next feed", endpoint_timeout, X_HOME_URL, false).await,
                "debugging-endpoint timeout must keep going with a relauncher"
            );
        }
        assert_eq!(strikes.hard, 0);
        assert_eq!(times.load(Ordering::SeqCst), MAX_SOFT_ERRORS + 4);
        assert!(
            soft_fail(&e, &sid, &mut strikes, "scroll the feed", "mock wheel failure", X_HOME_URL, false).await,
            "a hard error after an endpoint-timeout burst still gets its full retries"
        );
        assert_eq!(strikes.hard, 1);
    }

    #[tokio::test]
    async fn relaunch_err_debugging_endpoint_timeout_rides_out_instead_of_one_shot_stop() {
        // AppRelauncher → ensure_scout_browser_ready mapped Timeout("Chrome's debugging endpoint") to String;
        // soft_fail must not give_up on first relaunch Err when the wording is reconnectable.
        let mock = MockDriver::new().with_eval_fn(|_| feed(12, 0));
        let svc = Arc::new(browser(&mock).await);
        let times = Arc::new(std::sync::atomic::AtomicU32::new(0));
        let endpoint_timeout = "timed out: Chrome's debugging endpoint";
        let reopen = Reopen { svc: svc.clone(), times: times.clone(), fail: Some(endpoint_timeout) };
        let f = fixture();
        let p = params(100, None);
        let sid = repo::create_session(&f.db.lock().unwrap(), &f.profile, &p).unwrap();
        let e = ScoutEnv { relaunch: Some(&reopen), ..env(&f, &svc, Arc::new(UnconfiguredProvider)) };
        let mut strikes = Strikes::default();
        for _ in 0..MAX_SOFT_ERRORS + 4 {
            mock.crash();
            assert!(
                soft_fail(&e, &sid, &mut strikes, "open the next feed", "browser not connected", X_HOME_URL, false).await,
                "reconnectable relaunch Err (endpoint timeout) must ride out, not one-shot stop"
            );
        }
        assert_eq!(strikes.hard, 0);
        assert_eq!(times.load(Ordering::SeqCst), MAX_SOFT_ERRORS + 4);
        // Hard wording still gets a full hard budget (give_up fires before relaunch when hard is exhausted).
        for _ in 0..MAX_SOFT_ERRORS {
            assert!(
                soft_fail(&e, &sid, &mut strikes, "scroll the feed", "mock wheel failure", X_HOME_URL, false).await,
                "hard error under hard budget must continue"
            );
        }
        assert_eq!(strikes.hard, MAX_SOFT_ERRORS);
        assert!(
            !soft_fail(&e, &sid, &mut strikes, "scroll the feed", "mock wheel failure", X_HOME_URL, false).await,
            "hard budget exhaustion must still stop Scout"
        );
        assert!(f.sink.0.lock().unwrap().iter().any(|(ev, _)| ev == "scout:error"));
    }

    #[tokio::test]
    async fn debugging_endpoint_timeout_without_relauncher_still_uses_the_hard_budget() {
        let mock = MockDriver::new().with_eval_fn(|_| feed(12, 0));
        let b = browser(&mock).await;
        let f = fixture();
        let p = params(100, None);
        let sid = repo::create_session(&f.db.lock().unwrap(), &f.profile, &p).unwrap();
        // No relauncher: same endpoint-timeout wording, but nothing to reopen → hard budget applies.
        let e = env(&f, &b, Arc::new(UnconfiguredProvider));
        let mut strikes = Strikes::default();
        let endpoint_timeout = "timed out: Chrome's debugging endpoint";
        for _ in 0..MAX_SOFT_ERRORS {
            assert!(
                soft_fail(&e, &sid, &mut strikes, "open the next feed", endpoint_timeout, X_HOME_URL, false).await,
                "under hard budget must continue"
            );
        }
        assert_eq!(strikes.hard, MAX_SOFT_ERRORS);
        assert!(
            !soft_fail(&e, &sid, &mut strikes, "open the next feed", endpoint_timeout, X_HOME_URL, false).await,
            "without relauncher, debugging-endpoint timeout must burn hard and stop"
        );
        assert!(f.sink.0.lock().unwrap().iter().any(|(ev, _)| ev == "scout:error"));
    }

    #[test]
    fn page_load_timeout_wording_is_transient_page_load() {
        for e in ["timed out: page load", "TIMED OUT: PAGE LOAD"] {
            assert!(is_transient_page_load(e), "{e}");
            assert!(!is_transient_input_timeout(e), "page load is not a focus/input timeout: {e}");
            assert!(!is_reconnectable_disconnect(e), "page load is not a CDP disconnect: {e}");
            assert!(!is_transient_navigation(e), "page load is not a navigation failure: {e}");
        }
        for e in [
            "timed out: CDP Input.dispatchMouseEvent",
            "timed out: CDP Runtime.evaluate",
            "browser not connected",
            "mock wheel failure",
            "mock evaluation failure",
            "navigation failed: net::ERR_ABORTED",
        ] {
            assert!(!is_transient_page_load(e), "{e}");
        }
    }

    #[tokio::test]
    async fn repeated_page_load_timeouts_never_burn_the_hard_budget() {
        // wait_until_loaded flaps more times than MAX_SOFT_ERRORS while Chrome stays up. Those must not
        // consume the hard budget — re-visit the feed and keep going.
        let mock = MockDriver::new().with_eval_fn(|_| feed(12, 0));
        let b = browser(&mock).await;
        let f = fixture();
        let p = params(100, None);
        let sid = repo::create_session(&f.db.lock().unwrap(), &f.profile, &p).unwrap();
        let e = env(&f, &b, Arc::new(UnconfiguredProvider));
        let mut strikes = Strikes::default();
        let navs_before = navigations(&mock).len();
        for _ in 0..MAX_SOFT_ERRORS + 4 {
            assert!(
                soft_fail(&e, &sid, &mut strikes, "open the next feed", "timed out: page load", X_HOME_URL, false).await,
                "page-load timeout must keep going"
            );
        }
        assert_eq!(strikes.hard, 0);
        assert!(
            navigations(&mock).len() >= navs_before + (MAX_SOFT_ERRORS + 4) as usize,
            "each page-load ride-out must re-visit the feed"
        );
        assert!(
            soft_fail(&e, &sid, &mut strikes, "scroll the feed", "mock wheel failure", X_HOME_URL, false).await,
            "a hard error after a page-load burst still gets its full retries"
        );
        assert_eq!(strikes.hard, 1);
    }

    #[test]
    fn navigation_failed_wording_is_transient_navigation() {
        for e in [
            "navigation failed: net::ERR_ABORTED",
            "navigation failed: net::ERR_FAILED",
            "NAVIGATION FAILED: net::ERR_NAME_NOT_RESOLVED",
        ] {
            assert!(is_transient_navigation(e), "{e}");
            assert!(!is_transient_input_timeout(e), "navigation failed is not a focus/input timeout: {e}");
            assert!(!is_reconnectable_disconnect(e), "navigation failed is not a CDP disconnect: {e}");
            assert!(!is_transient_page_load(e), "navigation failed is not a page-load timeout: {e}");
        }
        for e in [
            "timed out: page load",
            "timed out: CDP Input.dispatchMouseEvent",
            "browser not connected",
            "mock wheel failure",
            "mock evaluation failure",
        ] {
            assert!(!is_transient_navigation(e), "{e}");
        }
    }

    #[tokio::test]
    async fn repeated_navigation_failures_never_burn_the_hard_budget() {
        // Page.navigate errorText flaps more times than MAX_SOFT_ERRORS while Chrome stays up. Those must not
        // consume the hard budget — re-visit the feed and keep going.
        let mock = MockDriver::new().with_eval_fn(|_| feed(12, 0));
        let b = browser(&mock).await;
        let f = fixture();
        let p = params(100, None);
        let sid = repo::create_session(&f.db.lock().unwrap(), &f.profile, &p).unwrap();
        let e = env(&f, &b, Arc::new(UnconfiguredProvider));
        let mut strikes = Strikes::default();
        let navs_before = navigations(&mock).len();
        for _ in 0..MAX_SOFT_ERRORS + 4 {
            assert!(
                soft_fail(
                    &e,
                    &sid,
                    &mut strikes,
                    "open the next feed",
                    "navigation failed: net::ERR_ABORTED",
                    X_HOME_URL,
                    false
                )
                .await,
                "navigation failed must keep going"
            );
        }
        assert_eq!(strikes.hard, 0);
        assert!(
            navigations(&mock).len() >= navs_before + (MAX_SOFT_ERRORS + 4) as usize,
            "each navigation-failed ride-out must re-visit the feed"
        );
        assert!(
            soft_fail(&e, &sid, &mut strikes, "scroll the feed", "mock wheel failure", X_HOME_URL, false).await,
            "a hard error after a navigation-failed burst still gets its full retries"
        );
        assert_eq!(strikes.hard, 1);
    }

    #[test]
    fn isolated_world_empty_response_wording_is_transient() {
        for e in [
            "frame tree had no main frame",
            "FRAME TREE HAD NO MAIN FRAME",
            "no executionContextId from createIsolatedWorld",
            "NO EXECUTIONCONTEXTID FROM CREATEISOLATEDWORLD",
        ] {
            assert!(is_transient_isolated_world(e), "{e}");
            assert!(!is_transient_input_timeout(e), "empty world response is not a focus/input timeout: {e}");
            assert!(!is_reconnectable_disconnect(e), "empty world response is not a CDP disconnect: {e}");
            assert!(!is_transient_page_load(e), "empty world response is not a page-load timeout: {e}");
            assert!(!is_transient_navigation(e), "empty world response is not a navigation failure: {e}");
        }
        for e in [
            "timed out: CDP Page.createIsolatedWorld",
            "timed out: CDP Page.getFrameTree",
            "timed out: page load",
            "navigation failed: net::ERR_ABORTED",
            "browser not connected",
            "mock wheel failure",
            "mock evaluation failure",
        ] {
            assert!(!is_transient_isolated_world(e), "{e}");
        }
    }

    #[tokio::test]
    async fn repeated_isolated_world_empty_responses_never_burn_the_hard_budget() {
        // create_world empty frame/context flaps more times than MAX_SOFT_ERRORS while Chrome stays up.
        // Those must not consume the hard budget — re-visit the feed and keep going.
        let mock = MockDriver::new().with_eval_fn(|_| feed(12, 0));
        let b = browser(&mock).await;
        let f = fixture();
        let p = params(100, None);
        let sid = repo::create_session(&f.db.lock().unwrap(), &f.profile, &p).unwrap();
        let e = env(&f, &b, Arc::new(UnconfiguredProvider));
        let mut strikes = Strikes::default();
        let navs_before = navigations(&mock).len();
        for msg in [
            "frame tree had no main frame",
            "no executionContextId from createIsolatedWorld",
        ]
        .into_iter()
        .cycle()
        .take((MAX_SOFT_ERRORS + 4) as usize)
        {
            assert!(
                soft_fail(&e, &sid, &mut strikes, "read the page", msg, X_HOME_URL, false).await,
                "isolated-world empty response must keep going: {msg}"
            );
        }
        assert_eq!(strikes.hard, 0);
        assert!(
            navigations(&mock).len() >= navs_before + (MAX_SOFT_ERRORS + 4) as usize,
            "each isolated-world ride-out must re-visit the feed"
        );
        assert!(
            soft_fail(&e, &sid, &mut strikes, "scroll the feed", "mock wheel failure", X_HOME_URL, false).await,
            "a hard error after an isolated-world burst still gets its full retries"
        );
        assert_eq!(strikes.hard, 1);
    }

    #[tokio::test]
    async fn differently_worded_focus_errors_never_end_scout() {
        let reads = std::sync::atomic::AtomicU32::new(0);
        let failures = MAX_SOFT_ERRORS * 3;
        let mock = MockDriver::new().with_eval_fn(move |js| {
            if js.contains("posts.push") {
                let n = reads.fetch_add(1, Ordering::SeqCst);
                let page = if n <= failures { 0 } else { (n - failures) as usize };
                return feed(3, page * 3);
            }
            json!(null)
        });
        mock.fail_next_wheels_with_message(failures, "cdp error -32000: Target window is not focused");
        let b = browser(&mock).await;
        let f = fixture();
        let p = params(100, Some(9));
        let sid = repo::create_session(&f.db.lock().unwrap(), &f.profile, &p).unwrap();
        let s = run_session(&env(&f, &b, Arc::new(UnconfiguredProvider)), &sid, &p).await;
        assert_eq!(s.reason, "queue_goal", "focus loss on the X window must never end Scout");
        assert!(!f.sink.0.lock().unwrap().iter().any(|(e, _)| e == "scout:error"));
        let hiccups = activity_titles(&f).iter().filter(|(t, _)| t.contains("hiccup")).count();
        assert_eq!(hiccups, 1, "one activity line per streak, not one per retry");
    }

    #[tokio::test]
    async fn transient_errors_do_not_use_up_the_hard_error_budget() {
        let mock = MockDriver::new().with_eval_fn(|_| feed(12, 0));
        mock.fail_next_wheels_with_timeout(MAX_SOFT_ERRORS + 4);
        let b = browser(&mock).await;
        let f = fixture();
        let p = params(100, None);
        let sid = repo::create_session(&f.db.lock().unwrap(), &f.profile, &p).unwrap();
        let e = env(&f, &b, Arc::new(UnconfiguredProvider));
        let mut strikes = Strikes::default();
        for _ in 0..MAX_SOFT_ERRORS + 4 {
            assert!(soft_fail(&e, &sid, &mut strikes, "scroll the feed", "timed out: CDP Input.dispatchMouseEvent", X_HOME_URL, false).await);
        }
        assert_eq!(strikes.hard, 0);
        assert!(soft_fail(&e, &sid, &mut strikes, "scroll the feed", "mock wheel failure", X_HOME_URL, false).await, "a hard error after a focus burst still gets its full retries");
    }

    #[tokio::test]
    async fn user_activity_hold_never_ends_the_session() {
        use std::sync::atomic::AtomicUsize;
        let polls = Arc::new(AtomicUsize::new(0));
        let pc = polls.clone();
        let mock = MockDriver::new().with_eval_fn(move |js| {
            if js.contains("__sghActivity") && js.contains("return window[k].last") {
                let n = pc.fetch_add(1, Ordering::SeqCst);
                return json!(if n < 40 { 10 } else { 1_000_000 });
            }
            feed(10, 0)
        });
        let b = browser(&mock).await;
        let f = fixture();
        let p = params(5, None);
        let sid = repo::create_session(&f.db.lock().unwrap(), &f.profile, &p).unwrap();
        let s = run_session(&env(&f, &b, Arc::new(UnconfiguredProvider)), &sid, &p).await;
        assert_eq!(s.reason, "post_cap", "a long hold for user input resumes and finishes normally");
        assert!(!f.sink.0.lock().unwrap().iter().any(|(e, _)| e == "scout:error" || e == "browser:halt"));
    }

    #[tokio::test]
    async fn a_dry_for_you_stretch_starts_another_round_instead_of_ending() {
        use std::sync::atomic::AtomicUsize;
        let reads = Arc::new(AtomicUsize::new(0));
        let rc = reads.clone();
        let mock = MockDriver::new().with_eval_fn(move |js| {
            if js.contains("posts.push") {
                let n = rc.fetch_add(1, Ordering::SeqCst);
                return if n < 40 { feed(3, 0) } else { feed(3, 3 + (n - 40) * 3) };
            }
            json!(null)
        });
        let b = browser(&mock).await;
        let f = fixture();
        let p = params(500, Some(10));
        let sid = repo::create_session(&f.db.lock().unwrap(), &f.profile, &p).unwrap();
        let s = run_session(&env(&f, &b, Arc::new(UnconfiguredProvider)), &sid, &p).await;
        assert_eq!(s.reason, "queue_goal", "For You is reloaded and read again rather than declared exhausted");
        assert!(f.sink.0.lock().unwrap().iter().any(|(e, _)| e == "scout:waiting"));
    }

    #[tokio::test]
    async fn posts_seen_in_earlier_sessions_do_not_use_up_the_post_budget() {
        let n = std::sync::atomic::AtomicU32::new(0);
        let mock = MockDriver::new().with_eval_fn(move |js| {
            if js.contains("posts.push") {
                return feed(10, n.fetch_add(1, Ordering::SeqCst) as usize * 10);
            }
            json!(null)
        });
        let b = browser(&mock).await;
        let f = fixture();
        {
            let db = f.db.lock().unwrap();
            for i in 0..20 {
                let post = ScrapedPost { id: Some(format!("{}", 1000 + i)), handle: Some("x".into()), text: "old".into(), ..Default::default() };
                let obs = repo::upsert_observed(&db, &f.profile, &post, &Metrics::default(), 0.0, "for_you", None).unwrap();
                repo::insert_evaluation(&db, &obs, "old-session", 1, "heuristic", 10.0, "", "").unwrap();
            }
        }
        let p = params(10, None);
        let sid = repo::create_session(&f.db.lock().unwrap(), &f.profile, &p).unwrap();
        let s = run_session(&env(&f, &b, Arc::new(UnconfiguredProvider)), &sid, &p).await;
        assert_eq!(s.reason, "post_cap");
        assert_eq!((s.filtered.seen, s.scored), (20, 10), "20 already-evaluated posts are skipped and 10 fresh ones still scored");
    }

    struct NavOnly {
        answer: &'static str,
        calls: Arc<std::sync::atomic::AtomicU32>,
    }

    #[async_trait::async_trait]
    impl CompletionProvider for NavOnly {
        fn is_configured(&self, task: TaskSlot) -> bool {
            task == TaskSlot::BrowserNavigation
        }
        async fn complete(&self, req: CompletionRequest) -> Result<crate::completion::Completion, crate::completion::CompletionError> {
            assert_eq!(req.task, TaskSlot::BrowserNavigation);
            assert_eq!(req.images.len(), 1, "one screenshot");
            self.calls.fetch_add(1, Ordering::SeqCst);
            Ok(crate::completion::Completion { text: self.answer.into(), model: "nav".into() })
        }
    }

    #[tokio::test]
    async fn a_stalled_feed_asks_the_browser_model_and_closes_the_overlay() {
        use std::sync::atomic::AtomicUsize;
        let retried = Arc::new(AtomicUsize::new(0));
        let rc = retried.clone();
        let mock = MockDriver::new().with_eval_fn(move |js| {
            if js.contains("not now") {
                rc.fetch_add(1, Ordering::SeqCst);
                return json!(true);
            }
            if js.contains("posts.push") {
                return if rc.load(Ordering::SeqCst) == 0 { feed(3, 0) } else { feed(12, 0) };
            }
            json!(null)
        });
        let b = browser(&mock).await;
        let f = fixture();
        let p = params(500, Some(8));
        let sid = repo::create_session(&f.db.lock().unwrap(), &f.profile, &p).unwrap();
        let calls = Arc::new(std::sync::atomic::AtomicU32::new(0));
        let provider = Arc::new(NavOnly { answer: r#"{"action":"dismiss_overlay","reason":"a sheet covers the feed"}"#, calls: calls.clone() });
        let s = run_session(&env(&f, &b, provider), &sid, &p).await;
        assert_eq!(s.reason, "queue_goal");
        assert!(calls.load(Ordering::SeqCst) >= 1);
        assert!(mock.calls().iter().any(|c| c == "screenshot"));
    }

    #[tokio::test]
    async fn a_model_asking_for_anything_unlisted_is_ignored() {
        let mock = MockDriver::new().with_eval_fn(|_| feed(3, 0));
        let b = browser(&mock).await;
        let f = fixture();
        let p = params(100, None);
        let sid = repo::create_session(&f.db.lock().unwrap(), &f.profile, &p).unwrap();
        let calls = Arc::new(std::sync::atomic::AtomicU32::new(0));
        let provider = Arc::new(NavOnly { answer: r#"{"action":"click","x":10,"y":10}"#, calls: calls.clone() });
        let s = run_session(&env(&f, &b, provider), &sid, &p).await;
        assert_eq!(s.reason, "feed_exhausted");
        assert!(calls.load(Ordering::SeqCst) <= super::super::recover::MAX_MODEL_RECOVERIES);
        assert!(!mock.calls().iter().any(|c| c.starts_with("click ")), "the model can never make Scout click");
    }

    #[tokio::test]
    async fn input_dispatch_mouse_event_timeouts_still_stop_immediately_on_user_stop() {
        let mock = MockDriver::new().with_eval_fn(|_| feed(3, 0));
        mock.fail_next_wheels_with_timeout(100);
        let b = browser(&mock).await;
        let f = fixture();
        let p = params(100, Some(20));
        let sid = repo::create_session(&f.db.lock().unwrap(), &f.profile, &p).unwrap();
        let e = env(&f, &b, Arc::new(UnconfiguredProvider));
        let t = Instant::now();
        let run = run_session(&e, &sid, &p);
        let trigger = async {
            tokio::time::sleep(Duration::from_millis(25)).await;
            f.stop.stop();
        };
        let (s, _) = tokio::join!(run, trigger);
        assert!(t.elapsed() < Duration::from_secs(1));
        assert_eq!(s.reason, "stopped");
    }

    #[tokio::test]
    async fn input_dispatch_mouse_event_timeouts_stop_when_window_closed_on_purpose() {
        let mock = MockDriver::new();
        let m = mock.clone();
        let reads = std::sync::atomic::AtomicU32::new(0);
        let mock = mock.with_eval_fn(move |js| {
            if js.contains(".busy = true") && reads.load(Ordering::SeqCst) >= 1 {
                m.crash();
            } else if js.contains("posts.push") {
                reads.fetch_add(1, Ordering::SeqCst);
            }
            feed(3, 0)
        });
        mock.fail_next_wheels_with_timeout(5);
        let svc = Arc::new(browser(&mock).await);
        let times = Arc::new(std::sync::atomic::AtomicU32::new(0));
        let reopen = Reopen {
            svc: svc.clone(),
            times: times.clone(),
            fail: Some("the X window was closed on purpose"),
        };
        let f = fixture();
        let p = params(100, Some(20));
        let sid = repo::create_session(&f.db.lock().unwrap(), &f.profile, &p).unwrap();
        let e = ScoutEnv { relaunch: Some(&reopen), ..env(&f, &svc, Arc::new(UnconfiguredProvider)) };
        let s = run_session(&e, &sid, &p).await;
        assert_eq!(s.reason, "browser_error");
        assert_eq!(times.load(Ordering::SeqCst), 1);
    }
}
