use super::executor::{not_started, PublishEnv};
use super::gate::{approve_bundle, approve_top_level};
use super::outcome::{close_approval, owner_says_not_on_x, owner_says_on_x, recover_interrupted};
use super::queue::PublishQueue;
use super::replay_tests::{own_post, row_of_version_23, Fault, Rig};
use crate::control::NullSink;
use crate::creator::drafts as ogc;
use crate::drafts::attempts::{self, Attempt, Standing, Submission, TextKind};
use crate::drafts::repo::{self, testutil::*};
use crate::publish::actions::Timing;
use rusqlite::{params, Connection};

fn own_status(conn: &Connection, pid: &str, id: &str) -> String {
    ogc::get(conn, pid, id).unwrap().unwrap().status
}

#[tokio::test]
async fn the_owner_decides_and_then_the_text_goes_out_again_or_shows_posted() {
    for action in ["reply", "quote"] {
        let r = Rig::new(action, Fault::ChromeCloses);
        r.click_publish().await;
        r.all_good_again();
        assert_eq!(r.shown().0, "unconfirmed");
        assert!(!r.click_publish().await.ok, "the app does not decide");
        let view = repo::get_view(&r.db.lock().unwrap(), &r.draft).unwrap();
        let unknown = view.unknown_result.unwrap();
        assert_eq!((unknown.draft_id.as_str(), unknown.look_url.as_str()), (r.draft.as_str(), if action == "reply" { "https://x.com/naval/status/111" } else { "https://x.com/me" }));

        owner_says_on_x(&r.db.lock().unwrap(), &r.pid, &r.draft, Some("https://x.com/me/status/9001")).unwrap();
        let v = repo::get_view(&r.db.lock().unwrap(), &r.draft).unwrap();
        assert_eq!((v.status.as_str(), v.published_url.as_deref(), v.unknown_result), ("published", Some("https://x.com/me/status/9001"), None));
        let known = super::repo::known_state(&r.db.lock().unwrap(), &r.pid, "111").unwrap();
        assert!(known.replied || known.quoted, "it counts for the daily limit");
        assert_eq!(r.on_x(), 1);
    }
}

#[tokio::test]
async fn after_an_unknown_result_the_text_of_the_draft_stays_as_it_was_sent() {
    let r = Rig::new("quote", Fault::ChromeCloses);
    r.click_publish().await;
    let db = r.db.lock().unwrap();
    assert!(repo::save_edit(&db, &r.draft, "my better words").is_err());
    assert!(repo::set_actions(&db, &r.draft, &["reply".into()]).is_err());
    owner_says_not_on_x(&db, &r.draft).unwrap();
    repo::save_edit(&db, &r.draft, "my better words").unwrap();
    assert_eq!(repo::get_view(&db, &r.draft).unwrap().edited_text, "my better words");
}

#[tokio::test]
async fn a_text_that_x_refused_goes_out_once_after_the_owner_says_it_is_not_there() {
    let r = Rig::new("quote", Fault::Refused);
    r.click_publish().await;
    assert_eq!(r.shown().0, "unconfirmed");
    r.all_good_again();
    r.page.x.0.lock().unwrap().toast = None;
    owner_says_not_on_x(&r.db.lock().unwrap(), &r.draft).unwrap();
    assert!(owner_says_not_on_x(&r.db.lock().unwrap(), &r.draft).is_err(), "there is nothing more to decide");
    assert!(r.click_publish().await.ok);
    assert_eq!(r.on_x(), 1);
}

#[test]
fn the_link_of_the_original_post_is_not_accepted_as_the_own_post() {
    let r = Rig::new("reply", Fault::None);
    let db = r.db.lock().unwrap();
    click(&db, &r.pid, &r.draft, TextKind::Reply, "my words");
    assert!(owner_says_on_x(&db, &r.pid, &r.draft, Some("https://x.com/naval/status/111")).is_err());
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

fn click(conn: &Connection, pid: &str, draft_id: &str, kind: TextKind, text: &str) -> Attempt {
    attempts::record_click(conn, pid, &submission(draft_id, kind, text), Some("me")).unwrap()
}

fn submission(draft_id: &str, kind: TextKind, text: &str) -> Submission {
    let target = if kind == TextKind::Post { "" } else { "111" };
    Submission { draft_id: draft_id.into(), kind, target_handle: target.into(), target_post_id: target.into(), text: text.into() }
}

#[test]
fn a_crash_is_unknown_after_the_click_and_didnt_post_before_it() {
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
        assert_eq!(v.status, if clicked { "unconfirmed" } else { "failed" });
        assert_eq!(own_status(&conn, &pid, &own), if clicked { "unconfirmed" } else { "failed" });
    }
}

