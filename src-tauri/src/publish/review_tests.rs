use super::actions::Timing;
use super::compose::{execute_top_level, ComposeTiming};
use super::executor::{JobResult, PublishEnv};
use super::fake::own_card;
use super::queue::PublishQueue;
use super::gate::{approve_bundle, approve_top_level};
use super::replay_tests::{compose, own_post, row_of_version_23, Compose, Fault, Rig};
use crate::browser::service::BrowserService;
use crate::control::{KillSwitch, NullSink};
use crate::creator::drafts as ogc;
use crate::drafts::repo::{self, testutil::*};
use crate::util::{format_unix, now_epoch_secs};
use rusqlite::Connection;
use serde_json::Value;
use std::sync::{atomic::Ordering::SeqCst, Mutex};
use std::time::Duration;

const LONG: &str = "Today we open the beta for every team that asked during the last months. Here is what works from day one: shared inbox, fast search, keyboard control, offline mode, export to spreadsheets, audit history and simple roles. We built it because our own support desk lost hours between five different tools, and nobody could say who had answered whom. Pricing stays flat while the beta runs, so you can invite as many colleagues as you like. Next month brings mobile apps, calendar links, better reports plus an open interface for developers who want custom workflows. Tell me which feature would save your company most time, I read each answer myself and will reply before Friday evening with concrete dates.";
const LIVE_STEPS: Timing = Timing { poll_ms: 0, polls: 12, settle_ms: 0 };

async fn run(db: &Mutex<Connection>, pid: &str, a: &super::gate::Approval, page: &Compose) -> JobResult {
    let browser = BrowserService::new(Box::new(page.clone()));
    let kill = KillSwitch::new(false);
    let ms = Duration::from_millis(2);
    let env = PublishEnv { db, browser: &browser, kill: &kill, sink: &NullSink, profile_id: pid, timing: LIVE_STEPS, step_gap_ms: (0, 0), shots_dir: None, vision: None, relaunch: None };
    execute_top_level(&env, a, ComposeTiming { poll: ms, composer_wait: ms * 4, image_wait: ms * 4, video_wait: ms * 4 }).await
}
async fn click(db: &Mutex<Connection>, pid: &str, id: &str, text: &str, page: &Compose) -> Result<JobResult, String> {
    let a = {
        let c = db.lock().unwrap();
        approve_top_level(&c, pid, id, text, &[], 4000, false).map_err(|e| e.to_string())?
    };
    Ok(run(db, pid, &a, page).await)
}
fn st(c: &Connection, pid: &str, id: &str) -> String { ogc::get(c, pid, id).unwrap().unwrap().status }
fn start() -> (Mutex<Connection>, String) { let (c, p) = db(); acknowledge(&c); (Mutex::new(c), p) }
fn age(db: &Mutex<Connection>, secs: i64) { db.lock().unwrap().execute("UPDATE publish_attempts SET clicked_at = ?1", [format_unix(now_epoch_secs() - secs)]).unwrap(); }

async fn refused_then_five_tries(text: &str, feed: Vec<Value>, secs: i64) -> (usize, String) {
    let (db, pid) = start();
    let id = own_post(&db.lock().unwrap(), &pid, text);
    let page = compose(Fault::Refused);
    *page.feed.lock().unwrap() = Some(feed);
    click(&db, &pid, &id, text, &page).await.unwrap();
    age(&db, secs);
    *page.fault.lock().unwrap() = Fault::None;
    for _ in 0..5 { assert!(click(&db, &pid, &id, text, &page).await.is_err(), "only the owner decides"); }
    super::outcome::owner_says_not_on_x(&db.lock().unwrap(), &id).unwrap();
    click(&db, &pid, &id, text, &page).await.unwrap();
    let first = st(&db.lock().unwrap(), &pid, &id);
    (page.posts.load(SeqCst), first)
}
fn old(n: i64) -> Value { own_card(&format!("{n}"), "an older one of mine", now_epoch_secs() - 40 * 86_400 - n) }

