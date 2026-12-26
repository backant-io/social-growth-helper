use super::evidence::Lookout;
use super::executor::{emit_ledger, now_unix, JobResult, PublishEnv};
use super::gate::Approval;
use super::outcome::{self, Shown, NOT_CONFIRMED};
use super::pacing;
use super::posting::{Ledger, NotPosted, PostButton, PostResult};
use super::repo as prepo;
use crate::browser::{BrowserDriver, BrowserError};
use crate::control::KillSwitch;
use crate::creator::drafts;
use crate::drafts::attempts::Submission;
use crate::selectors::{rect_js, sel};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::time::Duration;

pub const COMPOSE_URL: &str = "https://x.com/compose/post";
const COMPOSER: &str = "[role=\"dialog\"] [data-testid=\"tweetTextarea_0\"]";
const FILE_INPUT: &str = "[role=\"dialog\"] input[data-testid=\"fileInput\"]";
const ATTACHMENTS: &str = "[role=\"dialog\"] [data-testid=\"attachments\"]";
const POST_BUTTON: &str = "[role=\"dialog\"] [data-testid=\"tweetButton\"]";

#[derive(Clone, Copy)]
pub struct ComposeTiming {
    pub poll: Duration,
    pub composer_wait: Duration,
    pub image_wait: Duration,
    pub video_wait: Duration,
}

impl Default for ComposeTiming {
    fn default() -> Self {
        Self {
            poll: Duration::from_millis(300),
            composer_wait: Duration::from_secs(12),
            image_wait: Duration::from_secs(30),
            video_wait: Duration::from_secs(180),
        }
    }
}

pub async fn execute_top_level(env: &PublishEnv<'_>, a: &Approval, t: ComposeTiming) -> JobResult {
    let (Some((draft_id, text, media)), Some(submission)) = (a.top_level(), Submission::of(a)) else {
        return JobResult { ok: false, message: Some("This approval is not an original post.".into()), published_post_id: None };
    };
    let ledger = Ledger { db: env.db, profile_id: env.profile_id, submission };
    let result = publish_once(env, &ledger, text, media, t).await;
    record(env, a.ref_id(), draft_id, &result)
}

async fn publish_once(env: &PublishEnv<'_>, ledger: &Ledger<'_>, text: &str, media: &[PathBuf], t: ComposeTiming) -> Result<PostResult, NotPosted> {
    if env.kill.is_engaged() {
        return Err(NotPosted::because("Stopped by the kill switch before anything ran."));
    }
    ledger.refuse_a_repeat()?;
    let post_to_answer = ledger.submission.answers_a_post().then_some(ledger.submission.target_post_id.as_str());
    if post_to_answer.is_none() {
        pacing::check_original_post(&env.db.lock().unwrap(), env.profile_id, now_unix())?.map_err(NotPosted::because)?;
    }
    let page = if post_to_answer.is_some() { ledger.submission.target_url() } else { COMPOSE_URL.to_string() };
    super::nav_heal::open_url(env.browser, &page, env.kill, env.relaunch)
        .await
        .map_err(NotPosted::because)?;
    let d = env.browser.lock().await;
    if !d.is_running() {
        return Err(NotPosted::because("The X window is not open. Open it from the sidebar and try again."));
    }
    let eyes = Lookout { d: &*d, kill: env.kill, t: env.timing };
    if let Some(post_id) = post_to_answer {
        open_reply_window(&*d, post_id, t).await?;
    }
    let button = write_post(&*d, env.kill, text, media, t).await?;
    let pressed = ledger.press(&*d, button, &eyes).await?;
    Ok(ledger.result(pressed, &eyes).await)
}

