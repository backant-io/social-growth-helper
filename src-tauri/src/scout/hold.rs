use super::session::ScoutEnv;
use crate::selectors;
use serde_json::json;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

const USER_IDLE_MS: u64 = 5_000;
const USER_IDLE_EVAL_MS: u64 = 2_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActivityPause {
    PageInput,
    ManualOnly,
}

async fn user_idle_ms(env: &ScoutEnv<'_>) -> u64 {
    let d = env.browser.lock().await;
    if !d.is_running() {
        return u64::MAX;
    }
    match tokio::time::timeout(Duration::from_millis(USER_IDLE_EVAL_MS), d.eval_json(&selectors::user_idle_js())).await {
        Ok(Ok(v)) => v.as_u64().unwrap_or(u64::MAX),
        _ => u64::MAX,
    }
}

pub(crate) async fn wait_until_clear(env: &ScoutEnv<'_>, session_id: &str, paused_total: &mut Duration) {
    let began = Instant::now();
    let mut announced = false;
    loop {
        if env.should_stop() {
            break;
        }
        let manual = env.pause.load(Ordering::SeqCst);
        if !manual {
            match env.activity_pause {
                ActivityPause::ManualOnly => break,
                ActivityPause::PageInput => match env.cancellable(user_idle_ms(env)).await {
                    None => break,
                    Some(ms) if ms >= USER_IDLE_MS => break,
                    Some(_) => {}
                },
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
