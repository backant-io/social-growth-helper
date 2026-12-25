use super::empty::{EmptyReason, NextStep};
use super::hold::ActivityPause;
use super::repo::{self, SessionParams};
use super::session::{run_session, ScoutEnv, SessionSummary};
use crate::browser::mock::MockDriver;
use crate::browser::service::BrowserService;
use crate::browser::ChromeLaunchConfig;
use crate::completion::{Completion, CompletionError, CompletionProvider, CompletionRequest, TaskSlot, UnconfiguredProvider};
use crate::control::{CollectSink, KillSwitch, StopSignal};
use crate::drafts::repo::testutil::db;
use crate::llm::fallback::ModelProblem;
use crate::llm::LlmErrorKind;
use rusqlite::Connection;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

const LONG_POST: &str = "Local-first apps keep the data on the device. They start fast and they work on a train. But one question stays open for each team that builds one: how do you migrate the schema of a database that you cannot reach?";

fn post(i: usize) -> Value {
    json!({
        "id": format!("{}", 1000 + i), "handle": format!("user{i}"), "author": "U", "text": format!("post number {i}?"), "lang": "en",
        "time": crate::util::now_rfc3339(), "metrics_label": "2 replies, 3 reposts, 40 likes, 1 bookmark, 900 views"
    })
}

fn page(posts: Vec<Value>) -> Value {
    json!({ "state": "ok", "me": "me", "url": "https://x.com/home", "posts": posts })
}

struct Run {
    db: Mutex<Connection>,
    profile: String,
    summary: SessionSummary,
    mock: MockDriver,
}

async fn run(limit: f64, max_posts: i64, completion: Arc<dyn CompletionProvider>, eval: impl Fn(&str) -> Value + Send + Sync + 'static) -> Run {
    let mock = MockDriver::new().with_eval_fn(eval);
    let browser = BrowserService::new(Box::new(mock.clone()));
    let launch = ChromeLaunchConfig { binary_path: "/x".into(), profile_dir: "/p".into(), start_url: "https://x.com/home".into(), width: 1, height: 1, invisible: false };
    browser.launch(launch).await.unwrap();
    let (conn, profile) = db();
    let db = Mutex::new(conn);
    let (kill, sink, stop, pause) = (KillSwitch::default(), CollectSink::default(), StopSignal::new(), AtomicBool::new(false));
    let params = SessionParams { feed_source: "for_you".into(), max_duration_sec: 60, max_posts, stop_after_queued: None, threshold: limit, keywords: vec![] };
    let id = repo::create_session(&db.lock().unwrap(), &profile, &params).unwrap();
    let summary = {
        let scout = ScoutEnv {
            db: &db,
            browser: &browser,
            completion,
            kill: &kill,
            sink: &sink,
            profile_id: &profile,
            stop: &stop,
            pause: &pause,
            thumbs_dir: None,
            idle_poll_ms: 2,
            pause_ms: (0, 0),
            relaunch: None,
            reply_reads: 1,
            activity_pause: ActivityPause::ManualOnly,
        };
        run_session(&scout, &id, &params).await
    };
    Run { db, profile, summary, mock }
}

fn stored_why(r: &Run) -> Option<EmptyReason> {
    super::history::recent_sessions(&r.db.lock().unwrap(), &r.profile, 1).unwrap().remove(0).why
}

fn count(r: &Run, sql: &str) -> i64 {
    r.db.lock().unwrap().query_row(sql, [], |row| row.get(0)).unwrap()
}

struct FailingModel {
    asked: AtomicUsize,
}

#[async_trait::async_trait]
impl CompletionProvider for FailingModel {
    fn is_configured(&self, _task: TaskSlot) -> bool {
        true
    }
    fn problem(&self, _task: TaskSlot) -> Option<ModelProblem> {
        (self.asked.load(Ordering::SeqCst) > 0).then(|| ModelProblem::new("a", "Claude", LlmErrorKind::NotLoggedIn))
    }
    async fn complete(&self, _req: CompletionRequest) -> Result<Completion, CompletionError> {
        self.asked.fetch_add(1, Ordering::SeqCst);
        Err(CompletionError::Failed("not signed in".into()))
    }
}

