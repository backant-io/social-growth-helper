use super::*;
use crate::browser::service::BrowserService;
use crate::browser::{ChromeLaunchConfig, WindowBounds};
use crate::control::{KillSwitch, NullSink};
use crate::creator::drafts::{insert, NewDraft};
use crate::drafts::repo::testutil::{acknowledge, db};
use crate::publish::actions::Timing;
use crate::drafts::attempts::{self, TextKind};
use crate::completion::{CompletionProvider, ScriptedProvider};
use crate::publish::fake::{screenshot, SeesTheComposer};
use crate::publish::gate::approve_top_level;
use rusqlite::Connection;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

type Script = dyn Fn(&str, &[String]) -> Value + Send + Sync;

#[derive(Clone)]
struct PageDriver {
    calls: Arc<Mutex<Vec<String>>>,
    script: Arc<Script>,
}

impl PageDriver {
    fn new(script: impl Fn(&str, &[String]) -> Value + Send + Sync + 'static) -> Self {
        Self { calls: Arc::default(), script: Arc::new(script) }
    }
    fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }
    fn rec(&self, s: String) {
        self.calls.lock().unwrap().push(s);
    }
}

#[async_trait::async_trait]
impl BrowserDriver for PageDriver {
    async fn launch(&mut self, _: ChromeLaunchConfig) -> Result<(), BrowserError> {
        Ok(())
    }
    fn is_running(&self) -> bool {
        true
    }
    async fn navigate(&self, url: &str) -> Result<(), BrowserError> {
        self.rec(format!("navigate {url}"));
        Ok(())
    }
    async fn current_url(&self) -> Result<String, BrowserError> {
        Ok(String::new())
    }
    async fn eval_json(&self, expression: &str) -> Result<Value, BrowserError> {
        let calls = self.calls();
        Ok((self.script)(expression, &calls))
    }
    async fn screenshot_png(&self) -> Result<Vec<u8>, BrowserError> {
        Ok(screenshot())
    }
    async fn ax_tree(&self, _: Option<u32>) -> Result<Value, BrowserError> {
        Ok(Value::Null)
    }
    async fn click_point(&self, x: f64, y: f64) -> Result<(), BrowserError> {
        self.rec(format!("click {x},{y}"));
        Ok(())
    }
    async fn wheel_scroll(&self, _: f64, _: f64, _: f64) -> Result<(), BrowserError> {
        Ok(())
    }
    async fn insert_text(&self, text: &str) -> Result<(), BrowserError> {
        self.rec(format!("insert {text}"));
        Ok(())
    }
    async fn set_bounds(&self, _: WindowBounds) -> Result<(), BrowserError> {
        Ok(())
    }
    async fn get_bounds(&self) -> Result<WindowBounds, BrowserError> {
        Ok(WindowBounds { left: 0, top: 0, width: 0, height: 0 })
    }
    async fn set_file_input_files(&self, _: &str, paths: &[PathBuf]) -> Result<(), BrowserError> {
        self.rec(format!("files {}", paths.len()));
        Ok(())
    }
    async fn close_gracefully(&mut self) -> Result<(), BrowserError> {
        Ok(())
    }
}

fn fast() -> ComposeTiming {
    let ms = Duration::from_millis(5);
    ComposeTiming { poll: ms, composer_wait: Duration::from_millis(30), image_wait: Duration::from_millis(30), video_wait: Duration::from_millis(30) }
}

struct Harness {
    db: Mutex<Connection>,
    pid: String,
    draft: String,
}

fn harness(text: &str, media: &[PathBuf]) -> Harness {
    let (conn, pid) = db();
    acknowledge(&conn);
    let d = insert(&conn, &pid, &NewDraft { format_id: None, batch_id: None, topic_seed: "t", text, model_used: "m", status: "variant", similarity: None }).unwrap();
    if !media.is_empty() {
        crate::creator::drafts::set_media(&conn, &pid, &d.id, media).unwrap();
    }
    Harness { db: Mutex::new(conn), pid, draft: d.id }
}

fn approval(h: &Harness, text: &str) -> Approval {
    let conn = h.db.lock().unwrap();
    let media = drafts::get(&conn, &h.pid, &h.draft).unwrap().unwrap().media_paths;
    approve_top_level(&conn, &h.pid, &h.draft, text, &media, 280, false).unwrap()
}

async fn run(h: &Harness, d: &PageDriver, a: &Approval, kill: &KillSwitch) -> JobResult {
    run_with(h, d, a, kill, &SeesTheComposer).await
}

