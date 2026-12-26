use super::actions::Timing;
use super::compose::{execute_top_level, ComposeTiming};
use super::executor::{execute, JobResult, PublishEnv};
use super::fake::{own_card, FakeX, HANDLE};
use super::gate::{approve_bundle, approve_top_level};
use crate::browser::mock::MockDriver;
use crate::browser::service::BrowserService;
use crate::browser::{BrowserDriver, BrowserError, ChromeLaunchConfig, WindowBounds};
use crate::control::{KillSwitch, NullSink};
use crate::creator::drafts as ogc;
use crate::drafts::repo::{self, testutil::*};
use rusqlite::Connection;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Fault {
    None,
    ClickAnswerLost,
    Pause,
    ChromeCloses,
    Refused,
}

#[derive(Clone)]
pub(super) struct Faulty {
    pub x: FakeX,
    pub fault: Arc<Mutex<Fault>>,
    pub dead: Arc<AtomicBool>,
    pub kill: Arc<KillSwitch>,
}

#[async_trait::async_trait]
impl BrowserDriver for Faulty {
    async fn launch(&mut self, c: ChromeLaunchConfig) -> Result<(), BrowserError> {
        self.x.launch(c).await
    }
    fn is_running(&self) -> bool {
        !self.dead.load(SeqCst)
    }
    async fn navigate(&self, url: &str) -> Result<(), BrowserError> {
        self.x.navigate(url).await
    }
    async fn current_url(&self) -> Result<String, BrowserError> {
        self.x.current_url().await
    }
    async fn eval_json(&self, js: &str) -> Result<Value, BrowserError> {
        if self.dead.load(SeqCst) {
            return Err(BrowserError::Disconnected);
        }
        self.x.eval_json(js).await
    }
    async fn screenshot_png(&self) -> Result<Vec<u8>, BrowserError> {
        self.x.screenshot_png().await
    }
    async fn ax_tree(&self, d: Option<u32>) -> Result<Value, BrowserError> {
        self.x.ax_tree(d).await
    }
    async fn click_point(&self, x: f64, y: f64) -> Result<(), BrowserError> {
        let fault = *self.fault.lock().unwrap();
        if x != 17.0 {
            return self.x.click_point(x, y).await;
        }
        if fault == Fault::Refused {
            let mut s = self.x.0.lock().unwrap();
            s.composer_text.clear();
            s.toast = Some("Something went wrong, but don’t fret — let’s give it another shot.".into());
            return Ok(());
        }
        self.x.click_point(x, y).await?;
        match fault {
            Fault::ClickAnswerLost => return Err(BrowserError::Timeout("CDP Input.dispatchMouseEvent".into())),
            Fault::Pause => self.kill.engage(),
            Fault::ChromeCloses => self.dead.store(true, SeqCst),
            _ => {}
        }
        Ok(())
    }
    async fn wheel_scroll(&self, x: f64, y: f64, d: f64) -> Result<(), BrowserError> {
        self.x.wheel_scroll(x, y, d).await
    }
    async fn insert_text(&self, t: &str) -> Result<(), BrowserError> {
        self.x.insert_text(t).await
    }
    async fn set_bounds(&self, b: WindowBounds) -> Result<(), BrowserError> {
        self.x.set_bounds(b).await
    }
    async fn get_bounds(&self) -> Result<WindowBounds, BrowserError> {
        self.x.get_bounds().await
    }
    async fn close_gracefully(&mut self) -> Result<(), BrowserError> {
        Ok(())
    }
}

pub(super) struct Rig {
    pub db: Mutex<Connection>,
    pub pid: String,
    pub draft: String,
    pub page: Faulty,
    pub browser: BrowserService,
    pub agent: crate::publish::fake::FakeReplyAgent,
}

