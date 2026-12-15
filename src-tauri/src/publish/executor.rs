//! Runs an approved bundle or single action in the visible X window, one step at a time.
//! Requires an [`Approval`]; there is no other way in. The driver lock is held for the whole job so a
//! scout tick or another publish cannot interleave with it (BRW-10).

use super::actions::{Outcome, Page, Timing};
use super::attempts::Submission;
use super::compose;
use super::evidence::Lookout;
use super::gate::Approval;
use super::outcome::{self, Shown, NOT_CONFIRMED};
use super::pacing;
use super::posting::{Ledger, NotPosted, PostResult};
use super::repo as prepo;
use crate::browser::health::{report_halt, BrowserState};
use crate::browser::service::BrowserService;
use crate::control::{EventSink, KillSwitch};
use crate::drafts::repo as drepo;
use crate::error::AppResult;
use rusqlite::Connection;
use serde::Serialize;
use serde_json::json;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub struct PublishEnv<'a> {
    pub db: &'a Mutex<Connection>,
    pub browser: &'a BrowserService,
    pub kill: &'a KillSwitch,
    pub sink: &'a dyn EventSink,
    pub profile_id: &'a str,
    pub timing: Timing,
    /// Pause between steps in milliseconds (humanlike spacing). Tests use zero.
    pub step_gap_ms: (u64, u64),
    /// Directory for before/after screenshots; `None` disables them.
    pub shots_dir: Option<PathBuf>,
    /// Routed model for the vision fallback; `None` keeps the selector-only behaviour.
    pub vision: Option<&'a dyn crate::completion::CompletionProvider>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct JobResult {
    pub ok: bool,
    pub message: Option<String>,
    pub published_post_id: Option<String>,
}

pub(super) fn now_unix() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

fn gap(range: (u64, u64)) -> u64 {
    if range.1 <= range.0 {
        return range.0;
    }
    let n = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.subsec_nanos() as u64).unwrap_or(0);
    range.0 + n % (range.1 - range.0 + 1)
}

fn emit_update(env: &PublishEnv, draft_id: &str, status: &str) {
    env.sink.emit("publish:update", json!({ "draft_id": draft_id, "status": status }));
}

/// Tells the Analytics page the local ledger changed, so likes, replies and posts show without any fetch.
pub(super) fn emit_ledger(env: &PublishEnv, what: &str) {
    env.sink.emit("analytics:updated", json!({ "source": what }));
}

async fn screenshot(env: &PublishEnv<'_>, d: &dyn crate::browser::BrowserDriver, tag: &str, ref_id: &str) -> Option<String> {
    let dir = env.shots_dir.as_ref()?;
    let png = d.screenshot_png().await.ok()?;
    std::fs::create_dir_all(dir).ok()?;
    let path = dir.join(format!("{ref_id}-{tag}.png"));
    std::fs::write(&path, png).ok()?;
    Some(path.display().to_string())
}

fn close(env: &PublishEnv, a: &Approval, problem: Option<&str>) -> JobResult {
    let Some(did) = a.draft_id() else {
        return JobResult { ok: problem.is_none(), message: problem.map(str::to_string), published_post_id: None };
    };
    let shown = outcome::close_engagement(&env.db.lock().unwrap(), did, problem);
    match shown {
        Ok(Shown::Posted { post_id }) => {
            emit_update(env, did, "published");
            env.sink.emit("notify", json!({ "kind": "publish_done", "title": "Published", "body": "Your actions on the post finished." }));
            JobResult { ok: true, message: None, published_post_id: post_id }
        }
        Ok(Shown::NotConfirmed) => stopped(env, did, NOT_CONFIRMED),
        Ok(Shown::DidntPost(why)) => stopped(env, did, &why),
        Err(e) => {
            log::error!("the result of draft {did} was not stored: {e}");
            stopped(env, did, &format!("The result could not be stored: {e}"))
        }
    }
}

fn stopped(env: &PublishEnv, draft_id: &str, message: &str) -> JobResult {
    emit_update(env, draft_id, "failed");
    env.sink.emit("notify", json!({ "kind": "publish_failed", "title": "Publish stopped", "body": message }));
    JobResult { ok: false, message: Some(message.to_string()), published_post_id: None }
}

