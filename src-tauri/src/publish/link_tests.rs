use super::actions::Timing;
use super::compose::{execute_top_level, ComposeTiming};
use super::executor::PublishEnv;
use super::reconfirm::{is_needed, missing_links, open_drafts};
use super::fake::own_card;
use super::replay_tests::{compose, own_post, publish_own, Compose, Fault, Rig};
use crate::browser::mock::MockDriver;
use crate::browser::service::BrowserService;
use crate::browser::{BrowserDriver, ChromeLaunchConfig};
use crate::control::{KillSwitch, NullSink};
use crate::creator::drafts as ogc;
use crate::drafts::attempts::{self, Submission, TextKind};
use crate::drafts::repo::{self, testutil::*};
use crate::phase3::Phase3;
use crate::util::{format_unix, now_epoch_secs};
use rusqlite::Connection;
use serde_json::json;
use std::sync::atomic::Ordering::SeqCst;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const SENT: &str = "Your post was sent.";

impl Rig {
    fn link(&self) -> Option<String> {
        repo::get_view(&self.db.lock().unwrap(), &self.draft).unwrap().published_url
    }

    async fn look_later(&self) -> Vec<String> {
        missing_links(&self.db, &self.page.x.service(), &KillSwitch::new(false), &self.pid, Timing::INSTANT, &Phase3::new(false).try_search_turn().unwrap()).await.unwrap()
    }
}

#[tokio::test]
async fn a_message_without_a_link_is_not_the_end_of_the_search() {
    for action in ["reply", "quote"] {
        let r = Rig::new(action, Fault::None);
        r.page.x.0.lock().unwrap().toast = Some(SENT.into());
        assert!(r.click_publish().await.ok);
        assert_eq!(r.link().as_deref(), Some("https://x.com/me/status/9001"), "{action}: X shows it after the page loads again");
    }
}

#[tokio::test]
async fn a_reply_that_x_shows_late_gets_its_link_later_and_analytics_can_follow_it() {
    let r = Rig::new("reply", Fault::None);
    r.page.x.0.lock().unwrap().toast = Some(SENT.into());
    r.page.x.0.lock().unwrap().reply_hidden = true;
    assert!(r.click_publish().await.ok, "the message of X is proof");
    assert_eq!((r.shown().0.as_str(), r.link()), ("published", None));
    assert!(is_needed(&r.db.lock().unwrap(), &r.pid).unwrap());

    assert_eq!(r.look_later().await, Vec::<String>::new());
    assert_eq!(r.link(), None);

    r.page.x.0.lock().unwrap().on_replies_tab = true;
    assert_eq!(r.look_later().await, vec![r.draft.clone()]);
    assert_eq!(r.link().as_deref(), Some("https://x.com/me/status/9001"));
    let post_id: String = r.db.lock().unwrap().query_row("SELECT published_post_id FROM reply_drafts WHERE id = ?1", [&r.draft], |row| row.get(0)).unwrap();
    assert_eq!(post_id, "9001");
    assert!(!is_needed(&r.db.lock().unwrap(), &r.pid).unwrap(), "the search ends");
    assert_eq!(r.on_x(), 1);
}

#[tokio::test]
async fn an_older_reply_with_the_same_words_does_not_give_its_link() {
    let r = Rig::new("reply", Fault::None);
    r.page.x.0.lock().unwrap().toast = Some(SENT.into());
    r.page.x.0.lock().unwrap().reply_hidden = true;
    assert!(r.click_publish().await.ok);
    {
        let mut x = r.page.x.0.lock().unwrap();
        x.on_replies_tab = true;
        x.reply_clock_behind = true;
    }
    assert_eq!(r.look_later().await, Vec::<String>::new());
}

fn posted_without_a_link(db: &Mutex<Connection>, pid: &str, submission: &Submission, secs_ago: i64) -> attempts::Attempt {
    let conn = db.lock().unwrap();
    let attempt = attempts::record_click(&conn, pid, submission, Some("me")).unwrap();
    attempts::mark_on_x(&conn, &attempt.id, None).unwrap();
    conn.execute("UPDATE publish_attempts SET clicked_at = ?2 WHERE id = ?1", [&attempt.id, &format_unix(attempt.clicked_at - secs_ago)]).unwrap();
    if submission.kind == TextKind::Post {
        ogc::mark_published(&conn, pid, &submission.draft_id, None).unwrap();
    }
    attempt
}