impl Rig {
    pub fn new(action: &str, fault: Fault) -> Self {
        let (conn, pid) = db();
        acknowledge(&conn);
        let o = post(&conn, &pid, "111", HANDLE, "a post");
        let draft = repo::create(&conn, &pid, &o, None).unwrap();
        repo::save_edit(&conn, &draft, "my words").unwrap();
        repo::set_actions(&conn, &draft, &[action.to_string()]).unwrap();
        let page = Faulty {
            x: FakeX::new().with(|s| s.reply_lag = true),
            fault: Arc::new(Mutex::new(fault)),
            dead: Arc::default(),
            kill: Arc::new(KillSwitch::new(false)),
        };
        let browser = BrowserService::new(Box::new(page.clone()));
        let agent = crate::publish::fake::FakeReplyAgent(page.x.clone());
        Rig { db: Mutex::new(conn), pid, draft, page, browser, agent }
    }
    pub async fn click_publish(&self) -> JobResult {
        let approval = approve_bundle(&self.db.lock().unwrap(), &self.pid, &self.draft, "my words", self.page.kill.is_engaged());
        match approval {
            Ok(a) => self.run(&a).await,
            Err(e) => JobResult { ok: false, message: Some(e.to_string()), published_post_id: None },
        }
    }
    pub async fn run(&self, a: &super::gate::Approval) -> JobResult {
        let env = PublishEnv { db: &self.db, browser: &self.browser, kill: &self.page.kill, sink: &NullSink, profile_id: &self.pid, timing: Timing::INSTANT, step_gap_ms: (0, 0), shots_dir: None, vision: Some(&self.agent), relaunch: None };
        execute(&env, a).await
    }
    pub fn all_good_again(&self) {
        *self.page.fault.lock().unwrap() = Fault::None;
        self.page.dead.store(false, SeqCst);
        self.page.kill.release();
    }
    pub fn on_x(&self) -> usize {
        self.page.x.0.lock().unwrap().published.len()
    }
    pub fn shown(&self) -> (String, String) {
        let v = repo::get_view(&self.db.lock().unwrap(), &self.draft).unwrap();
        (v.status, v.error_message.unwrap_or_default())
    }
    pub fn shows_didnt_post(&self) -> bool {
        self.shown().0 == "failed"
    }
}

#[tokio::test]
async fn didnt_post_is_true_when_chrome_fails_during_the_click() {
    let r = Rig::new("reply", Fault::ClickAnswerLost);
    r.click_publish().await;
    assert_eq!(r.on_x(), 1);
    assert!(!r.shows_didnt_post(), "the reply is on X, but the app shows Didn't post: {:?}", r.shown());
}

#[tokio::test]
async fn didnt_post_is_true_when_the_owner_pauses_after_the_click() {
    let r = Rig::new("reply", Fault::Pause);
    r.click_publish().await;
    assert_eq!(r.on_x(), 1);
    assert!(!r.shows_didnt_post(), "the reply is on X, but the app shows Didn't post: {:?}", r.shown());
}

#[tokio::test]
async fn a_quote_goes_out_once_after_pause_and_try_again() {
    let r = Rig::new("quote", Fault::Pause);
    r.click_publish().await;
    let shown = r.shown();
    r.all_good_again();
    r.click_publish().await;
    assert_eq!(r.on_x(), 1, "the quote is on X {} times; the first result was shown as {shown:?}", r.on_x());
}

#[tokio::test]
async fn a_quote_goes_out_once_after_chrome_closes_and_post_again() {
    let r = Rig::new("quote", Fault::ChromeCloses);
    r.click_publish().await;
    let shown = r.shown();
    r.all_good_again();
    r.click_publish().await;
    assert_eq!(r.on_x(), 1, "the quote is on X {} times; the first result was shown as {shown:?}", r.on_x());
}

#[tokio::test]
async fn posted_is_true_when_x_refuses_a_quote() {
    let r = Rig::new("quote", Fault::Refused);
    r.click_publish().await;
    assert_eq!(r.on_x(), 0);
    assert_ne!(r.shown().0, "published", "X showed an error and the quote is not on X, but the app shows Posted");
}

#[derive(Clone)]
pub(super) struct Compose {
    pub fault: Arc<Mutex<Fault>>,
    pub open: Arc<AtomicBool>,
    pub posts: Arc<AtomicUsize>,
    pub text: Arc<Mutex<String>>,
    pub url: Arc<Mutex<String>>,
    pub profile_hidden: Arc<AtomicBool>,
    pub me: Arc<Mutex<String>>,
    pub shown_as: Arc<Mutex<Option<String>>>,
    pub feed: Arc<Mutex<Option<Vec<Value>>>>,
    pub scrolls: Arc<AtomicUsize>,
    pub toast: Arc<Mutex<Option<String>>>,
}