async fn run_with(h: &Harness, d: &PageDriver, a: &Approval, kill: &KillSwitch, model: &dyn CompletionProvider) -> JobResult {
    let browser = BrowserService::new(Box::new(d.clone()));
    let sink = NullSink;
    let env = PublishEnv {
        db: &h.db,
        browser: &browser,
        kill,
        sink: &sink,
        profile_id: &h.pid,
        timing: Timing::INSTANT,
        step_gap_ms: (0, 0),
        shots_dir: None,
        vision: Some(model),
        relaunch: None,
    };
    execute_top_level(&env, a, fast()).await
}

fn link(h: &Harness) -> Option<String> {
    drafts::get(&h.db.lock().unwrap(), &h.pid, &h.draft).unwrap().unwrap().published_url
}

fn status(h: &Harness) -> String {
    drafts::get(&h.db.lock().unwrap(), &h.pid, &h.draft).unwrap().unwrap().status
}

fn clicks(calls: &[String]) -> usize {
    calls.iter().filter(|c| c.starts_with("click")).count()
}

fn healthy() -> PageDriver {
    PageDriver::new(|expr, calls| {
        if expr.contains("toast_link") {
            let link = (clicks(calls) >= 1).then_some("/me/status/99");
            return serde_json::json!({ "path": "/home", "me": "me", "toast_link": link });
        }
        Value::Bool(true)
    })
}

#[tokio::test]
async fn a_post_goes_out_when_the_browser_model_sees_the_window() {
    let h = harness("Hello\nworld", &[]);
    let a = approval(&h, "Hello\nworld");
    let d = healthy();
    let kill = KillSwitch::new(false);
    let out = run(&h, &d, &a, &kill).await;
    assert!(out.ok, "{out:?}");
    assert_eq!((status(&h).as_str(), link(&h).as_deref()), ("published", Some("https://x.com/me/status/99")));
    let calls = d.calls();
    assert_eq!(calls[0], "navigate https://x.com/compose/post");
    assert!(calls.iter().any(|c| c == "insert Hello\nworld"));
    assert_eq!(clicks(&calls), 1, "one click on Post");
}

#[tokio::test]
async fn a_published_post_lands_in_the_ledger_and_tells_analytics_without_any_fetch() {
    let h = harness("Hello", &[]);
    let a = approval(&h, "Hello");
    let d = healthy();
    let browser = BrowserService::new(Box::new(d.clone()));
    let sink = crate::control::CollectSink::default();
    let kill = KillSwitch::new(false);
    let env = PublishEnv { db: &h.db, browser: &browser, kill: &kill, sink: &sink, profile_id: &h.pid, timing: Timing::INSTANT, step_gap_ms: (0, 0), shots_dir: None, vision: Some(&SeesTheComposer), relaunch: None };
    let out = execute_top_level(&env, &a, fast()).await;
    assert!(out.ok, "{out:?}");

    let ogc: i64 = h
        .db
        .lock()
        .unwrap()
        .query_row("SELECT COUNT(*) FROM action_events WHERE profile_id = ?1 AND action = 'ogc' AND source = 'publish' AND ok = 1", [&h.pid], |r| r.get(0))
        .unwrap();
    assert_eq!(ogc, 1);
    let events = sink.0.lock().unwrap();
    assert!(events.iter().any(|(name, _)| name == "analytics:updated"), "{events:?}");
}

#[tokio::test]
async fn pacing_gap_blocks_an_original_post_before_the_browser_is_touched() {
    let h = harness("Hello", &[]);
    let a = approval(&h, "Hello");
    {
        let conn = h.db.lock().unwrap();
        crate::publish::pacing::set(&conn, &crate::publish::pacing::PacingConfig { enabled: true, min_gap_sec: 600, ..Default::default() }).unwrap();
        conn.execute(
            "INSERT INTO action_events (id, profile_id, platform_post_id, action, source, ok, created_at) VALUES ('e', ?1, 'p', 'reply', 'publish', 1, ?2)",
            rusqlite::params![h.pid, crate::util::now_rfc3339()],
        )
        .unwrap();
    }
    let d = healthy();
    let out = run(&h, &d, &a, &KillSwitch::new(false)).await;
    assert!(!out.ok);
    assert!(out.message.unwrap().contains("600 seconds"));
    assert!(d.calls().is_empty(), "nothing was opened or typed");
    assert_eq!(status(&h), "failed", "safe to retry once the gap has passed");
    let n: i64 = h.db.lock().unwrap().query_row("SELECT COUNT(*) FROM publish_audit_log WHERE target_kind='ogc' AND success=0", [], |r| r.get(0)).unwrap();
    assert_eq!(n, 1);
}