#[test]
fn a_crash_after_the_app_saw_the_post_shows_posted_after_the_start() {
    let (conn, pid) = db();
    acknowledge(&conn);
    let own = own_post(&conn, &pid, "my own post");
    approve_top_level(&conn, &pid, &own, "my own post", &[], 280, false).unwrap();
    let seen = click(&conn, &pid, &own, TextKind::Post, "my own post");
    attempts::mark_on_x(&conn, &seen.id, Some("https://x.com/me/status/7")).unwrap();
    recover_interrupted(&conn).unwrap();
    assert_eq!(own_status(&conn, &pid, &own), "published");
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
fn old_rows_get_a_true_status_at_the_update() {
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
    let paused = reply("failed", Some("reply failed: stopped by the kill switch"), "failed", Some("stopped by the kill switch"));
    let unknown = reply("failed", Some("Not confirmed yet"), "uncertain", Some("Not confirmed yet"));
    let stuck = reply("publishing", None, "pending", None);
    let done = reply("publishing", None, "done", None);
    let waiting = reply("queued_for_publish", None, "pending", None);
    let lost = reply("queued_for_publish", None, "pending", None);
    let queued_unknown = reply("queued_for_publish", None, "uncertain", Some("Not confirmed yet"));
    super::repo::write_audit(&conn, &pid, "reply", Some(&lost), "ref", &[], None, None, false, Some("reply failed: stopped by the kill switch")).unwrap();
    let safe = reply("failed", Some("reply failed: the composer did not open"), "failed", Some("the composer did not open"));
    let own = |status: &str, message: Option<&str>| row_of_version_23(&conn, &pid, "my own post", status, message);
    let own_stuck = own("publishing", None);
    let own_lost = own("failed", Some("timed out: CDP Input.dispatchMouseEvent"));
    let own_safe = own("failed", Some("The compose box did not appear."));
    let own_live = own("published", None);
    let own_reopened = own("draft", None);
    super::repo::write_audit(&conn, &pid, "ogc", Some(&own_reopened), "ref", &[], None, None, false, Some("Not confirmed yet")).unwrap();
    let dropped = reply("discarded", Some("Not confirmed yet"), "uncertain", None);
    let dropped_safe = reply("discarded", None, "pending", None);

    crate::storage::migrate(&mut conn, crate::storage::MIGRATIONS, None).unwrap();
    recover_interrupted(&conn).unwrap();

    let shown = |id: &str| {
        let v = repo::get_view(&conn, id).unwrap();
        (v.status, v.error_message.unwrap_or_default())
    };
    for id in [&paused, &unknown, &stuck, &lost, &queued_unknown] {
        assert_eq!(shown(id).0, "unconfirmed");
    }
    assert_eq!(shown(&done).0, "published");
    assert_eq!(shown(&waiting), ("failed".into(), "The app stopped before anything was posted.".into()));
    assert_eq!(shown(&safe), ("failed".into(), "reply failed: the composer did not open".into()));
    let own_shown = [&own_stuck, &own_lost, &own_safe, &own_live, &own_reopened].map(|id| own_status(&conn, &pid, id));
    assert_eq!(own_shown, ["unconfirmed", "unconfirmed", "failed", "published", "draft"], "the owner already looked on X for the last one");
    assert_eq!([&dropped, &dropped_safe, &own_reopened].map(|id| attempts::standing(&conn, id).unwrap()), [Standing::Unknown, Standing::NotOnX, Standing::NotOnX]);
    assert_eq!(shown(&dropped).0, "discarded");
}
