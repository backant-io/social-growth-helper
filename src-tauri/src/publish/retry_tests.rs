use super::attempts::{self, Submission, TextKind};
use super::executor::{not_started, PublishEnv};
use super::gate::{approve_bundle, approve_top_level};
use super::outcome::{close_approval, recover_interrupted};
use super::pacing;
use super::queue::PublishQueue;
use super::replay_tests::{compose, own_post, publish_own, Fault, Rig};
use crate::control::NullSink;
use crate::creator::drafts as ogc;
use crate::drafts::repo::{self, testutil::*};
use crate::publish::actions::Timing;
use rusqlite::{params, Connection};
use std::sync::atomic::Ordering::SeqCst;
use std::sync::Mutex;

fn own_status(conn: &Connection, pid: &str, id: &str) -> String {
    ogc::get(conn, pid, id).unwrap().unwrap().status
}

#[tokio::test]
async fn post_again_finds_the_own_post_that_is_on_x_and_shows_posted() {
    let (conn, pid) = db();
    acknowledge(&conn);
    let id = own_post(&conn, &pid, "my own post");
    let db = Mutex::new(conn);
    let page = compose(Fault::ClickAnswerLost);
    page.profile_hidden.store(true, SeqCst);
    publish_own(&db, &pid, &id, &page).await.unwrap();
    assert_eq!(own_status(&db.lock().unwrap(), &pid, &id), "unconfirmed");
    page.profile_hidden.store(false, SeqCst);
    ogc::reopen(&db.lock().unwrap(), &pid, &id).unwrap();
    publish_own(&db, &pid, &id, &page).await.unwrap();
    assert_eq!(page.posts.load(SeqCst), 1);
    let d = ogc::get(&db.lock().unwrap(), &pid, &id).unwrap().unwrap();
    assert_eq!((d.status.as_str(), d.published_url.as_deref()), ("published", Some("https://x.com/me/status/700")));
}

#[tokio::test]
async fn a_text_that_the_owner_changed_after_an_unknown_result_does_not_go_out_as_a_second_post() {
    let r = Rig::new("quote", Fault::ChromeCloses);
    r.click_publish().await;
    r.all_good_again();
    {
        let db = r.db.lock().unwrap();
        repo::save_edit(&db, &r.draft, "my better words").unwrap();
    }
    let a = approve_bundle(&r.db.lock().unwrap(), &r.pid, &r.draft, "my better words", false).unwrap();
    r.run(&a).await;
    assert_eq!(r.on_x(), 1);
    let v = repo::get_view(&r.db.lock().unwrap(), &r.draft).unwrap();
    assert_eq!((v.status.as_str(), v.edited_text.as_str()), ("published", "my words"), "the app shows the text that is on X");
}

#[tokio::test]
async fn when_the_app_cannot_look_it_does_not_post_and_still_asks() {
    for action in ["reply", "quote"] {
        let r = Rig::new(action, Fault::ChromeCloses);
        r.click_publish().await;
        r.all_good_again();
        {
            let mut x = r.page.x.0.lock().unwrap();
            x.hide_profile = true;
            x.reply_hidden = true;
        }
        r.click_publish().await;
        assert_eq!(r.on_x(), 1);
        assert_eq!(r.shown(), ("failed".into(), "Not confirmed yet".into()));
    }
}

#[tokio::test]
async fn a_reply_that_x_hides_below_a_busy_post_is_found_on_the_profile() {
    let r = Rig::new("reply", Fault::ChromeCloses);
    r.click_publish().await;
    r.all_good_again();
    r.page.x.0.lock().unwrap().reply_hidden = true;
    assert!(r.click_publish().await.ok);
    assert_eq!(r.on_x(), 1);
}

#[tokio::test]
async fn a_text_that_x_refused_goes_out_once_on_the_next_try() {
    let r = Rig::new("quote", Fault::Refused);
    r.click_publish().await;
    assert_eq!(r.shown(), ("failed".into(), "Not confirmed yet".into()));
    r.all_good_again();
    r.page.x.0.lock().unwrap().toast = None;
    assert!(r.click_publish().await.ok);
    assert_eq!(r.on_x(), 1);
}

#[tokio::test]
async fn a_daily_limit_does_not_turn_an_unknown_result_into_didnt_post() {
    let r = Rig::new("reply", Fault::ChromeCloses);
    r.click_publish().await;
    r.all_good_again();
    {
        let db = r.db.lock().unwrap();
        super::repo::record_event(&db, &r.pid, "other", "reply", "publish", true).unwrap();
        pacing::set(&db, &pacing::PacingConfig { enabled: true, reply: 1, ..Default::default() }).unwrap();
    }
    assert!(r.click_publish().await.ok, "the app only looks, so the limit does not stop it");
    assert_eq!((r.on_x(), r.shown().0.as_str()), (1, "published"));
}