#[tokio::test]
async fn a1_new_account_with_three_posts_can_post_again() {
    let r = refused_then_five_tries("my own post", (0..3).map(old).collect(), 3600).await;
    assert_eq!(r.0, 1, "{r:?}");
}
#[tokio::test]
async fn a2_active_account_can_post_again_after_two_weeks() {
    let mut f: Vec<Value> = (0..150).map(|n| own_card(&format!("5{n}"), "something new", now_epoch_secs() - n * 7_000)).collect();
    f.extend((0..20).map(old));
    let r = refused_then_five_tries("my own post", f, 14 * 86_400).await;
    assert_eq!(r.0, 1, "{r:?}");
}
#[tokio::test]
async fn a3_short_text_with_a_later_similar_post_can_post_again() {
    let mut f = vec![own_card("50", "That is a great point, thank you", now_epoch_secs() - 100)];
    f.extend((0..20).map(old));
    let r = refused_then_five_tries("Great point", f, 3600).await;
    assert_eq!(r.0, 1, "{r:?}");
}
#[tokio::test]
async fn a4_emoji_only_can_post_again() {
    let r = refused_then_five_tries("\u{1F525}\u{1F525}", (0..20).map(old).collect(), 3600).await;
    assert_eq!(r.0, 1, "{r:?}");
}
#[tokio::test]
async fn a5_control_normal_account_can_post_again() {
    let r = refused_then_five_tries("my own post", (0..20).map(old).collect(), 3600).await;
    assert_eq!(r.0, 1, "{r:?}");
}

#[tokio::test]
async fn b1_an_answer_by_hand_to_another_post_later_is_not_proof() {
    let r = Rig::new("reply", Fault::Refused);
    r.click_publish().await;
    r.all_good_again();
    { let mut x = r.page.x.0.lock().unwrap(); x.toast = None; x.reply_hidden = true; x.published.push(("555".into(), "my words".into())); }
    assert!(!r.click_publish().await.ok);
    let url = repo::get_view(&r.db.lock().unwrap(), &r.draft).unwrap().published_url;
    let sent = r.on_x() - 1;
    assert!(!(sent == 0 && r.shown().0 == "published"), "sent {sent}, shown {:?}, url {url:?}", r.shown());
}
#[tokio::test]
async fn b2_an_answer_by_hand_five_minutes_before_is_not_proof() {
    let (db, pid) = start();
    let id = own_post(&db.lock().unwrap(), &pid, "Thank you!");
    let page = compose(Fault::Refused);
    let mut f = vec![own_card("555", "Thank you!", now_epoch_secs() - 300)];
    f.extend((0..20).map(old));
    *page.feed.lock().unwrap() = Some(f);
    click(&db, &pid, &id, "Thank you!", &page).await.unwrap();
    assert_eq!(page.posts.load(SeqCst), 0);
    assert_ne!(st(&db.lock().unwrap(), &pid, &id), "published");
}
#[tokio::test]
async fn b3_a_post_by_hand_about_another_version_is_not_proof() {
    let (db, pid) = start();
    let id = own_post(&db.lock().unwrap(), &pid, "We just shipped v3.0");
    let page = compose(Fault::Refused);
    let mut f = vec![own_card("555", "We just shipped v2.9", now_epoch_secs() - 300)];
    f.extend((0..20).map(old));
    *page.feed.lock().unwrap() = Some(f);
    click(&db, &pid, &id, "We just shipped v3.0", &page).await.unwrap();
    assert_ne!(st(&db.lock().unwrap(), &pid, &id), "published");
}

