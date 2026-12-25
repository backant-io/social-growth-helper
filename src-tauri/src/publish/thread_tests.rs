use super::actions::Timing;
use super::compose::{execute_top_level, ComposeTiming};
use super::executor::{JobResult, PublishEnv};
use super::fake::own_card;
use super::gate::Approval;
use super::queue::JobRunner;
use super::replay_tests::own_post;
use crate::browser::mock::MockDriver;
use crate::browser::service::BrowserService;
use crate::browser::{BrowserDriver, BrowserError, ChromeLaunchConfig, WindowBounds};
use crate::control::NullSink;
use crate::creator::commands::{creator_publish, creator_publish_thread};
use crate::creator::drafts::{self as ogc, OgcDraft};
use crate::creator::queue;
use crate::drafts::repo::testutil::acknowledge;
use crate::error::AppError;
use crate::phase3::Phase3;
use crate::selectors::sel;
use crate::state::{AppPaths, AppState};
use crate::util::now_epoch_secs;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::test::MockRuntime;
use tauri::Manager;

const PARTS: [&str; 3] = ["Three things I learned.", "First: answer people.", "Second: write it down."];
const REPLY: f64 = 3.0;
const POST: f64 = 2.0;

#[derive(Clone, Debug, PartialEq)]
struct OnX {
    id: String,
    text: String,
    answers: Option<String>,
    files: usize,
}

#[derive(Default)]
struct Site {
    posts: Vec<OnX>,
    path: String,
    window: Option<Option<String>>,
    typed: String,
    files: usize,
    refuses: Option<&'static str>,
    hides_links: bool,
    says: Option<Value>,
}

#[derive(Clone, Default)]
struct Page(Arc<Mutex<Site>>);

impl Site {
    fn snapshot(&self) -> Value {
        let now = now_epoch_secs();
        let on = self.path.rsplit_once("/status/").map(|(_, id)| id.to_string());
        let shown = |p: &&OnX| match (&on, self.path.as_str()) {
            (Some(id), _) => p.id == *id || p.answers.as_ref() == Some(id),
            (None, "/me") => p.answers.is_none(),
            (None, "/me/with_replies") => true,
            _ => false,
        };
        let cards: Vec<Value> = self.posts.iter().filter(shown).filter(|p| !self.hides_links || on.as_ref() == Some(&p.id)).map(|p| own_card(&p.id, &p.text, now)).collect();
        json!({ "path": self.path, "me": "me", "cards": cards, "toast_text": self.says, "toast_link": null })
    }

    fn press_post(&mut self) {
        let Some(answers) = self.window.take() else { return };
        let text = std::mem::take(&mut self.typed);
        if self.refuses.is_some_and(|r| text.contains(r)) {
            return;
        }
        let id = (700 + self.posts.len()).to_string();
        self.posts.push(OnX { id, text, answers, files: std::mem::take(&mut self.files) });
        self.says = Some(json!("Your post was sent."));
    }
}

