use super::executor::{not_started, PublishEnv};
use super::gate::{approve_bundle, approve_top_level};
use super::outcome::{close_approval, recover_interrupted};
use super::queue::PublishQueue;
use super::replay_tests::{own_post, row_of_version_23, Fault, Rig};
use crate::control::NullSink;
use crate::creator::drafts as ogc;
use crate::drafts::attempts::{self, Submission, TextKind};
use crate::drafts::repo::{self, testutil::*};
use crate::publish::actions::Timing;
use rusqlite::{params, Connection};

fn own_status(conn: &Connection, pid: &str, id: &str) -> String {
    ogc::get(conn, pid, id).unwrap().unwrap().status
}

#[tokio::test]
async fn a_click_counts_as_sent_when_chrome_closes_and_the_draft_goes_out_once() {
    for action in ["reply", "quote"] {
        let r = Rig::new(action, Fault::ChromeCloses);
        assert!(r.click_publish().await.ok);
        r.all_good_again();
        assert_eq!(r.shown().0, "published");
        assert!(!r.click_publish().await.ok, "it is already on X");
        let known = super::repo::known_state(&r.db.lock().unwrap(), &r.pid, "111").unwrap();
        assert!(known.replied || known.quoted, "it counts for the daily limit");
        assert_eq!(r.on_x(), 1);
    }
}

#[tokio::test]
async fn after_the_click_the_text_of_the_draft_stays_as_it_was_sent() {
    let r = Rig::new("quote", Fault::ChromeCloses);
    r.click_publish().await;
    let db = r.db.lock().unwrap();
    assert!(repo::save_edit(&db, &r.draft, "my better words").is_err());
    assert!(repo::set_actions(&db, &r.draft, &["reply".into()]).is_err());
}

#[test]
fn a_read_closes_a_stopped_job_but_not_a_running_one() {
    let r = Rig::new("reply", Fault::None);
    let queue = PublishQueue::new();
    let db = r.db.lock().unwrap();
    let (first, second) = (queue.keep_alive(&r.draft), queue.keep_alive(&r.draft));
    approve_bundle(&db, &r.pid, &r.draft, "my words", false).unwrap();
    drop(second);
    queue.close_dead_jobs(&db);
    assert_eq!(repo::get_view(&db, &r.draft).unwrap().status, "queued_for_publish");
    drop(first);
    queue.close_dead_jobs(&db);
    assert_eq!(repo::get_view(&db, &r.draft).unwrap().status, "failed");
}

fn click(conn: &Connection, pid: &str, draft_id: &str, kind: TextKind, text: &str) {
    let target = if kind == TextKind::Post { "" } else { "111" };
    let submission = Submission { draft_id: draft_id.into(), kind, target_handle: target.into(), target_post_id: target.into(), text: text.into() };
    attempts::record_click(conn, pid, &submission, Some("me")).unwrap();
}

#[test]
fn a_crash_is_posted_after_the_click_and_didnt_post_before_it() {
    for clicked in [false, true] {
        let (conn, pid) = db();
        acknowledge(&conn);
        let observed = post(&conn, &pid, "111", "naval", "a post");
        let reply = repo::create(&conn, &pid, &observed, None).unwrap();
        repo::save_edit(&conn, &reply, "my words").unwrap();
        let own = own_post(&conn, &pid, "my own post");
        approve_bundle(&conn, &pid, &reply, "my words", false).unwrap();
        repo::set_status(&conn, &reply, "publishing", None).unwrap();
        approve_top_level(&conn, &pid, &own, "my own post", &[], 280, false).unwrap();
        if clicked {
            click(&conn, &pid, &reply, TextKind::Reply, "my words");
            click(&conn, &pid, &own, TextKind::Post, "my own post");
        }
        recover_interrupted(&conn).unwrap();
        let v = repo::get_view(&conn, &reply).unwrap();
        assert_eq!(v.status, if clicked { "published" } else { "failed" });
        assert_eq!(own_status(&conn, &pid, &own), if clicked { "published" } else { "failed" });
    }
}

#[test]
fn chrome_that_does_not_start_in_the_queue_worker_leaves_a_draft_that_can_be_tried_again() {
    let r = Rig::new("reply", Fault::None);
    let own = own_post(&r.db.lock().unwrap(), &r.pid, "my own post");
    let (a, b) = {
        let db = r.db.lock().unwrap();
        (approve_bundle(&db, &r.pid, &r.draft, "my words", false).unwrap(), approve_top_level(&db, &r.pid, &own, "my own post", &[], 280, false).unwrap())
    };
    let env = PublishEnv { db: &r.db, browser: &r.browser, kill: &r.page.kill, sink: &NullSink, profile_id: &r.pid, timing: Timing::INSTANT, step_gap_ms: (0, 0), shots_dir: None, vision: None, relaunch: None };
    for approval in [&a, &b] {
        assert!(!not_started(&env, approval, "no Chrome").ok);
    }
    let db = r.db.lock().unwrap();
    approve_bundle(&db, &r.pid, &r.draft, "my words", false).unwrap();
    approve_top_level(&db, &r.pid, &own, "my own post", &[], 280, false).unwrap();
}