#[tokio::test]
async fn a_model_without_a_key_is_asked_one_time_and_named_one_time() {
    let model = Arc::new(FailingModel { asked: AtomicUsize::new(0) });
    let r = run(100.0, 25, model.clone(), |js| if js.contains("posts.push") { page((0..25).map(post).collect()) } else { json!(null) }).await;
    assert_eq!((r.summary.scored, r.summary.queued, r.summary.heuristic_scored), (25, 0, 25));
    assert_eq!(model.asked.load(Ordering::SeqCst), 1, "three batches must not make three failed calls");
    let want = EmptyReason { message: "Scout could not use the AI: Claude needs a new sign-in or API key.".into(), next: NextStep::OpenModels };
    assert_eq!(r.summary.why.as_ref(), Some(&want));
    assert_eq!(stored_why(&r), Some(want));
    assert_eq!(count(&r, "SELECT COUNT(*) FROM activity_log WHERE title = 'Scout continues without AI'"), 1);
    assert_eq!(count(&r, "SELECT COUNT(*) FROM activity_log WHERE detail LIKE 'Scout could not use the AI%'"), 1);
}

#[tokio::test]
async fn failed_drafts_do_not_repeat_for_each_queued_post() {
    let model = Arc::new(FailingModel { asked: AtomicUsize::new(0) });
    let r = run(0.0, 8, model.clone(), |js| if js.contains("posts.push") { page((0..8).map(post).collect()) } else { json!(null) }).await;
    assert_eq!(r.summary.queued, 8, "the simple score keeps the session useful");
    assert_eq!(model.asked.load(Ordering::SeqCst), 1);
    assert_eq!(r.summary.why, None);
}

#[tokio::test]
async fn posts_whose_views_x_hides_are_counted_and_explained() {
    let r = run(0.0, 3, Arc::new(UnconfiguredProvider), |js| {
        if js.contains("posts.push") {
            page((0..3).map(|i| { let mut p = post(i); p["metrics_label"] = json!("1 like"); p }).collect())
        } else {
            json!({ "views": null })
        }
    })
    .await;
    assert_eq!((r.summary.scored, r.summary.filtered.no_views), (0, 3));
    assert_eq!(stored_why(&r).unwrap().message, "Scout skipped 3 of 3 posts because X did not show their view counts.");
}

#[tokio::test]
async fn a_status_page_without_a_space_after_the_number_gives_the_views() {
    let r = run(0.0, 2, Arc::new(UnconfiguredProvider), |js| {
        if js.contains("posts.push") {
            page((0..2).map(|i| { let mut p = post(i); p["metrics_label"] = json!("1 like"); p }).collect())
        } else if js.contains("statusViews") {
            json!({ "views": "45.6KViews" })
        } else {
            json!(null)
        }
    })
    .await;
    assert_eq!((r.summary.scored, r.summary.filtered.no_views), (2, 0));
}

fn aged(i: usize, hours: i64) -> Value {
    let mut p = post(i);
    p["time"] = json!(crate::util::format_unix(crate::util::now_epoch_secs() - hours * 3600));
    p
}

#[tokio::test]
async fn a_post_that_scout_reads_again_is_counted_one_time() {
    let old = run(0.0, 200, Arc::new(UnconfiguredProvider), |js| if js.contains("posts.push") { page((0..35).map(|i| aged(i, 20)).collect()) } else { json!(null) }).await;
    assert_eq!((old.summary.scanned, old.summary.filtered.stale), (35, 35));
    assert_eq!(old.summary.why.unwrap().message, "Scout skipped 35 of 35 posts because they are too old for a good reply.");

    let recent = run(0.0, 200, Arc::new(UnconfiguredProvider), |js| if js.contains("posts.push") { page((0..35).map(|i| aged(i, 9)).collect()) } else { json!(null) }).await;
    assert_eq!((recent.summary.scanned, recent.summary.scored, recent.summary.filtered.stale), (35, 35, 0), "9 h is not too old after the change to 12 h");
}

#[tokio::test]
async fn old_posts_that_x_does_not_show_again_stay_in_the_count() {
    let reads = AtomicUsize::new(0);
    let r = run(0.0, 200, Arc::new(UnconfiguredProvider), move |js| {
        if !js.contains("posts.push") {
            return json!(null);
        }
        page(if reads.fetch_add(1, Ordering::SeqCst) == 0 { (0..35).map(|i| aged(i, 20)).collect() } else { vec![] })
    })
    .await;
    assert_eq!((r.summary.scanned, r.summary.filtered.stale), (35, 35));
}