#[tokio::test]
async fn the_same_text_in_a_new_draft_waits_until_the_first_result_is_known() {
    let (conn, pid) = db();
    acknowledge(&conn);
    let (first, second) = (own_post(&conn, &pid, "my own post"), own_post(&conn, &pid, "my own post"));
    attempts::record_click(&conn, &pid, &submission(&first, TextKind::Post, "my own post")).unwrap();
    ogc::mark_failed(&conn, &pid, &first, "Not confirmed yet", true).unwrap();
    ogc::discard(&conn, &pid, &first).unwrap();
    let db = Mutex::new(conn);
    let page = compose(Fault::None);
    page.posts.store(1, SeqCst);
    *page.text.lock().unwrap() = "my own post".into();
    let second_try = publish_own(&db, &pid, &second, &page).await.unwrap();
    assert_eq!(page.posts.load(SeqCst), 1);
    assert!(second_try.message.unwrap().contains("already posted"));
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
        approve_top_level(&conn, &pid, &own, "my own post", 280, false).unwrap();
        if clicked {
            attempts::record_click(&conn, &pid, &submission(&reply, TextKind::Reply, "my words")).unwrap();
            attempts::record_click(&conn, &pid, &submission(&own, TextKind::Post, "my own post")).unwrap();
        }
        recover_interrupted(&conn).unwrap();
        let v = repo::get_view(&conn, &reply).unwrap();
        assert_eq!(v.status, "failed");
        assert_eq!(v.error_message.as_deref() == Some("Not confirmed yet"), clicked);
        assert_eq!(own_status(&conn, &pid, &own), if clicked { "unconfirmed" } else { "failed" });
    }
}

#[test]
fn a_crash_after_the_app_saw_the_post_shows_posted_after_the_start() {
    let (conn, pid) = db();
    acknowledge(&conn);
    let own = own_post(&conn, &pid, "my own post");
    approve_top_level(&conn, &pid, &own, "my own post", 280, false).unwrap();
    let seen = attempts::record_click(&conn, &pid, &submission(&own, TextKind::Post, "my own post")).unwrap();
    attempts::mark_on_x(&conn, &pid, &seen, &own, Some("https://x.com/me/status/7")).unwrap();
    recover_interrupted(&conn).unwrap();
    assert_eq!(own_status(&conn, &pid, &own), "published");
}

#[test]
fn chrome_that_does_not_start_in_the_queue_worker_leaves_a_draft_that_can_be_tried_again() {
    let r = Rig::new("reply", Fault::None);
    let own = own_post(&r.db.lock().unwrap(), &r.pid, "my own post");
    let (a, b) = {
        let db = r.db.lock().unwrap();
        (approve_bundle(&db, &r.pid, &r.draft, "my words", false).unwrap(), approve_top_level(&db, &r.pid, &own, "my own post", 280, false).unwrap())
    };
    let env = PublishEnv { db: &r.db, browser: &r.browser, kill: &r.page.kill, sink: &NullSink, profile_id: &r.pid, timing: Timing::INSTANT, step_gap_ms: (0, 0), shots_dir: None, vision: None };
    for approval in [&a, &b] {
        assert!(!not_started(&env, approval, "no Chrome").ok);
    }
    let db = r.db.lock().unwrap();
    approve_bundle(&db, &r.pid, &r.draft, "my words", false).unwrap();
    approve_top_level(&db, &r.pid, &own, "my own post", 280, false).unwrap();
}

#[test]
fn a_stopped_worker_gives_the_approval_back() {
    let r = Rig::new("reply", Fault::None);
    let db = r.db.lock().unwrap();
    let a = approve_bundle(&db, &r.pid, &r.draft, "my words", false).unwrap();
    let queue = PublishQueue::new();
    drop(queue.take_receiver());
    let unsent = queue.submit(a).unwrap_err();
    assert_eq!(queue.pending(), 0);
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
    let own = |status: &str, message: Option<&str>| {
        let id = own_post(&conn, &pid, "my own post");
        conn.execute("UPDATE ogc_drafts SET status = ?2, error_message = ?3 WHERE id = ?1", params![id, status, message]).unwrap();
        id
    };
    let own_stuck = own("publishing", None);
    let own_lost = own("failed", Some("timed out: CDP Input.dispatchMouseEvent"));
    let own_safe = own("failed", Some("The compose box did not appear."));
    let own_live = own("published", None);

    crate::storage::migrate(&mut conn, crate::storage::MIGRATIONS, None).unwrap();
    recover_interrupted(&conn).unwrap();

    let shown = |id: &str| {
        let v = repo::get_view(&conn, id).unwrap();
        (v.status, v.error_message.unwrap_or_default())
    };
    for id in [&paused, &unknown, &stuck, &lost, &queued_unknown] {
        assert_eq!(shown(id), ("failed".into(), "Not confirmed yet".into()));
    }
    assert_eq!(shown(&done).0, "published");
    assert_eq!(shown(&waiting), ("failed".into(), "The app closed before anything was posted.".into()));
    assert_eq!(shown(&safe), ("failed".into(), "reply failed: the composer did not open".into()));
    let own_shown = [&own_stuck, &own_lost, &own_safe, &own_live].map(|id| own_status(&conn, &pid, id));
    assert_eq!(own_shown, ["unconfirmed", "unconfirmed", "failed", "published"]);
}
