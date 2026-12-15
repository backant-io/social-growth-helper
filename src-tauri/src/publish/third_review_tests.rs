use super::actions::Timing;
use super::compose::{execute_top_level, ComposeTiming};
use super::executor::{JobResult, PublishEnv};
use super::gate::Approval;
use super::queue::JobRunner;
use super::replay_tests::{compose, own_post, Compose, Fault, Rig};
use crate::browser::mock::MockDriver;
use crate::browser::service::BrowserService;
use crate::control::{KillSwitch, NullSink};
use crate::creator::{drafts as ogc, queue, saves};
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
}

struct Runner<'a> { st: &'a AppState, page: Compose, pause: bool }
#[async_trait::async_trait]
impl JobRunner for Runner<'_> {
    async fn run(&self, a: &Approval) -> JobResult {
        let st = self.st;
        let browser = BrowserService::new(Box::new(self.page.clone()));
        let kill = KillSwitch::new(self.pause);
        let ms = Duration::from_millis(2);
        let env = PublishEnv { db: &st.db, browser: &browser, kill: &kill, sink: &NullSink, profile_id: &st.profile_id, timing: Timing::INSTANT, step_gap_ms: (0, 0), shots_dir: None, vision: None };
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
    queue::enqueue(&conn, &pid, &id, None).unwrap();
    saves::save(&conn, &pid, &id, None, "").unwrap();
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
        d = crate::creator::commands::creator_publish(app.state(), app.state(), id.clone(), "my own post".into()) => d.unwrap(),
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
    assert_eq!(publish_from_queue(true).await, ("failed".into(), 0, 1, 1));
}

#[tokio::test]
async fn an_unknown_first_hour_reply_stays_visible_after_a_day() {
    let r = Rig::new("reply", Fault::ChromeCloses);
    let now = now_epoch_secs();
    {
        let c = r.db.lock().unwrap();
        let w = first_hour::register(&c, &r.pid, "100", "me", "", &format_unix(now - 3600), "creator").unwrap();
        c.execute("INSERT INTO first_hour_replies (id, profile_id, watched_post_id, observed_post_id, first_seen_at) SELECT 'r1', ?1, ?2, observed_post_id, ?3 FROM reply_drafts WHERE id = ?4", rusqlite::params![r.pid, w.id, format_unix(now), r.draft]).unwrap();
    }
    r.click_publish().await;
    assert_eq!(r.shown().0, "unconfirmed");
    let c = r.db.lock().unwrap();
    let seen = |at: i64| first_hour::list(&c, &r.pid, at).unwrap().iter().flat_map(|p| p.replies.iter()).filter(|x| x.draft_status.as_deref() == Some("unconfirmed")).count();
    assert_eq!(seen(now), 1);
    let scout = crate::scout::repo::queue(&c, &r.pid, 0.0, now + 24 * 3600, 100).unwrap().len();
    assert_eq!(seen(now + 24 * 3600) + scout, 1, "the reply is not confirmed, and no list shows it");
}

#[tokio::test]
async fn an_unknown_scout_reply_stays_visible_after_skip() {
    let (conn, pid) = db();
    let o = post(&conn, &pid, "9", "a", "t");
    let e = evaluation(&conn, &o, 90.0);
    let d = crate::drafts::repo::create_for_evaluation(&conn, &pid, &e).unwrap();
    conn.execute("UPDATE reply_drafts SET status='unconfirmed' WHERE id=?1", [&d]).unwrap();
    let n = || crate::scout::repo::queue(&conn, &pid, 0.0, now_epoch_secs(), 100).unwrap().len();
    assert_eq!(n(), 1);
    crate::scout::repo::dismiss(&conn, &e, "other").unwrap();
    assert_eq!(n(), 1, "the unknown reply is in no list after Skip");
}

#[test]
fn upgrade_keeps_the_text_that_was_sent_not_the_text_edited_later() {
    let mut c = rusqlite::Connection::open_in_memory().unwrap();
    let v23: Vec<_> = crate::storage::MIGRATIONS.iter().filter(|m| m.version <= 23).map(|m| crate::storage::Migration { version: m.version, name: m.name, sql: m.sql }).collect();
    crate::storage::migrate(&mut c, &v23, None).unwrap();
    let pid = crate::storage::repo::ensure_default_profile(&c, "/tmp/p").unwrap();
    let o = post(&c, &pid, "111", "naval", "a post");
    let d = crate::util::new_id();
    let now = crate::util::now_rfc3339();
    c.execute("INSERT INTO reply_drafts (id, profile_id, observed_post_id, initial_text, edited_text, model_used, style_guide_version, draft_kind, actions_json, status, error_message, created_at) VALUES (?1,?2,?3,'sent text','sent text','m',0,'reply','[\"reply\"]','failed','Not confirmed yet',?4)", rusqlite::params![d, pid, o, now]).unwrap();
    c.execute("UPDATE reply_drafts SET edited_text = 'edited later' WHERE id = ?1", [&d]).unwrap();
    crate::storage::migrate(&mut c, crate::storage::MIGRATIONS, None).unwrap();
    super::outcome::recover_interrupted(&c).unwrap();
    assert!(crate::drafts::attempts::refusal(&c, &pid, "another draft", "sent text").unwrap().is_some(), "the text that is on X is not protected; stored body = {:?}", c.query_row("SELECT body FROM publish_attempts", [], |r| r.get::<_, String>(0)));
}