impl Compose {
    fn snapshot(&self) -> Value {
        let now = crate::util::now_epoch_secs();
        let path = self.url.lock().unwrap().replace("https://x.com", "");
        let mut cards = vec![];
        let me = self.me.lock().unwrap().clone();
        if me != "me" {
            let cards: Vec<Value> = (0..6).map(|n| json!({"id": format!("8{n}"), "handle": me, "text": "other account", "at": now - 90_000 - n})).collect();
            return json!({ "path": path, "me": me, "cards": cards });
        }
        if let (true, Some(feed)) = (path == "/me", &*self.feed.lock().unwrap()) {
            let mut all: Vec<Value> = (0..self.posts.load(SeqCst)).map(|n| own_card(&format!("70{n}"), &self.text.lock().unwrap(), now)).collect();
            all.extend(feed.iter().cloned());
            let feed = all;
            let from = (self.scrolls.load(SeqCst) * 3).min(feed.len().saturating_sub(6));
            let cards: Vec<Value> = feed.iter().skip(from).take(6).cloned().collect();
            return json!({ "path": path, "me": me, "cards": cards });
        }
        if path == "/me" && !self.profile_hidden.load(SeqCst) {
            cards.extend((0..self.posts.load(SeqCst)).map(|n| own_card(&format!("70{n}"), &self.shown_as.lock().unwrap().clone().unwrap_or_else(|| self.text.lock().unwrap().clone()), now)));
            cards.extend((0..6).map(|n| own_card(&format!("{n}"), "an older post of mine", now - 90_000 - n)));
        }
        let sent = self.posts.load(SeqCst) > 0;
        json!({ "path": path, "me": "me", "cards": cards, "toast_text": self.toast.lock().unwrap().clone().filter(|_| sent) })
    }
}

#[async_trait::async_trait]
impl BrowserDriver for Compose {
    async fn launch(&mut self, _: ChromeLaunchConfig) -> Result<(), BrowserError> {
        Ok(())
    }
    fn is_running(&self) -> bool {
        true
    }
    async fn navigate(&self, url: &str) -> Result<(), BrowserError> {
        *self.url.lock().unwrap() = url.to_string();
        self.scrolls.store(0, SeqCst);
        self.open.store(true, SeqCst);
        Ok(())
    }
    async fn current_url(&self) -> Result<String, BrowserError> {
        Ok(String::new())
    }
    async fn eval_json(&self, js: &str) -> Result<Value, BrowserError> {
        let open = self.open.load(SeqCst);
        Ok(if js.contains("toast_link") {
            self.snapshot()
        } else if js.contains("getBoundingClientRect") {
            json!({ "x": if js.contains("tweetButton") { 2.0 } else { 1.0 }, "y": 1.0 })
        } else if js.contains("innerText") {
            json!(*self.text.lock().unwrap())
        } else {
            json!(open)
        })
    }
    async fn screenshot_png(&self) -> Result<Vec<u8>, BrowserError> {
        Ok(vec![])
    }
    async fn ax_tree(&self, _: Option<u32>) -> Result<Value, BrowserError> {
        Ok(Value::Null)
    }
    async fn click_point(&self, x: f64, _: f64) -> Result<(), BrowserError> {
        if x != 2.0 {
            return Ok(());
        }
        self.open.store(false, SeqCst);
        let fault = *self.fault.lock().unwrap();
        if fault != Fault::Refused {
            self.posts.fetch_add(1, SeqCst);
        }
        if fault == Fault::ClickAnswerLost {
            return Err(BrowserError::Timeout("CDP Input.dispatchMouseEvent".into()));
        }
        Ok(())
    }
    async fn wheel_scroll(&self, _: f64, _: f64, _: f64) -> Result<(), BrowserError> {
        self.scrolls.fetch_add(1, SeqCst);
        Ok(())
    }
    async fn insert_text(&self, t: &str) -> Result<(), BrowserError> {
        *self.text.lock().unwrap() = t.to_string();
        Ok(())
    }
    async fn set_bounds(&self, _: WindowBounds) -> Result<(), BrowserError> {
        Ok(())
    }
    async fn get_bounds(&self) -> Result<WindowBounds, BrowserError> {
        Ok(WindowBounds { left: 0, top: 0, width: 0, height: 0 })
    }
    async fn close_gracefully(&mut self) -> Result<(), BrowserError> {
        Ok(())
    }
}