#[test]
fn a_stopped_worker_gives_the_approval_back() {
    let r = Rig::new("reply", Fault::None);
    let db = r.db.lock().unwrap();
    let a = approve_bundle(&db, &r.pid, &r.draft, "my words", false).unwrap();
    let queue = PublishQueue::new();
    drop(queue.take_receiver());
    let unsent = queue.submit(a, queue.keep_alive(&r.draft)).unwrap_err();
    assert_eq!((queue.pending(), queue.is_alive(&r.draft)), (0, false));
    close_approval(&db, &r.pid, &unsent, "the publish worker stopped").unwrap();
    assert_eq!(repo::get_view(&db, &r.draft).unwrap().status, "failed");
}

#[test]
fn old_rows_with_a_known_result_get_a_true_status_at_the_update() {
    let mut conn = Connection::open_in_memory().unwrap();
    let before = crate::storage::MIGRATIONS.iter().position(|m| m.version == 24).unwrap();
    crate::storage::migrate(&mut conn, &crate::storage::MIGRATIONS[..before], None).unwrap();
    let pid = crate::storage::repo::ensure_default_profile(&conn, "/tmp/p").unwrap();
    let observed = post(&conn, &pid, "111", "naval", "a post");
    let reply = |status: &str, message: Option<&str>, step: &str, detail: Option<&str>| {
        let id = repo::create(&conn, &pid, &observed, None).unwrap();
        conn.execute("UPDATE reply_drafts SET edited_text = 'my words', status = ?2, error_message = ?3 WHERE id = ?1", params![id, status, message]).unwrap();
        conn.execute("INSERT INTO draft_steps VALUES (?1, 'reply', ?2, ?3, 't')", params![id, step, detail]).unwrap();
        id
    };
    let done = reply("publishing", None, "done", None);
    let waiting = reply("queued_for_publish", None, "pending", None);
    let safe = reply("failed", Some("reply failed: the composer did not open"), "failed", Some("the composer did not open"));
    let own = |status: &str, message: Option<&str>| row_of_version_23(&conn, &pid, "my own post", status, message);
    let own_safe = own("failed", Some("The compose box did not appear."));
    let own_live = own("published", None);
    let own_reopened = own("draft", None);

    crate::storage::migrate(&mut conn, crate::storage::MIGRATIONS, None).unwrap();
    recover_interrupted(&conn).unwrap();

    let shown = |id: &str| {
        let v = repo::get_view(&conn, id).unwrap();
        (v.status, v.error_message.unwrap_or_default())
    };
    assert_eq!(shown(&done), ("published".into(), "The text can be different from the text on X.".into()));
    assert_eq!(attempts::refusal(&conn, &pid, "another draft", "my words").unwrap(), None, "the old text does not say what is on X");
    assert_eq!(shown(&waiting), ("failed".into(), "The app stopped before anything was posted.".into()));
    assert_eq!(shown(&safe), ("failed".into(), "reply failed: the composer did not open".into()));
    let own_shown = [&own_safe, &own_live, &own_reopened].map(|id| own_status(&conn, &pid, id));
    assert_eq!(own_shown, ["failed", "published", "draft"]);
}

#[test]
fn a_click_without_a_result_is_posted_after_the_update() {
    let mut conn = Connection::open_in_memory().unwrap();
    let before = crate::storage::MIGRATIONS.iter().position(|m| m.version == 32).unwrap();
    crate::storage::migrate(&mut conn, &crate::storage::MIGRATIONS[..before], None).unwrap();
    let pid = crate::storage::repo::ensure_default_profile(&conn, "/tmp/p").unwrap();
    let observed = post(&conn, &pid, "111", "naval", "a post");
    let reply = repo::create(&conn, &pid, &observed, None).unwrap();
    let own = own_post(&conn, &pid, "my own post");
    click(&conn, &pid, &reply, TextKind::Reply, "my words");
    click(&conn, &pid, &own, TextKind::Post, "my own post");
    conn.execute_batch("UPDATE publish_attempts SET outcome = 'unknown'; UPDATE reply_drafts SET status = 'unconfirmed'; UPDATE ogc_drafts SET status = 'unconfirmed';").unwrap();

    crate::storage::migrate(&mut conn, crate::storage::MIGRATIONS, None).unwrap();

    assert_eq!((repo::get_view(&conn, &reply).unwrap().status, own_status(&conn, &pid, &own)), ("published".into(), "published".into()));
    for draft in [&reply, &own] {
        assert!(attempts::refusal(&conn, &pid, draft, "other words").unwrap().is_some(), "it does not go out again");
    }
}