pub(super) fn record(env: &PublishEnv<'_>, approval_ref: &str, draft_id: &str, result: &Result<PostResult, NotPosted>) -> JobResult {
    let problem = match result {
        Ok(PostResult::Posted) => None,
        Ok(PostResult::Unconfirmed) => Some(NOT_CONFIRMED),
        Err(e) => Some(e.reason()),
    };
    let db = env.db.lock().unwrap();
    let shown = outcome::close_own_post(&db, env.profile_id, draft_id, problem);
    let job = match shown {
        Ok(Shown::Posted { post_id }) => JobResult { ok: true, message: None, published_post_id: post_id },
        Ok(Shown::NotConfirmed) => JobResult { ok: false, message: Some(NOT_CONFIRMED.into()), published_post_id: None },
        Ok(Shown::DidntPost(why)) => JobResult { ok: false, message: Some(why), published_post_id: None },
        Err(e) => JobResult { ok: false, message: Some(format!("The result could not be stored: {e}")), published_post_id: None },
    };
    if let Err(e) = drafts::write_audit(&db, env.profile_id, draft_id, approval_ref, job.ok, None, job.message.as_deref()) {
        log::error!("no audit row for post {draft_id}: {e}");
    }
    if job.ok {
        if let Err(e) = prepo::record_event(&db, env.profile_id, job.published_post_id.as_deref().unwrap_or(draft_id), "ogc", "publish", true) {
            log::error!("no event for post {draft_id}: {e}");
        }
    }
    drop(db);
    emit_ledger(env, "ogc");
    if job.ok {
        env.sink.emit("notify", json!({ "kind": "publish_done", "title": "Published", "body": "Your post is live on X." }));
    } else {
        env.sink.emit("notify", json!({ "kind": "publish_failed", "title": "Publish stopped", "body": job.message }));
    }
    job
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
    Ok(point(&d.eval_json(&js).await?))
}

fn squash(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

async fn open_reply_window(d: &dyn BrowserDriver, post_id: &str, t: ComposeTiming) -> Result<(), NotPosted> {
    let reply = rect_js(Some(post_id), &sel::REPLY, None);
    if !wait_for(d, &format!("!!({reply})"), t.composer_wait, t.poll).await? {
        return Err(NotPosted::because("X does not show the part before this one, so nothing was posted. Try again in a minute."));
    }
    let Some((x, y)) = point(&d.eval_json(&reply).await?) else {
        return Err(NotPosted::because("The Reply button of the part before this one could not be located."));
    };
    d.click_point(x, y).await?;
    Ok(())
}

fn point(v: &Value) -> Option<(f64, f64)> {
    v.get("x").and_then(Value::as_f64).zip(v.get("y").and_then(Value::as_f64))
}

async fn write_post(d: &dyn BrowserDriver, kill: &KillSwitch, text: &str, media: &[PathBuf], t: ComposeTiming) -> Result<PostButton, NotPosted> {
    let present = format!("!!document.querySelector({})", q(COMPOSER));
    if !wait_for(d, &present, t.composer_wait, t.poll).await? {
        return Err(NotPosted::because("The compose box did not appear. Check that you are logged in to X in the X window."));
    }
    let Some((x, y)) = center(d, COMPOSER).await? else {
        return Err(NotPosted::because("The compose box could not be located."));
    };
    d.click_point(x, y).await?;
    d.insert_text(text).await?;

    let read_back = format!("(document.querySelector({}) || {{}}).innerText || ''", q(COMPOSER));
    let typed = d.eval_json(&read_back).await?;
    if squash(typed.as_str().unwrap_or("")) != squash(text) {
        return Err(NotPosted::because("The text in the compose box did not match the approved text, so nothing was posted. Clear the compose box and try again."));
    }

    let mut button_wait = Duration::from_secs(5);
    if !media.is_empty() {
        d.set_file_input_files(FILE_INPUT, media).await?;
        let video = media.iter().any(|p| p.extension().and_then(|e| e.to_str()).map(|e| matches!(e.to_lowercase().as_str(), "mp4" | "mov")).unwrap_or(false));
        let limit = if video { t.video_wait } else { t.image_wait };
        let attached = format!("!!document.querySelector({})", q(ATTACHMENTS));
        if !wait_for(d, &attached, limit, t.poll).await? {
            return Err(NotPosted::because("The media did not finish attaching, so nothing was posted."));
        }
        button_wait = limit;
    }

    let enabled = format!("(() => {{ const b = document.querySelector({}); return !!b && b.getAttribute('aria-disabled') !== 'true' && !b.disabled; }})()", q(POST_BUTTON));
    if !wait_for(d, &enabled, button_wait, t.poll).await? {
        return Err(NotPosted::because("The Post button is not available (the text may be too long for your X account, or media is still processing)."));
    }
    let Some((bx, by)) = center(d, POST_BUTTON).await? else {
        return Err(NotPosted::because("The Post button could not be located."));
    };
    if kill.is_engaged() {
        return Err(NotPosted::because("Stopped by the kill switch before posting."));
    }
    Ok(PostButton { x: bx, y: by })
}

#[cfg(test)]
#[path = "compose_tests.rs"]
mod tests;