#[async_trait::async_trait]
impl BrowserDriver for Page {
    async fn launch(&mut self, _: ChromeLaunchConfig) -> Result<(), BrowserError> {
        Ok(())
    }
    fn is_running(&self) -> bool {
        true
    }
    async fn navigate(&self, url: &str) -> Result<(), BrowserError> {
        let mut site = self.0.lock().unwrap();
        site.path = url.replace("https://x.com", "");
        site.window = (site.path == "/compose/post").then_some(None);
        site.says = None;
        Ok(())
    }
    async fn current_url(&self) -> Result<String, BrowserError> {
        Ok(String::new())
    }
    async fn eval_json(&self, js: &str) -> Result<Value, BrowserError> {
        let site = self.0.lock().unwrap();
        let open = site.window.is_some();
        Ok(if js.contains("toast_link") {
            site.snapshot()
        } else if js.contains(&json!(sel::REPLY.all()).to_string()) {
            let here = site.posts.iter().any(|p| site.path.ends_with(&format!("/status/{}", p.id)) && js.contains(&format!("articleFor(\"{}\")", p.id)));
            if js.starts_with("!!") { json!(here) } else { json!({ "x": REPLY, "y": 1.0 }) }
        } else if js.contains("getBoundingClientRect") {
            json!({ "x": if js.contains("tweetButton") { POST } else { 1.0 }, "y": 1.0 })
        } else if js.contains("innerText") {
            json!(site.typed)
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
        let mut site = self.0.lock().unwrap();
        if x == REPLY {
            site.window = Some(site.path.rsplit_once("/status/").map(|(_, id)| id.to_string()));
        } else if x == POST {
            site.press_post();
        }
        Ok(())
    }
    async fn wheel_scroll(&self, _: f64, _: f64, _: f64) -> Result<(), BrowserError> {
        Ok(())
    }
    async fn insert_text(&self, text: &str) -> Result<(), BrowserError> {
        self.0.lock().unwrap().typed = text.to_string();
        Ok(())
    }
    async fn set_bounds(&self, _: WindowBounds) -> Result<(), BrowserError> {
        Ok(())
    }
    async fn get_bounds(&self) -> Result<WindowBounds, BrowserError> {
        Ok(WindowBounds { left: 0, top: 0, width: 0, height: 0 })
    }
    async fn set_file_input_files(&self, _: &str, paths: &[PathBuf]) -> Result<(), BrowserError> {
        self.0.lock().unwrap().files = paths.len();
        Ok(())
    }
    async fn close_gracefully(&mut self) -> Result<(), BrowserError> {
        Ok(())
    }
}

struct Runner<'a>(&'a AppState, &'a Phase3, Page);

#[async_trait::async_trait]
impl JobRunner for Runner<'_> {
    async fn run(&self, a: &Approval) -> JobResult {
        let browser = BrowserService::new(Box::new(self.2.clone()));
        let ms = Duration::from_millis(2);
        let env = PublishEnv { db: &self.0.db, browser: &browser, kill: &self.1.kill, sink: &NullSink, profile_id: &self.0.profile_id, timing: Timing::INSTANT, step_gap_ms: (0, 0), shots_dir: None, vision: None, relaunch: None };
        execute_top_level(&env, a, ComposeTiming { poll: ms, composer_wait: ms * 4, image_wait: ms * 4, video_wait: ms * 4 }).await
    }
}

struct App {
    app: tauri::App<MockRuntime>,
    page: Page,
    ids: Vec<String>,
    dir: tempfile::TempDir,
}

fn app(parts: &[&str]) -> App {
    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths::under(dir.path().to_path_buf());
    let (conn, _) = crate::storage::open(&paths.db_path, &paths.backup_dir).unwrap();
    let pid = crate::storage::repo::ensure_default_profile(&conn, "/tmp/p").unwrap();
    acknowledge(&conn);
    let chrome = dir.path().join("fake-browser");
    std::fs::write(&chrome, "#!/bin/sh\nexit 0\n").unwrap();
    std::fs::set_permissions(&chrome, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    crate::storage::repo::set_setting(&conn, "browser_path_override", chrome.to_str().unwrap()).unwrap();
    let ids = parts.iter().map(|text| own_post(&conn, &pid, text)).collect();
    let mut state = AppState::new(paths, conn, pid);
    let mock = || Arc::new(BrowserService::new(Box::new(MockDriver::new())));
    (state.browser, state.publish_browser, state.scout_browser) = (mock(), mock(), mock());
    let app = tauri::test::mock_app();
    app.manage(state);
    app.manage(Phase3::new(false));
    App { app, page: Page::default(), ids, dir }
}

impl App {
    async fn working<T>(&self, command: impl std::future::Future<Output = T>) -> T {
        let (st, p3) = (self.app.state::<AppState>(), self.app.state::<Phase3>());
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        drop(tx);
        let runner = Runner(&st, &p3, self.page.clone());
        let rx = p3.publish.take_receiver().unwrap_or(rx);
        tokio::select! {
            biased;
            _ = p3.publish.run_worker(rx, &runner) => unreachable!("the worker ends only with the app"),
            answer = command => answer,
        }
    }

    async fn publish(&self, texts: &[&str]) -> Result<Vec<OgcDraft>, AppError> {
        creator_publish_thread(self.app.state(), self.app.state(), self.ids.clone(), texts.iter().map(|t| t.to_string()).collect(), None).await
    }

    fn on_x(&self) -> Vec<(String, Option<String>)> {
        self.page.0.lock().unwrap().posts.iter().map(|p| (p.text.clone(), p.answers.clone())).collect()
    }

    fn queued(&self) -> Vec<String> {
        let st = self.app.state::<AppState>();
        let db = st.db.lock().unwrap();
        queue::list(&db, &st.profile_id).unwrap().into_iter().map(|i| i.draft.edited_text).collect()
    }
}

fn statuses(parts: &[OgcDraft]) -> Vec<&str> {
    parts.iter().map(|d| d.status.as_str()).collect()
}

fn chain(texts: &[&str]) -> Vec<(String, Option<String>)> {
    texts.iter().enumerate().map(|(i, t)| (t.to_string(), i.checked_sub(1).map(|n| (700 + n).to_string()))).collect()
}

#[tokio::test]
async fn one_confirmation_makes_a_thread_in_which_each_part_answers_the_part_before_it() {
    let a = app(&PARTS);
    let shown = a.working(a.publish(&PARTS)).await.unwrap();
    assert_eq!(statuses(&shown), ["published"; 3]);
    assert_eq!(a.on_x(), chain(&PARTS));
    let links: Vec<_> = shown.iter().filter_map(|d| d.published_url.clone()).collect();
    assert_eq!(links, ["https://x.com/me/status/700", "https://x.com/me/status/701", "https://x.com/me/status/702"]);
    assert!(a.queued().is_empty());
}

#[tokio::test]
async fn a_failed_part_keeps_the_parts_before_it_and_the_thread_goes_on_from_there() {
    let a = app(&PARTS);
    a.page.0.lock().unwrap().refuses = Some("First");
    a.working(async {
        let shown = a.publish(&PARTS).await.unwrap();
        assert_eq!(statuses(&shown), ["published", "unconfirmed", "draft"], "X said nothing about part 2, so only the owner knows");
        assert_eq!(a.on_x(), chain(&PARTS[..1]));

        let why = a.publish(&PARTS).await.unwrap_err().to_string();
        assert!(why.contains("Part 2: Not confirmed yet"), "{why}");
        let st = a.app.state::<AppState>();
        super::outcome::owner_says_not_on_x(&st.db.lock().unwrap(), &a.ids[1]).unwrap();

        a.page.0.lock().unwrap().refuses = None;
        let shown = a.publish(&PARTS).await.unwrap();
        assert_eq!(statuses(&shown), ["published"; 3]);
        assert_eq!(a.on_x(), chain(&PARTS), "part 1 did not go out again");
    })
    .await;
}

#[tokio::test]
async fn a_part_that_is_posted_alone_from_the_queue_still_answers_the_part_before_it() {
    let a = app(&PARTS);
    let st = a.app.state::<AppState>();
    queue::enqueue_thread(&st.db.lock().unwrap(), &st.profile_id, &a.ids, 0).unwrap();
    crate::creator::save_settings(&st.db.lock().unwrap(), &crate::creator::CreatorSettings { similarity_threshold: 0.5, max_chars: 280, thread_delay_sec: 0 }).unwrap();
    a.working(async {
        for (id, text) in a.ids.iter().zip(PARTS) {
            let shown = creator_publish(a.app.state(), a.app.state(), id.clone(), text.into(), None).await.unwrap();
            assert_eq!(shown.status, "published");
        }
    })
    .await;
    assert_eq!(a.on_x(), chain(&PARTS));
}

#[tokio::test]
async fn part_two_waits_when_x_does_not_show_the_link_of_part_one() {
    let a = app(&PARTS);
    a.page.0.lock().unwrap().hides_links = true;
    a.working(async {
        let shown = a.publish(&PARTS).await.unwrap();
        assert_eq!(statuses(&shown), ["published", "failed", "draft"]);
        assert!(shown[1].error_message.as_deref().unwrap_or_default().contains("X does not show its link yet"), "{shown:?}");
        assert_eq!(a.on_x(), chain(&PARTS[..1]), "part 2 never goes out as a separate post");

        a.page.0.lock().unwrap().hides_links = false;
        let st = a.app.state::<AppState>();
        let browser = BrowserService::new(Box::new(a.page.clone()));
        let p3 = a.app.state::<Phase3>();
        super::reconfirm::missing_links(&st.db, &browser, &p3.kill, &st.profile_id, Timing::INSTANT, &p3.try_search_turn().unwrap()).await.unwrap();
        assert_eq!(statuses(&a.publish(&PARTS).await.unwrap()), ["published"; 3]);
    })
    .await;
    assert_eq!(a.on_x(), chain(&PARTS));
}

#[tokio::test]
async fn nothing_goes_out_when_a_later_part_is_not_good() {
    let long = "x".repeat(281);
    for (third, texts, why) in [
        (long.as_str(), None, "Part 3: The text is 281 characters"),
        ("", None, "Part 3: The text is empty."),
        (PARTS[0], None, "Part 3: It has the same text as an earlier part."),
        (PARTS[2], Some([PARTS[0], PARTS[1], "Another text"]), "Part 3: the draft changed since you last looked at it"),
    ] {
        let a = app(&[PARTS[0], PARTS[1], third]);
        let error = a.publish(&texts.unwrap_or([PARTS[0], PARTS[1], third])).await.unwrap_err().to_string();
        assert!(error.contains(why), "{error}");
        assert!(a.on_x().is_empty() && a.queued().is_empty());
    }
}

#[tokio::test]
async fn pacing_counts_a_thread_as_one_post_and_media_goes_with_its_part() {
    let a = app(&PARTS);
    let st = a.app.state::<AppState>();
    let image = a.dir.path().join("week.png");
    std::fs::write(&image, b"png").unwrap();
    ogc::set_media(&st.db.lock().unwrap(), &st.profile_id, &a.ids[1], &[image]).unwrap();
    super::pacing::set(&st.db.lock().unwrap(), &super::pacing::PacingConfig { enabled: true, min_gap_sec: 600, ..Default::default() }).unwrap();
    let shown = a.working(a.publish(&PARTS)).await.unwrap();
    assert_eq!(statuses(&shown), ["published"; 3]);
    assert_eq!(a.page.0.lock().unwrap().posts.iter().map(|p| p.files).collect::<Vec<_>>(), [0, 1, 0]);
}

#[tokio::test]
async fn the_kill_switch_stops_a_thread_before_the_next_part() {
    let a = app(&PARTS);
    a.app.state::<Phase3>().kill.engage();
    assert!(a.publish(&PARTS).await.unwrap_err().to_string().contains("paused"));
    assert!(a.on_x().is_empty());
}