#[tokio::test]
async fn cards_without_an_id_do_not_make_an_impossible_number() {
    let r = run(0.0, 20, Arc::new(UnconfiguredProvider), |js| {
        if !js.contains("posts.push") {
            return json!(null);
        }
        let mut cards: Vec<Value> = (0..3).map(|i| aged(i, 20)).collect();
        cards.push(json!({ "text": "a card without a link" }));
        page(cards)
    })
    .await;
    assert_eq!(r.summary.filtered.total() as i64, r.summary.scanned);
    assert_eq!(r.summary.why.unwrap().message, "Scout skipped 3 of 3 posts because they are too old for a good reply.");
}

#[tokio::test]
async fn german_posts_are_scored_and_not_lost() {
    let r = run(0.0, 2, Arc::new(UnconfiguredProvider), |js| {
        if js.contains("posts.push") {
            page((0..2).map(|i| { let mut p = post(i); p["metrics_label"] = json!("12 Antworten, 3 Reposts, 1,2 Tsd. „Gefällt mir“-Angaben, 4 Lesezeichen"); p }).collect())
        } else if js.contains("statusViews") {
            json!({ "views": "45.678 Mal angezeigt" })
        } else {
            json!(null)
        }
    })
    .await;
    assert_eq!((r.summary.scored, r.summary.filtered.no_views), (2, 0));
    let queue = repo::queue(&r.db.lock().unwrap(), &r.profile, 0.0, crate::util::now_epoch_secs(), 10).unwrap();
    assert_eq!((queue[0].metrics.replies, queue[0].metrics.likes, queue[0].metrics.views), (12, 1_200, 45_678));
}

struct RecordingModel {
    drafts: Mutex<Vec<CompletionRequest>>,
}

#[async_trait::async_trait]
impl CompletionProvider for RecordingModel {
    fn is_configured(&self, _task: TaskSlot) -> bool {
        true
    }
    async fn complete(&self, req: CompletionRequest) -> Result<Completion, CompletionError> {
        let text = match req.task {
            TaskSlot::ReplyDrafting => {
                self.drafts.lock().unwrap().push(req);
                r#"{"variants":[{"tone":"a","text":"@user0 Ship the migration with the app and run it at start."}]}"#
            }
            _ => r#"{"scores":[{"id":"1000","score":90,"angle":"a","reasoning":"r"}]}"#,
        };
        Ok(Completion { text: text.into(), model: "m".into() })
    }
}

#[tokio::test]
async fn a_cut_off_post_is_read_in_full_before_the_draft() {
    let model = Arc::new(RecordingModel { drafts: Mutex::default() });
    let r = run(50.0, 1, model.clone(), |js| {
        if js.contains("posts.push") {
            let mut p = post(0);
            p["text"] = json!(LONG_POST.chars().take(80).collect::<String>());
            p["truncated"] = json!(true);
            page(vec![p])
        } else if js.contains("tweetText:") {
            json!({ "tweetText": LONG_POST })
        } else {
            json!(null)
        }
    })
    .await;
    assert!(r.mock.calls().iter().any(|c| c.contains("/user0/status/1000")));
    assert!(model.drafts.lock().unwrap()[0].user.contains("how do you migrate the schema"));
    let queue = repo::queue(&r.db.lock().unwrap(), &r.profile, 50.0, crate::util::now_epoch_secs(), 10).unwrap();
    assert_eq!(queue[0].post.text, LONG_POST);
    assert_eq!(queue[0].draft_text.as_deref(), Some("Ship the migration with the app and run it at start."));
}

#[test]
fn a_session_that_the_app_closed_is_explained() {
    let (conn, profile) = db();
    let params = SessionParams { feed_source: "for_you".into(), max_duration_sec: 60, max_posts: 9, stop_after_queued: None, threshold: 72.0, keywords: vec![] };
    repo::create_session(&conn, &profile, &params).unwrap();
    repo::close_orphans(&conn).unwrap();
    let why = super::history::recent_sessions(&conn, &profile, 1).unwrap().remove(0).why;
    assert_eq!(why, Some(EmptyReason::interrupted()));
}
