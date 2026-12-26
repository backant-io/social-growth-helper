use super::actions::Timing;
use super::compose::{execute_top_level, ComposeTiming};
use super::executor::{JobResult, PublishEnv};
use super::gate::{approve_confirmed, Approval, Confirmed};
use super::needs_answer;
use super::outcome::{owner_says_not_on_x, owner_says_on_x};
use super::queue::JobRunner;
use super::replay_tests::{compose, own_post, Compose, Fault, Rig};
use crate::browser::mock::MockDriver;
use crate::browser::service::BrowserService;
use crate::control::{KillSwitch, NullSink};
use crate::creator::{drafts as ogc, queue, saves};
use crate::drafts::attempts::{self, Submission, TextKind};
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
        let env = PublishEnv { db: &st.db, browser: &browser, kill: &kill, sink: &NullSink, profile_id: &st.profile_id, timing: Timing::INSTANT, step_gap_ms: (0, 0), shots_dir: None, vision: None, relaunch: None };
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
    first_hour::unwatch(&c, &r.pid, &c.query_row("SELECT id FROM own_watched_posts", [], |x| x.get::<_, String>(0)).unwrap()).unwrap();
    assert_eq!(listed(&c, &r.pid), [(r.draft.clone(), "unconfirmed".to_string())], "the reply is not confirmed, and no list shows it");
}

#[tokio::test]
async fn an_unknown_scout_reply_stays_visible_after_skip() {
    let (conn, pid) = db();
    let o = post(&conn, &pid, "9", "a", "t");
    let e = evaluation(&conn, &o, 90.0);
    let d = crate::drafts::repo::create_for_evaluation(&conn, &pid, &e).unwrap();
    conn.execute("UPDATE reply_drafts SET status='unconfirmed' WHERE id=?1", [&d]).unwrap();
    crate::scout::repo::dismiss(&conn, &e, "other").unwrap();
    assert_eq!(listed(&conn, &pid), [(d.clone(), "unconfirmed".to_string())], "Skip hides the post in Scout, not the open question");
    owner_says_not_on_x_for(&conn, &pid, &d);
}

fn listed(conn: &rusqlite::Connection, pid: &str) -> Vec<(String, String)> {
    needs_answer::list(conn, pid).unwrap().into_iter().map(|n| (n.draft_id, n.status)).collect()
}

fn owner_says_not_on_x_for(conn: &rusqlite::Connection, pid: &str, draft_id: &str) {
    let submission = Submission { draft_id: draft_id.into(), kind: TextKind::Reply, target_handle: "a".into(), target_post_id: "9".into(), text: "words".into() };
    attempts::record_click(conn, pid, &submission, None).unwrap();
    owner_says_not_on_x(conn, draft_id).unwrap();
    assert_eq!(listed(conn, pid), [(draft_id.to_string(), "failed".to_string())], "it stays until it is posted or discarded");
    crate::drafts::repo::discard(conn, draft_id, None).unwrap();
    assert!(listed(conn, pid).is_empty());
}

#[test]
fn a_draft_goes_out_only_in_the_mode_that_the_owner_saw() {
    let r = Rig::new("quote", Fault::None);
    let c = r.db.lock().unwrap();
    let seen = |mode| Confirmed { text: "my words".into(), mode, repeat_ok: false };
    let why = approve_confirmed(&c, &r.pid, &r.draft, &seen(TextMode::Reply), false).unwrap_err().to_string();
    assert!(why.contains("now a quote"), "{why}");
    let a = approve_confirmed(&c, &r.pid, &r.draft, &seen(TextMode::Quote), false).unwrap();
    assert_eq!(a.kind(), "quote");
}

#[test]
fn after_the_update_an_old_unknown_text_is_no_proof_and_cannot_go_out_again() {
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
    let view = crate::drafts::repo::get_view(&c, &d).unwrap();
    let unknown = view.unknown_result.unwrap();
    assert_eq!((view.status.as_str(), unknown.text_known, unknown.can_deny), ("unconfirmed", false, false));
    assert!(owner_says_not_on_x(&c, &d).is_err(), "the owner can look only for the edited text");
    assert_eq!(listed(&c, &pid), [(d.clone(), "unconfirmed".to_string())]);

    owner_says_on_x(&c, &pid, &d, None).unwrap();
    let view = crate::drafts::repo::get_view(&c, &d).unwrap();
    assert_eq!((view.status.as_str(), view.error_message.as_deref()), ("published", Some("The text can be different from the text on X.")));
    assert_eq!(attempts::refusal(&c, &pid, "another draft", "edited later").unwrap(), None, "the old text does not say what is on X");
    assert!(crate::drafts::repo::recent_published_texts(&c, &pid, 50).unwrap().is_empty());
}

#[test]
fn a_new_draft_with_an_old_unknown_text_is_free_after_discard_and_an_answer() {
    let (c, pid) = db();
    let (old, new) = (own_post(&c, &pid, "words"), own_post(&c, &pid, "words"));
    let submission = Submission { draft_id: old.clone(), kind: TextKind::Post, target_handle: String::new(), target_post_id: String::new(), text: "words".into() };
    attempts::record_click(&c, &pid, &submission, None).unwrap();
    c.execute("UPDATE publish_attempts SET text_known = 0", []).unwrap();
    ogc::mark_failed(&c, &pid, &old, "Not confirmed yet", true).unwrap();
    let can_deny = || ogc::get(&c, &pid, &new).unwrap().unwrap().unknown_result.unwrap().can_deny;
    assert!(!can_deny(), "the owner answers in the old draft first");
    ogc::discard(&c, &pid, &old).unwrap();
    assert!(can_deny());
    owner_says_not_on_x(&c, &old).unwrap();
    assert_eq!(attempts::refusal(&c, &pid, &new, "words").unwrap(), None);
}