async fn lost_then_again(text: &str, shown: &str) -> usize {
    let (db, pid) = start();
    let id = own_post(&db.lock().unwrap(), &pid, text);
    let page = compose(Fault::ClickAnswerLost);
    *page.shown_as.lock().unwrap() = Some(shown.into());
    click(&db, &pid, &id, text, &page).await.unwrap();
    *page.fault.lock().unwrap() = Fault::None;
    let _ = click(&db, &pid, &id, text, &page).await;
    page.posts.load(SeqCst)
}
#[tokio::test]
async fn c1_information_emoji_in_a_long_post_goes_out_once() {
    let rest = LONG;
    let shown: String = rest.chars().take(277).collect();
    assert_eq!(lost_then_again(&format!("\u{2139}\u{FE0F} {}", rest.trim()), &format!("{shown}\u{2026}")).await, 1);
}
#[tokio::test]
async fn c2_information_emoji_in_a_short_post_goes_out_once() {
    assert_eq!(lost_then_again("\u{2139}\u{FE0F} Maintenance", "Maintenance").await, 1);
}
#[tokio::test]
async fn c3_accents_in_two_forms_go_out_once() {
    assert_eq!(lost_then_again("Cafe\u{301} ge\u{301}nial de\u{301}ja\u{300} pre\u{302}t", "Café génial déjà prêt").await, 1);
}
#[tokio::test]
async fn c4_control_long_post_goes_out_once() {
    let rest = LONG;
    let shown: String = rest.chars().take(277).collect();
    assert_eq!(lost_then_again(rest.trim(), &format!("{shown}\u{2026}")).await, 1);
}

#[tokio::test]
async fn d1_another_x_account_in_the_window_does_not_send_it_again() {
    let (db, pid) = start();
    let id = own_post(&db.lock().unwrap(), &pid, "my own post");
    let page = compose(Fault::ClickAnswerLost);
    page.profile_hidden.store(true, SeqCst);
    click(&db, &pid, &id, "my own post", &page).await.unwrap();
    *page.fault.lock().unwrap() = Fault::None;
    *page.me.lock().unwrap() = "second".into();
    let _ = click(&db, &pid, &id, "my own post", &page).await;
    assert_eq!(page.posts.load(SeqCst), 1);
}

#[tokio::test]
async fn e1_a_text_with_another_number_or_link_can_go_out() {
    let mut bad = 0;
    for (a, b) in [("We just shipped v2.0", "We just shipped v3.0"), ("New episode: https://a.com/1", "New episode: https://a.com/2"), ("Growth is +10% today", "Growth is -10% today")] {
        let (db, pid) = start();
        let (x, y) = { let c = db.lock().unwrap(); (own_post(&c, &pid, a), own_post(&c, &pid, b)) };
        let page = compose(Fault::None);
        assert!(click(&db, &pid, &x, a, &page).await.unwrap().ok);
        age(&db, 90 * 86_400);
        let r = click(&db, &pid, &y, b, &page).await.unwrap();
        println!("E1 {b}: {r:?}");
        bad += usize::from(!r.ok);
    }
    assert_eq!(bad, 0);
}