#[tokio::test]
async fn media_is_attached_before_posting() {
    let dir = tempfile::tempdir().unwrap();
    let img = dir.path().join("a.png");
    std::fs::write(&img, [0u8; 8]).unwrap();
    let h = harness("Hi", &[img]);
    let a = approval(&h, "Hi");
    let d = healthy();
    let out = run(&h, &d, &a, &KillSwitch::new(false)).await;
    assert!(out.ok, "{out:?}");
    let calls = d.calls();
    let files = calls.iter().position(|c| c == "files 1").unwrap();
    let last_click = calls.iter().rposition(|c| c.starts_with("click")).unwrap();
    assert!(files < last_click);
    assert_eq!((status(&h).as_str(), link(&h).as_deref()), ("published", Some("https://x.com/me/status/99")));
    assert_eq!(clicks(&calls), 1);
}

#[tokio::test]
async fn a_window_that_does_not_open_shows_the_reason_of_the_model() {
    let h = harness("Hi", &[]);
    let a = approval(&h, "Hi");
    let d = healthy();
    let model = ScriptedProvider::new(vec![r#"{"action":"wait"}"#, r#"{"action":"give_up","reason":"X asks for a login"}"#]);
    let out = run_with(&h, &d, &a, &KillSwitch::new(false), &model).await;
    assert!(!out.ok && out.message.unwrap().contains("X asks for a login"));
    assert_eq!(clicks(&d.calls()), 0);
    assert_eq!(status(&h), "failed");
}

#[tokio::test]
async fn kill_switch_stops_before_posting() {
    let h = harness("Hi", &[]);
    let a = approval(&h, "Hi");
    let kill = KillSwitch::new(false);
    kill.engage();
    let d = healthy();
    let out = run(&h, &d, &a, &kill).await;
    assert!(!out.ok && out.message.unwrap().contains("kill switch"));
    assert_eq!(clicks(&d.calls()), 0);
}

#[tokio::test]
async fn a_post_without_a_link_message_gets_its_link_from_the_profile() {
    let h = harness("Hi", &[]);
    let a = approval(&h, "Hi");
    let d = PageDriver::new(|expr, calls| {
        if expr.contains("toast_link") {
            let on_profile = calls.iter().rev().find(|c| c.starts_with("navigate")).is_some_and(|c| c.ends_with("x.com/me"));
            let cards = if on_profile { vec![crate::publish::fake::own_card("99", "Hi", crate::util::now_epoch_secs())] } else { vec![] };
            serde_json::json!({ "path": if on_profile { "/me" } else { "/home" }, "me": "me", "cards": cards })
        } else {
            Value::Bool(true)
        }
    });
    let out = run(&h, &d, &a, &KillSwitch::new(false)).await;
    assert!(out.ok);
    assert_eq!(link(&h).as_deref(), Some("https://x.com/me/status/99"));
}

#[test]
fn each_outcome_updates_its_draft_and_writes_one_audit_row() {
    let (conn, pid) = db();
    acknowledge(&conn);
    let mk = |text: &str| insert(&conn, &pid, &NewDraft { format_id: None, batch_id: None, topic_seed: "t", text, model_used: "m", status: "variant", similarity: None }).unwrap().id;
    let ids = [mk("post 0"), mk("post 1")];
    let h = Harness { db: Mutex::new(conn), pid, draft: ids[0].clone() };
    let browser = BrowserService::new(Box::new(healthy()));
    let kill = KillSwitch::new(false);
    let sink = NullSink;
    let env = PublishEnv {
        db: &h.db,
        browser: &browser,
        kill: &kill,
        sink: &sink,
        profile_id: &h.pid,
        timing: Timing::INSTANT,
        step_gap_ms: (0, 0),
        shots_dir: None,
        vision: None,
        relaunch: None,
    };
    let submission = Submission { draft_id: ids[0].clone(), kind: TextKind::Post, target_handle: String::new(), target_post_id: String::new(), text: "post 0".into() };
    attempts::record_click(&h.db.lock().unwrap(), &h.pid, &submission, Some("me")).unwrap();
    assert!(record(&env, "ref-a", &ids[0], &Ok(())).ok);
    assert!(!record(&env, "ref-b", &ids[1], &Err(NotPosted::because("x"))).ok);
    let conn = h.db.lock().unwrap();
    let statuses: Vec<String> = ids.iter().map(|id| drafts::get(&conn, &h.pid, id).unwrap().unwrap().status).collect();
    assert_eq!(statuses, vec!["published", "failed"]);
    let refs: Vec<String> = conn
        .prepare("SELECT approval_ref FROM publish_audit_log WHERE target_kind='ogc' ORDER BY approval_ref").unwrap()
        .query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
    assert_eq!(refs, vec!["ref-a", "ref-b"]);
}
