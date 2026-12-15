use super::executor::{emit_ledger, now_unix, JobResult, PublishEnv};
use super::gate::Approval;
use super::pacing;
use super::repo as prepo;
use crate::browser::{BrowserDriver, BrowserError};
use crate::control::KillSwitch;
use crate::creator::drafts;
use serde_json::{json, Value};
use std::time::Duration;

pub const COMPOSE_URL: &str = "https://x.com/compose/post";
const COMPOSER: &str = "[data-testid=\"tweetTextarea_0\"]";
const FILE_INPUT: &str = "input[data-testid=\"fileInput\"]";
const ATTACHMENTS: &str = "[data-testid=\"attachments\"]";
const POST_BUTTON: &str = "[data-testid=\"tweetButton\"]";
const TOAST_LINK: &str = "[data-testid=\"toast\"] a[href*=\"/status/\"]";

#[derive(Clone, Copy)]
pub struct ComposeTiming {
    pub poll: Duration,
    pub composer_wait: Duration,
    pub image_wait: Duration,
    pub video_wait: Duration,
    pub confirm_wait: Duration,
}

impl Default for ComposeTiming {
    fn default() -> Self {
        Self {
            poll: Duration::from_millis(300),
            composer_wait: Duration::from_secs(12),
            image_wait: Duration::from_secs(30),
            video_wait: Duration::from_secs(180),
            confirm_wait: Duration::from_secs(15),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
enum ComposeOutcome {
    Published { url: Option<String> },
    Failed { message: String },
    Unconfirmed { message: String },
}

pub async fn execute_top_level(env: &PublishEnv<'_>, a: &Approval, t: ComposeTiming) -> JobResult {
    let Some((draft_id, text, media)) = a.top_level() else {
        return JobResult { ok: false, message: Some("This approval is not an original post.".into()), published_post_id: None };
    };
    let outcome = if env.kill.is_engaged() {
        ComposeOutcome::Failed { message: "Stopped by the kill switch before anything ran.".into() }
    } else if let Err(why) = {
        let db = env.db.lock().unwrap();
        pacing::check_original_post(&db, env.profile_id, now_unix()).unwrap_or(Ok(()))
    } {
        ComposeOutcome::Failed { message: why }
    } else {
        let d = env.browser.lock().await;
        let outcome = compose_and_post(&*d, env.kill, text, media, t).await.unwrap_or_else(|e| ComposeOutcome::Failed { message: e.to_string() });
        drop(d);
        outcome
    };
    record_top_level(env, a.ref_id(), draft_id, &outcome)
}

fn record_top_level(env: &PublishEnv<'_>, approval_ref: &str, draft_id: &str, outcome: &ComposeOutcome) -> JobResult {
    let db = env.db.lock().unwrap();
    let result = match outcome {
        ComposeOutcome::Published { url } => {
            let _ = drafts::mark_published(&db, env.profile_id, draft_id, url.as_deref());
            let _ = drafts::write_audit(&db, env.profile_id, draft_id, approval_ref, true, None, None);
            let published_post_id = url.as_deref().and_then(drafts::extract_status_id_from_url);
            let _ = prepo::record_event(&db, env.profile_id, published_post_id.as_deref().unwrap_or(draft_id), "ogc", "publish", true);
            JobResult { ok: true, message: None, published_post_id }
        }
        ComposeOutcome::Failed { message } => {
            let _ = drafts::mark_failed(&db, env.profile_id, draft_id, message, false);
            let _ = drafts::write_audit(&db, env.profile_id, draft_id, approval_ref, false, None, Some(message));
            JobResult { ok: false, message: Some(message.clone()), published_post_id: None }
        }
        ComposeOutcome::Unconfirmed { message } => {
            let _ = drafts::mark_failed(&db, env.profile_id, draft_id, message, true);
            let _ = drafts::write_audit(&db, env.profile_id, draft_id, approval_ref, false, None, Some(message));
            JobResult { ok: false, message: Some(message.clone()), published_post_id: None }
        }
    };
    drop(db);
    emit_ledger(env, "ogc");
    match outcome {
        ComposeOutcome::Published { .. } => {
            env.sink.emit("notify", json!({ "kind": "publish_done", "title": "Published", "body": "Your post is live on X." }));
        }
        ComposeOutcome::Failed { message } | ComposeOutcome::Unconfirmed { message } => {
            env.sink.emit("notify", json!({ "kind": "publish_failed", "title": "Publish stopped", "body": message }));
        }
    }
    result
}

fn q(selector: &str) -> String {
    serde_json::to_string(selector).unwrap()
}

async fn wait_for(d: &dyn BrowserDriver, js: &str, limit: Duration, poll: Duration) -> Result<bool, BrowserError> {
    let deadline = tokio::time::Instant::now() + limit;
    loop {
        if d.eval_json(js).await?.as_bool().unwrap_or(false) {
            return Ok(true);
        }
        if tokio::time::Instant::now() >= deadline {
            return Ok(false);
        }
        tokio::time::sleep(poll).await;
    }
}

async fn center(d: &dyn BrowserDriver, selector: &str) -> Result<Option<(f64, f64)>, BrowserError> {
    let js = format!(
        "(() => {{ const e = document.querySelector({}); if (!e) return null; e.scrollIntoView({{block: 'center'}}); \
         const r = e.getBoundingClientRect(); return {{x: r.left + r.width / 2, y: r.top + r.height / 2}}; }})()",
        q(selector)
    );
    let v = d.eval_json(&js).await?;
    Ok(match (v.get("x").and_then(Value::as_f64), v.get("y").and_then(Value::as_f64)) {
        (Some(x), Some(y)) => Some((x, y)),
        _ => None,
    })
}

fn squash(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn compose_failed(message: impl Into<String>) -> Result<ComposeOutcome, BrowserError> {
    Ok(ComposeOutcome::Failed { message: message.into() })
}

async fn compose_and_post(d: &dyn BrowserDriver, kill: &KillSwitch, text: &str, media: &[std::path::PathBuf], t: ComposeTiming) -> Result<ComposeOutcome, BrowserError> {
    if !d.is_running() {
        return compose_failed("The X window is not open. Open it from the sidebar and try again.");
    }
    d.navigate(COMPOSE_URL).await?;
    let present = format!("!!document.querySelector({})", q(COMPOSER));
    if !wait_for(d, &present, t.composer_wait, t.poll).await? {
        return compose_failed("The compose box did not appear. Check that you are logged in to X in the X window.");
    }
    let Some((x, y)) = center(d, COMPOSER).await? else {
        return compose_failed("The compose box could not be located.");
    };
    d.click_point(x, y).await?;
    d.insert_text(text).await?;

    let read_back = format!("(document.querySelector({}) || {{}}).innerText || ''", q(COMPOSER));
    let typed = d.eval_json(&read_back).await?;
    if squash(typed.as_str().unwrap_or("")) != squash(text) {
        return compose_failed("The text in the compose box did not match the approved text, so nothing was posted. Clear the compose box and try again.");
    }

    if !media.is_empty() {
        d.set_file_input_files(FILE_INPUT, media).await?;
        let video = media.iter().any(|p| p.extension().and_then(|e| e.to_str()).map(|e| matches!(e.to_lowercase().as_str(), "mp4" | "mov")).unwrap_or(false));
        let limit = if video { t.video_wait } else { t.image_wait };
        let attached = format!("!!document.querySelector({})", q(ATTACHMENTS));
        if !wait_for(d, &attached, limit, t.poll).await? {
            return compose_failed("The media did not finish attaching, so nothing was posted.");
        }
    }

    let enabled = format!("(() => {{ const b = document.querySelector({}); return !!b && b.getAttribute('aria-disabled') !== 'true' && !b.disabled; }})()", q(POST_BUTTON));
    if !wait_for(d, &enabled, Duration::from_secs(5), t.poll).await? {
        return compose_failed("The Post button is not available (the text may be too long for your X account, or media is still processing).");
    }
    if kill.is_engaged() {
        return compose_failed("Stopped by the kill switch before posting.");
    }
    let Some((bx, by)) = center(d, POST_BUTTON).await? else {
        return compose_failed("The Post button could not be located.");
    };

    d.click_point(bx, by).await?;

    let closed = format!("!document.querySelector({})", q(COMPOSER));
    if !wait_for(d, &closed, t.confirm_wait, t.poll).await.unwrap_or(false) {
        return Ok(ComposeOutcome::Unconfirmed {
            message: "Not confirmed yet".into(),
        });
    }
    let href = format!("(document.querySelector({}) || {{}}).href || null", q(TOAST_LINK));
    let url = d.eval_json(&href).await.ok().and_then(|v| v.as_str().map(str::to_string)).filter(|u| u.contains("/status/"));
    Ok(ComposeOutcome::Published { url })
}

#[cfg(test)]
#[path = "compose_tests.rs"]
mod tests;