pub(super) fn row_of_version_23(conn: &Connection, pid: &str, text: &str, status: &str, message: Option<&str>) -> String {
    let id = crate::util::new_id();
    conn.execute(
        "INSERT INTO ogc_drafts (id, profile_id, topic_seed, initial_text, edited_text, edit_distance, media_paths_json, model_used, status, error_message, created_at) VALUES (?1, ?2, 't', ?3, ?3, 0, '[]', 'm', ?4, ?5, ?6)",
        rusqlite::params![id, pid, text, status, message, crate::util::now_rfc3339()],
    )
    .unwrap();
    id
}

pub(super) fn own_post(conn: &Connection, pid: &str, text: &str) -> String {
    ogc::insert(conn, pid, &ogc::NewDraft { format_id: None, batch_id: None, topic_seed: "t", text, model_used: "m", status: "draft", similarity: None }).unwrap().id
}

pub(super) async fn publish_own(db: &Mutex<Connection>, pid: &str, id: &str, page: &Compose) -> Result<JobResult, String> {
    let a = approve_top_level(&db.lock().unwrap(), pid, id, "my own post", &[], 280, false).map_err(|e| e.to_string())?;
    let browser = BrowserService::new(Box::new(page.clone()));
    let kill = KillSwitch::new(false);
    let ms = Duration::from_millis(5);
    let env = PublishEnv { db, browser: &browser, kill: &kill, sink: &NullSink, profile_id: pid, timing: Timing::INSTANT, step_gap_ms: (0, 0), shots_dir: None, vision: None, relaunch: None };
    Ok(execute_top_level(&env, &a, ComposeTiming { poll: ms, composer_wait: ms * 4, image_wait: ms * 4, video_wait: ms * 4 }).await)
}

pub(super) fn compose(fault: Fault) -> Compose {
    Compose { fault: Arc::new(Mutex::new(fault)), open: Arc::default(), posts: Arc::default(), text: Arc::default(), url: Arc::default(), profile_hidden: Arc::default(), me: Arc::new(Mutex::new("me".into())), shown_as: Arc::default(), feed: Arc::default(), scrolls: Arc::default(), toast: Arc::default() }
}

#[tokio::test]
async fn an_own_post_goes_out_once_when_chrome_fails_during_the_click() {
    let (conn, pid) = db();
    acknowledge(&conn);
    let id = own_post(&conn, &pid, "my own post");
    let db = Mutex::new(conn);
    let page = compose(Fault::ClickAnswerLost);
    publish_own(&db, &pid, &id, &page).await.unwrap();
    let shown = ogc::get(&db.lock().unwrap(), &pid, &id).unwrap().unwrap().status;
    *page.fault.lock().unwrap() = Fault::None;
    let again = publish_own(&db, &pid, &id, &page).await;
    assert_eq!(page.posts.load(SeqCst), 1, "the own post is on X two times; the first result was shown as {shown:?}, second={again:?}");
}

#[tokio::test]
async fn posted_is_true_when_x_refuses_an_own_post() {
    let (conn, pid) = db();
    acknowledge(&conn);
    let id = own_post(&conn, &pid, "my own post");
    let db = Mutex::new(conn);
    let page = compose(Fault::Refused);
    publish_own(&db, &pid, &id, &page).await.unwrap();
    assert_eq!(page.posts.load(SeqCst), 0);
    assert_ne!(ogc::get(&db.lock().unwrap(), &pid, &id).unwrap().unwrap().status, "published", "the own post is not on X, but the app shows Posted");
}