fn fail(env: &PublishEnv, a: &Approval, msg: &str) -> JobResult {
    let result = close(env, a, Some(msg));
    if let Some(did) = a.draft_id() {
        let audit = prepo::write_audit(&env.db.lock().unwrap(), env.profile_id, a.kind(), Some(did), a.ref_id(), &[], None, None, result.ok, result.message.as_deref());
        if let Err(e) = audit {
            log::error!("no audit row for draft {did}: {e}");
        }
    }
    result
}

pub fn not_started(env: &PublishEnv, a: &Approval, why: &str) -> JobResult {
    match a.top_level() {
        Some((draft_id, _, _)) => compose::record(env, a.ref_id(), draft_id, &Err(NotPosted::because(why))),
        None => fail(env, a, why),
    }
}

/// Executes everything the approval covers. Never returns an error: failures are recorded on the draft.
pub async fn execute(env: &PublishEnv<'_>, a: &Approval) -> JobResult {
    if env.kill.is_engaged() {
        return fail(env, a, "Stopped by the kill switch before anything ran.");
    }
    if let Some(did) = a.draft_id() {
        let db = env.db.lock().unwrap();
        let _ = drepo::set_status(&db, did, "publishing", None);
        drop(db);
        emit_update(env, did, "publishing");
    }

    let d = env.browser.lock().await;
    if !d.is_running() {
        drop(d);
        report_halt(env.sink, BrowserState::Crashed, "publish");
        return fail(env, a, "The X window is not open. Open it from the sidebar and try again.");
    }
    let ledger = Submission::of(a).map(|submission| Ledger { db: env.db, profile_id: env.profile_id, submission });
    let mut earlier = None;
    if let Some(ledger) = &ledger {
        earlier = match ledger.settle_earlier(&Lookout { d: &*d, kill: env.kill, t: env.timing }).await {
            Ok(Some(PostResult::Unconfirmed)) => {
                drop(d);
                return fail(env, a, NOT_CONFIRMED);
            }
            Ok(found) => found,
            Err(e) => {
                drop(d);
                return fail(env, a, e.reason());
            }
        };
    }
    let url = drepo::post_url(a.handle(), a.platform_post_id());
    if let Err(e) = d.navigate(&url).await {
        drop(d);
        return fail(env, a, &format!("Could not open the post: {e}"));
    }
    if env.timing.settle_ms > 0 {
        env.kill.sleep(Duration::from_millis(env.timing.settle_ms * 3), &std::sync::atomic::AtomicBool::new(false)).await;
    }

    let page = Page { d: &*d, post_id: a.platform_post_id(), handle: a.handle(), t: env.timing, kill: env.kill, vision: env.vision, vision_hits: Default::default() };

    let mut probe = None;
    for _ in 0..env.timing.polls {
        if let Ok(p) = page.probe().await {
            if p.found || p.page != "ok" {
                probe = Some(p);
                break;
            }
        }
        if env.timing.poll_ms > 0 {
            tokio::time::sleep(Duration::from_millis(env.timing.poll_ms)).await;
        }
    }
    match probe {
        None => {
            drop(d);
            return fail(env, a, "The post could not be found on its page. It may have been deleted.");
        }
        Some(p) => {
            if let Some(halt) = BrowserState::from_page_state(&p.page) {
                drop(d);
                report_halt(env.sink, halt, "publish");
                return fail(env, a, &format!("{} Then retry.", halt.message()));
            }
        }
    }

    let before = screenshot(env, &*d, "before", a.ref_id()).await;
    let mut executed: Vec<String> = vec![];
    let mut problem: Option<String> = None;
    let bundle = a.bundle();

    for (i, kind) in bundle.iter().copied().enumerate() {
        if env.kill.is_engaged() {
            problem = Some("Stopped by the kill switch. Finished steps are kept; retry to continue.".into());
            break;
        }
        if let Some(did) = a.draft_id() {
            let db = env.db.lock().unwrap();
            if matches!(drepo::step_status(&db, did, kind).ok().flatten().as_deref(), Some("done") | Some("skipped")) {
                continue;
            }
        }
        let earlier_text = if kind.is_text() { earlier.take() } else { None };
        let allowed = if earlier_text.is_some() {
            Ok(())
        } else {
            let db = env.db.lock().unwrap();
            pacing::check(&db, env.profile_id, kind, now_unix()).unwrap_or(Ok(()))
        };
        if let Err(why) = allowed {
            if let Some(did) = a.draft_id() {
                let db = env.db.lock().unwrap();
                let _ = drepo::upsert_step(&db, did, kind, "failed", Some(&why));
            }
            problem = Some(why);
            break;
        }

        let (status, detail, ok): (&str, Option<String>, bool) = match (&ledger, kind.is_text()) {
            (Some(ledger), true) => {
                let sent = match earlier_text {
                    Some(result) => Ok(result),
                    None => page.perform_text(kind, a.text(), ledger).await,
                };
                match sent {
                    Ok(PostResult::Posted { .. }) => ("done", None, true),
                    Ok(PostResult::Unconfirmed) => ("uncertain", Some(NOT_CONFIRMED.to_string()), false),
                    Err(e) => ("failed", Some(e.reason().to_string()), false),
                }
            }
            _ => match page.perform_toggle(kind, a.undo()).await {
                Outcome::Done { detail } => ("done", detail, true),
                Outcome::AlreadyDone => ("skipped", Some("already in that state".into()), true),
                Outcome::Failed(m) => ("failed", Some(m), false),
            },
        };
        {
            let db = env.db.lock().unwrap();
            if let Some(did) = a.draft_id() {
                let _ = drepo::upsert_step(&db, did, kind, status, detail.as_deref());
            }
            if status != "skipped" {
                let _ = prepo::record_event(&db, env.profile_id, a.platform_post_id(), &prepo::event_name(kind, a.undo()), a.source(), ok);
            }
        }
        if status != "skipped" {
            emit_ledger(env, "action");
        }
        if let Some(did) = a.draft_id() {
            emit_update(env, did, "publishing");
        }
        if ok {
            executed.push(prepo::event_name(kind, a.undo()));
        } else {
            let detail = detail.unwrap_or_default();
            problem = Some(if status == "uncertain" { detail } else { format!("{} failed: {}", kind.as_str(), detail) });
            break;
        }
        if i + 1 < bundle.len() {
            let ms = gap(env.step_gap_ms);
            if ms > 0 && !env.kill.sleep(Duration::from_millis(ms), &std::sync::atomic::AtomicBool::new(false)).await {
                problem = Some("Stopped by the kill switch. Finished steps are kept; retry to continue.".into());
                break;
            }
        }
    }

    let after = screenshot(env, &*d, "after", a.ref_id()).await;
    let looked = page.vision_used();
    drop(d);

    let result = close(env, a, problem.as_deref());
    let db = env.db.lock().unwrap();
    if looked > 0 {
        crate::activity::record(&db, env.profile_id, "action", "Vision fallback located a control", Some("A selector no longer matched, so the model found the control on a screenshot. Check for X layout changes."), Some(result.ok), None);
    }
    let audit = prepo::write_audit(&db, env.profile_id, a.kind(), a.draft_id(), a.ref_id(), &executed, before.as_deref(), after.as_deref(), result.ok, result.message.as_deref());
    drop(db);
    if let Err(e) = audit {
        log::error!("no audit row for approval {}: {e}", a.ref_id());
    }
    emit_ledger(env, "publish");
    result
}

/// Refreshes a post's live state (like, bookmark, repost, follow) from the page. Opens the post first when
/// the window is elsewhere. Read-only. `None` when the window is closed or the post is not found.
pub async fn probe_state(browser: &BrowserService, handle: &str, post_id: &str, kill: &KillSwitch) -> AppResult<Option<super::actions::Probe>> {
    let d = browser.lock().await;
    if !d.is_running() {
        return Ok(None);
    }
    if !d.current_url().await.unwrap_or_default().contains(post_id) {
        let _ = d.navigate(&drepo::post_url(handle, post_id)).await;
        tokio::time::sleep(Duration::from_millis(2500)).await;
    }
    let page = Page { d: &*d, post_id, handle, t: Timing::LIVE, kill, vision: None, vision_hits: Default::default() };
    Ok(page.probe().await.ok().filter(|p| p.found))
}