const DAY: i64 = 86_400;

async fn time_of_a_click_during<T>(p3: &Phase3, search: impl std::future::Future<Output = T>) -> (T, Duration) {
    tokio::join!(search, async {
        let click = Instant::now();
        drop(p3.wait_for_publish_turn().await);
        click.elapsed()
    })
}

#[tokio::test]
async fn a_click_on_publish_does_not_wait_for_the_search_of_links() {
    let (db, pid) = start();
    let sent = |n: usize| Submission { draft_id: format!("d{n}"), kind: TextKind::Reply, target_handle: "naval".into(), target_post_id: format!("11{n}"), text: format!("answer {n}") };
    for n in 0..4 {
        posted_without_a_link(&db, &pid, &sent(n), 60);
    }
    let (page, p3) = (compose(Fault::None), Phase3::new(false));
    let browser = BrowserService::new(Box::new(page));
    let search = async {
        let turn = p3.try_search_turn().unwrap();
        missing_links(&db, &browser, &p3.kill, &pid, Timing::LIVE, &turn).await.unwrap()
    };
    let (found, waited) = time_of_a_click_during(&p3, search).await;
    assert_eq!(found, Vec::<String>::new());
    assert!(waited < Duration::from_millis(500), "the click waited for {waited:?}");
    assert!(p3.try_search_turn().is_some(), "the search can start again after the click");
}

#[tokio::test]
async fn a_click_on_publish_does_not_wait_for_the_search_of_unconfirmed_posts() {
    let r = Rig::new("reply", Fault::None);
    r.page.x.0.lock().unwrap().reply_hidden = true;
    assert!(!r.click_publish().await.ok);
    assert_eq!(r.shown().0, "unconfirmed");
    let (browser, p3) = (r.page.x.service(), Phase3::new(false));
    let search = async {
        let turn = p3.try_search_turn().unwrap();
        super::reconfirm::open_drafts(&r.db, &browser, &p3.kill, &r.pid, Timing::LIVE, None, &turn).await.unwrap()
    };
    let (confirmed, waited) = time_of_a_click_during(&p3, search).await;
    assert_eq!(confirmed, Vec::<String>::new());
    assert!(waited < Duration::from_millis(500), "the click waited for {waited:?}");
}

fn good_morning(draft_id: &str) -> Submission {
    Submission { draft_id: draft_id.into(), kind: TextKind::Post, target_handle: String::new(), target_post_id: String::new(), text: "Good morning".into() }
}

#[tokio::test]
async fn two_posts_with_the_same_words_get_their_own_links() {
    let (db, pid) = start();
    let [old, new] = ["Good morning"; 2].map(|text| own_post(&db.lock().unwrap(), &pid, text));
    posted_without_a_link(&db, &pid, &good_morning(&old), 3 * DAY);
    let second = posted_without_a_link(&db, &pid, &good_morning(&new), 0);
    super::outcome::store_link(&db.lock().unwrap(), &pid, &second, "https://x.com/me/status/900").unwrap();
    let link = |id: &str| ogc::get(&db.lock().unwrap(), &pid, id).unwrap().unwrap().published_url;

    let page = compose(Fault::None);
    let now = now_epoch_secs();
    let today = own_card("900", "Good morning", now);
    *page.feed.lock().unwrap() = Some(vec![today.clone()]);
    assert_eq!(look_later(&db, &pid, &page).await, Vec::<String>::new());
    assert_eq!(link(&old), None);

    *page.feed.lock().unwrap() = Some(vec![today, own_card("500", "Good morning", now - 3 * DAY + 2)]);
    assert_eq!(look_later(&db, &pid, &page).await, vec![old.clone()]);
    assert_eq!((link(&old).as_deref(), link(&new).as_deref()), (Some("https://x.com/me/status/500"), Some("https://x.com/me/status/900")));
}