#[test]
fn an_own_post_is_not_stuck_in_checking_after_a_crash() {
    let dir = tempfile::tempdir().unwrap();
    let (path, backups) = (dir.path().join("app.db"), dir.path().join("backups"));
    let (pid, id) = {
        let (conn, _) = crate::storage::open(&path, &backups).unwrap();
        let pid = crate::storage::repo::ensure_default_profile(&conn, "/tmp/p").unwrap();
        acknowledge(&conn);
        let id = own_post(&conn, &pid, "my own post");
        approve_top_level(&conn, &pid, &id, "my own post", &[], 280, false).unwrap();
        (pid, id)
    };
    let (conn, _) = crate::storage::open(&path, &backups).unwrap();
    crate::scout::repo::close_orphans(&conn).unwrap();
    super::outcome::recover_interrupted(&conn).unwrap();
    let status = ogc::get(&conn, &pid, &id).unwrap().unwrap().status;
    let discard = ogc::discard(&conn, &pid, &id).map_err(|e| e.to_string());
    assert_ne!(status, "publishing", "discard={discard:?}");
}

fn app_without_chrome(dir: &std::path::Path) -> tauri::App<tauri::test::MockRuntime> {
    use crate::state::{AppPaths, AppState};
    use tauri::Manager;
    let paths = AppPaths::under(dir.to_path_buf());
    let (conn, _) = crate::storage::open(&paths.db_path, &paths.backup_dir).unwrap();
    let pid = crate::storage::repo::ensure_default_profile(&conn, "/tmp/p").unwrap();
    acknowledge(&conn);
    crate::storage::repo::set_setting(&conn, "browser_path_override", dir.join("no-chrome").to_str().unwrap()).unwrap();
    let mut state = AppState::new(paths, conn, pid);
    let mock = || Arc::new(BrowserService::new(Box::new(MockDriver::new())));
    (state.browser, state.publish_browser, state.scout_browser) = (mock(), mock(), mock());
    let app = tauri::test::mock_app();
    app.manage(state);
    app.manage(crate::phase3::Phase3::new(false));
    app
}

#[tokio::test]
async fn a_reply_is_not_stuck_when_chrome_does_not_start() {
    use tauri::Manager;
    let dir = tempfile::tempdir().unwrap();
    let app = app_without_chrome(dir.path());
    let st = app.state::<crate::state::AppState>();
    let d = {
        let conn = st.db.lock().unwrap();
        let o = post(&conn, &st.profile_id, "111", HANDLE, "a post");
        let d = repo::create(&conn, &st.profile_id, &o, None).unwrap();
        repo::save_edit(&conn, &d, "my words").unwrap();
        d
    };
    let first = super::commands::publish_draft(app.state(), app.state(), d.clone(), "my words".into(), crate::drafts::bundle::TextMode::Reply, None, None).await.map_err(|e| e.to_string());
    assert!(first.is_err());
    let jobs = app.state::<crate::phase3::Phase3>().publish.pending();
    let again = super::commands::publish_draft(app.state(), app.state(), d.clone(), "my words".into(), crate::drafts::bundle::TextMode::Reply, None, None).await.map_err(|e| e.to_string());
    let status = repo::get_view(&st.db.lock().unwrap(), &d).unwrap().status;
    assert_ne!(status, "queued_for_publish", "jobs={jobs} first={first:?} again={again:?}");
}

#[tokio::test]
async fn an_own_post_is_not_stuck_when_chrome_does_not_start() {
    use tauri::Manager;
    let dir = tempfile::tempdir().unwrap();
    let app = app_without_chrome(dir.path());
    let st = app.state::<crate::state::AppState>();
    let id = own_post(&st.db.lock().unwrap(), &st.profile_id, "my own post");
    let first = crate::creator::commands::creator_publish(app.state(), app.state(), id.clone(), "my own post".into(), vec![], None).await.map(|_| ()).map_err(|e| e.to_string());
    assert!(first.is_err());
    let conn = st.db.lock().unwrap();
    super::outcome::recover_interrupted(&conn).unwrap();
    let status = ogc::get(&conn, &st.profile_id, &id).unwrap().unwrap().status;
    assert_ne!(status, "publishing", "after a restart too: first={first:?}");
}