#[tokio::test]
async fn f1_hold_no_click_when_the_attempt_cannot_be_stored() {
    let (db, pid) = start();
    let id = own_post(&db.lock().unwrap(), &pid, "my own post");
    db.lock().unwrap().execute_batch("CREATE TRIGGER t BEFORE INSERT ON publish_attempts BEGIN SELECT RAISE(ABORT,'disk full'); END").unwrap();
    let page = compose(Fault::None);
    click(&db, &pid, &id, "my own post", &page).await.unwrap();
    assert_eq!((page.posts.load(SeqCst), st(&db.lock().unwrap(), &pid, &id).as_str()), (0, "failed"));
}
#[tokio::test]
async fn f2_a_result_that_cannot_be_stored_has_a_way_out_without_a_restart() {
    let (db, pid) = start();
    let id = own_post(&db.lock().unwrap(), &pid, "my own post");
    let a = approve_top_level(&db.lock().unwrap(), &pid, &id, "my own post", &[], 280, false).unwrap();
    db.lock().unwrap().execute_batch("CREATE TRIGGER t BEFORE UPDATE ON ogc_drafts BEGIN SELECT RAISE(ABORT,'disk full'); END").unwrap();
    let page = compose(Fault::None);
    let r = run(&db, &pid, &a, &page).await;
    let c = db.lock().unwrap();
    c.execute_batch("DROP TRIGGER t").unwrap();
    PublishQueue::new().close_dead_jobs(&c);
    assert_eq!(st(&c, &pid, &id), "published", "the next read repairs it: {r:?}");
}
#[tokio::test]
async fn f3_hold_two_at_the_same_time() {
    let (db, pid) = start();
    let (x, y) = { let c = db.lock().unwrap(); (own_post(&c, &pid, "my own post"), own_post(&c, &pid, "my own post")) };
    let (a, b) = { let c = db.lock().unwrap(); (approve_top_level(&c, &pid, &x, "my own post", &[], 280, false).unwrap(), approve_top_level(&c, &pid, &y, "my own post", &[], 280, false).unwrap()) };
    assert!(approve_top_level(&db.lock().unwrap(), &pid, &x, "my own post", &[], 280, false).is_err());
    let page = compose(Fault::None);
    let browser = BrowserService::new(Box::new(page.clone()));
    let kill = KillSwitch::new(false);
    let env = PublishEnv { db: &db, browser: &browser, kill: &kill, sink: &NullSink, profile_id: &pid, timing: LIVE_STEPS, step_gap_ms: (0, 0), shots_dir: None, vision: None, relaunch: None };
    tokio::join!(execute_top_level(&env, &a, ComposeTiming::default()), execute_top_level(&env, &b, ComposeTiming::default()));
    assert_eq!(page.posts.load(SeqCst), 1);
}
#[tokio::test]
async fn f4_hold_recovery_during_a_publish() {
    let r = Rig::new("quote", Fault::None);
    let a = approve_bundle(&r.db.lock().unwrap(), &r.pid, &r.draft, "my words", false).unwrap();
    super::outcome::recover_interrupted(&r.db.lock().unwrap()).unwrap();
    let b = approve_bundle(&r.db.lock().unwrap(), &r.pid, &r.draft, "my words", false).unwrap();
    r.run(&a).await;
    r.run(&b).await;
    assert_eq!((r.on_x(), r.shown().0.as_str()), (1, "published"));
}