#[tokio::test]
async fn a_link_that_a_different_attempt_has_is_not_used_again() {
    let (db, pid) = start();
    let id = own_post(&db.lock().unwrap(), &pid, "Good morning");
    let attempt = posted_without_a_link(&db, &pid, &good_morning(&id), 0);
    db.lock()
        .unwrap()
        .execute(
            "INSERT INTO publish_attempts (id, profile_id, draft_id, kind, target_handle, target_post_id, body, account, clicked_at, outcome, url)
             VALUES ('b', ?1, 'from-an-import', 'post', '', '', 'Good morning', 'me', ?2, 'on_x', 'https://x.com/i/status/900')",
            [&pid, &format_unix(attempt.clicked_at)],
        )
        .unwrap();
    let page = compose(Fault::None);
    *page.feed.lock().unwrap() = Some(vec![own_card("900", "Good morning", now_epoch_secs())]);
    assert_eq!(look_later(&db, &pid, &page).await, Vec::<String>::new());
}

#[tokio::test]
async fn the_same_reply_by_hand_two_days_later_does_not_give_its_link() {
    let r = Rig::new("reply", Fault::None);
    r.page.x.0.lock().unwrap().toast = Some(SENT.into());
    r.page.x.0.lock().unwrap().reply_hidden = true;
    assert!(r.click_publish().await.ok);
    r.db.lock().unwrap().execute("UPDATE publish_attempts SET clicked_at = ?1", [&format_unix(now_epoch_secs() - 2 * DAY)]).unwrap();
    r.page.x.0.lock().unwrap().on_replies_tab = true;
    assert_eq!(r.look_later().await, Vec::<String>::new());
    assert_eq!(r.link(), None);
}

fn start() -> (Mutex<Connection>, String) {
    let (conn, pid) = db();
    acknowledge(&conn);
    (Mutex::new(conn), pid)
}

async fn look_later(db: &Mutex<Connection>, pid: &str, page: &Compose) -> Vec<String> {
    missing_links(db, &BrowserService::new(Box::new(page.clone())), &KillSwitch::new(false), pid, Timing::INSTANT, &Phase3::new(false).try_search_turn().unwrap()).await.unwrap()
}

#[tokio::test]
async fn an_own_post_gets_its_link_later_and_its_first_hour_starts() {
    let (db, pid) = start();
    let id = own_post(&db.lock().unwrap(), &pid, "my own post");
    let page = compose(Fault::None);
    *page.toast.lock().unwrap() = Some(SENT.into());
    page.profile_hidden.store(true, SeqCst);
    assert!(publish_own(&db, &pid, &id, &page).await.unwrap().ok);
    let link = || ogc::get(&db.lock().unwrap(), &pid, &id).unwrap().unwrap().published_url;
    assert_eq!(link(), None);

    page.profile_hidden.store(false, SeqCst);
    assert_eq!(look_later(&db, &pid, &page).await, vec![id.clone()]);
    assert_eq!(link().as_deref(), Some("https://x.com/me/status/700"));
    let watched: i64 = db.lock().unwrap().query_row("SELECT COUNT(*) FROM own_watched_posts WHERE platform_post_id = '700'", [], |r| r.get(0)).unwrap();
    assert_eq!(watched, 1);
    assert_eq!(page.posts.load(SeqCst), 1);
}

#[tokio::test]
async fn an_own_post_that_quotes_a_post_by_its_link_is_posted_one_time_with_a_link() {
    let (db, pid) = start();
    let text = "This is the best answer https://x.com/naval/status/111";
    let id = own_post(&db.lock().unwrap(), &pid, text);
    let page = compose(Fault::None);
    *page.shown_as.lock().unwrap() = Some("This is the best answer".into());
    let approval = super::gate::approve_top_level(&db.lock().unwrap(), &pid, &id, text, &[], 280, false).unwrap();
    let browser = BrowserService::new(Box::new(page.clone()));
    let kill = KillSwitch::new(false);
    let env = PublishEnv { db: &db, browser: &browser, kill: &kill, sink: &NullSink, profile_id: &pid, timing: Timing::INSTANT, step_gap_ms: (0, 0), shots_dir: None, vision: None, relaunch: None };
    assert!(execute_top_level(&env, &approval, ComposeTiming::default()).await.ok);
    let shown = ogc::get(&db.lock().unwrap(), &pid, &id).unwrap().unwrap();
    assert_eq!((shown.status.as_str(), shown.published_url.as_deref()), ("published", Some("https://x.com/me/status/700")));
    assert_eq!(page.posts.load(SeqCst), 1);
}

