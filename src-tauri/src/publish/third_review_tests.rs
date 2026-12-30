use super::actions::Timing;
use super::compose::{execute_top_level, ComposeTiming};
use super::executor::{JobResult, PublishEnv};
use super::gate::{approve_confirmed, Approval, Confirmed};
use super::needs_answer;
use super::queue::JobRunner;
use super::replay_tests::{compose, own_post, Compose, Fault, Rig};
use crate::browser::mock::MockDriver;
use crate::browser::service::BrowserService;
use crate::control::{KillSwitch, NullSink};
use crate::creator::{drafts as ogc, queue, saves};
use crate::drafts::bundle::TextMode;
use crate::drafts::repo::testutil::*;
use crate::growth::first_hour;
use crate::phase3::Phase3;
use crate::state::{AppPaths, AppState};
use crate::util::{format_unix, now_epoch_secs};
use std::sync::{atomic::Ordering::SeqCst, Arc};
use std::time::Duration;
use tauri::Manager;

#[tokio::test]
async fn pause_before_the_click_stops_the_reply() {
    let r = Rig::new("reply", Fault::None);
    r.page.x.0.lock().unwrap().engage_on_look = Some(r.page.kill.clone());
    let res = r.click_publish().await;
    assert!(r.page.kill.is_engaged());
    assert_eq!(r.on_x(), 0, "paused before the click, but the reply went out: {res:?} {:?}", r.shown());
    assert_eq!(r.shown().0, "failed", "the app knows that it did not click");
    r.page.kill.release();
    r.page.x.0.lock().unwrap().engage_on_look = None;
    assert!(r.click_publish().await.ok);
    assert_eq!(r.on_x(), 1);
}

struct Runner<'a> { st: &'a AppState, page: Compose, pause: bool }
#[async_trait::async_trait]
impl JobRunner for Runner<'_> {
    async fn run(&self, a: &Approval) -> JobResult {
        let st = self.st;
        let browser = BrowserService::new(Box::new(self.page.clone()));
        let kill = KillSwitch::new(self.pause);
        let ms = Duration::from_millis(2);
        let env = PublishEnv { db: &st.db, browser: &browser, kill: &kill, sink: &NullSink, profile_id: &st.profile_id, timing: Timing::INSTANT, step_gap_ms: (0, 0), shots_dir: None, vision: Some(&super::fake::SeesTheComposer), relaunch: None };
        execute_top_level(&env, a, ComposeTiming { poll: ms, composer_wait: ms * 4, image_wait: ms * 4, video_wait: ms * 4 }).await
    }
}

async fn publish_from_queue(pause: bool) -> (String, usize, usize, usize) {
    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths::under(dir.path().to_path_buf());
    let (conn, _) = crate::storage::open(&paths.db_path, &paths.backup_dir).unwrap();
    let pid = crate::storage::repo::ensure_default_profile(&conn, "/tmp/p").unwrap();
    acknowledge(&conn);
    let bin = dir.path().join("fake-browser");
    std::fs::write(&bin, "#!/bin/sh\nexit 0\n").unwrap();
    { use std::os::unix::fs::PermissionsExt; std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap(); }
    crate::storage::repo::set_setting(&conn, "browser_path_override", bin.to_str().unwrap()).unwrap();
    let id = own_post(&conn, &pid, "my own post");
    saves::save(&conn, &pid, &id, None, "").unwrap();
    queue::enqueue(&conn, &pid, &id, None).unwrap();
    let mut state = AppState::new(paths, conn, pid.clone());
    let mock = || Arc::new(BrowserService::new(Box::new(MockDriver::new())));
    (state.browser, state.publish_browser, state.scout_browser) = (mock(), mock(), mock());
    let app = tauri::test::mock_app();
    app.manage(state);
    app.manage(Phase3::new(false));
    let page = compose(Fault::None);
    let st = app.state::<AppState>();
    let runner = Runner { st: &st, page: page.clone(), pause };
    let p3 = app.state::<Phase3>();
    let rx = p3.publish.take_receiver().unwrap();
    let d = tokio::select! {
        _ = p3.publish.run_worker(rx, &runner) => unreachable!(),
        d = crate::creator::commands::creator_publish(app.state(), app.state(), id.clone(), "my own post".into(), vec![], None) => d.unwrap(),
    };
    let c = st.db.lock().unwrap();
    assert_eq!(ogc::get(&c, &pid, &id).unwrap().unwrap().status, d.status);
    (d.status, page.posts.load(SeqCst), queue::list(&c, &pid).unwrap().len(), saves::list(&c, &pid).unwrap().len())
}
#[tokio::test]
async fn control_a_posted_item_leaves_the_queue() {
    assert_eq!(publish_from_queue(false).await, ("published".into(), 1, 0, 0));
}
#[tokio::test]
async fn an_item_that_did_not_post_stays_in_the_queue() {
    assert_eq!(publish_from_queue(true).await, ("failed".into(), 0, 1, 0));
}

#[tokio::test]
async fn a_failed_first_hour_reply_stays_visible_after_a_day() {
    let r = Rig::new("reply", Fault::None);
    r.page.dead.store(true, SeqCst);
    let now = now_epoch_secs();
    {
        let c = r.db.lock().unwrap();
        let w = first_hour::register(&c, &r.pid, "100", "me", "", &format_unix(now - 3600), "creator").unwrap();
        c.execute("INSERT INTO first_hour_replies (id, profile_id, watched_post_id, observed_post_id, first_seen_at) SELECT 'r1', ?1, ?2, observed_post_id, ?3 FROM reply_drafts WHERE id = ?4", rusqlite::params![r.pid, w.id, format_unix(now), r.draft]).unwrap();
    }
    r.click_publish().await;
    assert_eq!(r.shown().0, "failed");
    let c = r.db.lock().unwrap();
    first_hour::unwatch(&c, &r.pid, &c.query_row("SELECT id FROM own_watched_posts", [], |x| x.get::<_, String>(0)).unwrap()).unwrap();
    let listed = needs_answer::list(&c, &r.pid).unwrap();
    assert_eq!(listed.iter().map(|n| &n.draft_id).collect::<Vec<_>>(), [&r.draft]);
}

#[test]
fn a_draft_goes_out_only_in_the_mode_that_the_owner_saw() {
    let r = Rig::new("quote", Fault::None);
    let c = r.db.lock().unwrap();
    let seen = |mode| Confirmed { text: "my words".into(), mode, also_like: false, repeat_ok: false };
    let why = approve_confirmed(&c, &r.pid, &r.draft, &seen(TextMode::Reply), false).unwrap_err().to_string();
    assert!(why.contains("now a quote"), "{why}");
    let a = approve_confirmed(&c, &r.pid, &r.draft, &seen(TextMode::Quote), false).unwrap();
    assert_eq!(a.kind(), "quote");
}