fn old_db(path: &std::path::Path) -> Connection {
    let mut c = Connection::open(path).unwrap();
    crate::storage::apply_pragmas(&c).unwrap();
    crate::storage::migrate(&mut c, &crate::storage::MIGRATIONS[..23], None).unwrap();
    c
}
#[tokio::test]
async fn g1_an_unconfirmed_post_discarded_in_the_old_version_does_not_go_out_again() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("a.db");
    let pid = {
        let c = old_db(&p);
        let pid = crate::storage::repo::ensure_default_profile(&c, "/tmp/p").unwrap();
        acknowledge(&c);
        row_of_version_23(&c, &pid, "my own post", "discarded", Some("Not confirmed yet"));
        pid
    };
    let (c, _) = crate::storage::open(&p, &dir.path().join("b")).unwrap();
    let id = own_post(&c, &pid, "my own post");
    let db = Mutex::new(c);
    let page = compose(Fault::None);
    page.posts.store(1, SeqCst);
    *page.text.lock().unwrap() = "my own post".into();
    let _ = click(&db, &pid, &id, "my own post", &page).await;
    assert_eq!(page.posts.load(SeqCst), 1);
}
#[test]
fn g2_hold_backup_one_time_and_old_app_refuses() {
    let dir = tempfile::tempdir().unwrap();
    let (p, b) = (dir.path().join("a.db"), dir.path().join("b"));
    {
        let c = old_db(&p);
        let pid = crate::storage::repo::ensure_default_profile(&c, "/tmp/p").unwrap();
        for s in ["variant", "draft", "publishing", "published", "failed", "unconfirmed", "discarded"] {
            row_of_version_23(&c, &pid, s, s, None);
        }
        for (i, s) in ["draft", "queued_for_publish", "publishing", "published", "failed", "discarded"].iter().enumerate() {
            let o = post(&c, &pid, &i.to_string(), "naval", "t");
            let d = repo::create(&c, &pid, &o, None).unwrap();
            c.execute("UPDATE reply_drafts SET status=?2, edited_text=?2 WHERE id=?1", [&d, *s]).unwrap();
        }
    }
    let n = |c: &Connection| c.query_row("SELECT COUNT(*) FROM publish_attempts", [], |r| r.get::<_, i64>(0)).unwrap();
    let (c, r) = crate::storage::open(&p, &b).unwrap();
    assert_eq!(r.applied, (24..=crate::storage::latest_version()).collect::<Vec<_>>());
    assert!(r.backup_path.unwrap().exists());
    let first = n(&c);
    drop(c);
    let (c, r) = crate::storage::open(&p, &b).unwrap();
    assert!(r.applied.is_empty() && r.backup_path.is_none());
    assert_eq!(n(&c), first);
    drop(c);
    let mut c = Connection::open(&p).unwrap();
    let e = crate::storage::migrate(&mut c, &crate::storage::MIGRATIONS[..23], None).unwrap_err().to_string();
    println!("rows {first}; old app: {e}");
    assert!(e.contains("refusing"));
}

#[tokio::test]
async fn h1_a_like_that_was_not_done_is_shown_next_to_posted() {
    let r = Rig::new("reply", Fault::None);
    repo::set_actions(&r.db.lock().unwrap(), &r.draft, &["like".to_string(), "reply".to_string()]).unwrap();
    *r.page.fault.lock().unwrap() = Fault::ChromeCloses;
    r.click_publish().await;
    let db = r.db.lock().unwrap();
    repo::upsert_step(&db, &r.draft, crate::drafts::bundle::ActionKind::Like, "failed", Some("no button")).unwrap();
    super::outcome::owner_says_on_x(&db, &r.pid, &r.draft, None).unwrap();
    let v = repo::get_view(&db, &r.draft).unwrap();
    assert_eq!((v.status.as_str(), v.error_message.as_deref()), ("published", Some("Not done: like.")));
}

#[tokio::test]
async fn a_failed_own_post_stays_in_the_list_when_its_text_changes() {
    let (db, pid) = start();
    let c = db.lock().unwrap();
    let id = own_post(&c, &pid, "my own post");
    ogc::mark_failed(&c, &pid, &id, "The X window is not open.", false).unwrap();
    ogc::update_text(&c, &pid, &id, "my better post", None).unwrap();
    let list = super::needs_answer::list(&c, &pid).unwrap();
    assert_eq!(list.iter().map(|i| (i.text.as_str(), i.status.as_str())).collect::<Vec<_>>(), [("my better post", "failed")]);
    assert!(approve_top_level(&c, &pid, &id, "my better post", &[], 280, false).is_ok());
}

#[tokio::test]
async fn the_list_has_the_media_that_goes_out() {
    let dir = tempfile::tempdir().unwrap();
    let image = dir.path().join("chart.png");
    std::fs::write(&image, b"png").unwrap();
    let (db, pid) = start();
    let c = db.lock().unwrap();
    let id = own_post(&c, &pid, "my own post");
    ogc::set_media(&c, &pid, &id, std::slice::from_ref(&image)).unwrap();
    ogc::mark_failed(&c, &pid, &id, "The X window is not open.", false).unwrap();
    assert_eq!(super::needs_answer::list(&c, &pid).unwrap()[0].media_paths, [image.display().to_string()]);
}