fn my_thanks(draft_id: &str) -> Submission {
    Submission { draft_id: draft_id.into(), kind: TextKind::Reply, target_handle: "naval".into(), target_post_id: "111".into(), text: "Thanks!".into() }
}

async fn post_page(logged_in: Option<&'static str>, author: &'static str) -> BrowserService {
    let now = now_epoch_secs();
    let mut page = MockDriver::new().with_eval_fn(move |_| {
        json!({ "path": "/naval/status/111", "me": logged_in, "cards": [
            { "id": "111", "handle": "naval", "text": "a post", "at": now - 100 },
            { "id": "666", "handle": author, "text": "Thanks!", "at": now + 1 }
        ] })
    });
    let config = ChromeLaunchConfig { binary_path: "chrome".into(), profile_dir: "profile".into(), start_url: "about:blank".into(), width: 560, height: 900, invisible: true };
    page.launch(config).await.unwrap();
    BrowserService::new(Box::new(page))
}

#[tokio::test]
async fn the_later_search_takes_only_a_post_of_the_known_own_account() {
    for (sent_by, logged_in, author, expected) in [
        (Some("me"), Some("Me"), "me", Some("https://x.com/me/status/666")),
        (Some("me"), Some("me"), "stranger", None),
        (None, Some("me"), "stranger", None),
        (None, None, "stranger", None),
        (None, Some("me"), "me", None),
        (Some("me"), None, "me", None),
        (Some("me"), Some("other"), "me", None),
    ] {
        let (db, pid) = start();
        let attempt = posted_without_a_link(&db, &pid, &my_thanks("d1"), 0);
        db.lock().unwrap().execute("UPDATE publish_attempts SET account = ?1", [sent_by]).unwrap();
        let p3 = Phase3::new(false);
        missing_links(&db, &post_page(logged_in, author).await, &p3.kill, &pid, Timing::INSTANT, &p3.try_search_turn().unwrap()).await.unwrap();
        let attempts::Standing::OnX(stored) = attempts::standing(&db.lock().unwrap(), &attempt.submission.draft_id).unwrap() else { panic!("the reply is on X") };
        assert_eq!(stored.url.as_deref(), expected, "sent by {sent_by:?}, logged in {logged_in:?}, author {author}");
    }
}

#[tokio::test]
async fn the_later_look_at_an_unconfirmed_reply_does_not_take_the_reply_of_a_stranger() {
    for (sent_by, logged_in, author, expected) in [(Some("me"), Some("me"), "me", "published"), (None, Some("me"), "stranger", "unconfirmed"), (None, None, "stranger", "unconfirmed"), (Some("me"), None, "me", "unconfirmed")] {
        let (db, pid) = start();
        let draft = {
            let conn = db.lock().unwrap();
            let observed = post(&conn, &pid, "111", "naval", "a post");
            let draft = repo::create(&conn, &pid, &observed, None).unwrap();
            repo::save_edit(&conn, &draft, "Thanks!").unwrap();
            attempts::record_click(&conn, &pid, &my_thanks(&draft), sent_by).unwrap();
            repo::set_status(&conn, &draft, "unconfirmed", None).unwrap();
            draft
        };
        let p3 = Phase3::new(false);
        open_drafts(&db, &post_page(logged_in, author).await, &p3.kill, &pid, Timing::INSTANT, None, &p3.try_search_turn().unwrap()).await.unwrap();
        assert_eq!(repo::get_view(&db.lock().unwrap(), &draft).unwrap().status, expected, "sent by {sent_by:?}, logged in {logged_in:?}, author {author}");
    }
}
