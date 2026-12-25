use super::actions::Timing;
use super::compose::{execute_top_level, ComposeTiming};
use super::executor::PublishEnv;
use super::reconfirm::{is_needed, missing_links};
use super::replay_tests::{compose, own_post, publish_own, Compose, Fault, Rig};
use crate::browser::service::BrowserService;
use crate::control::{KillSwitch, NullSink};
use crate::creator::drafts as ogc;
use crate::drafts::repo::{self, testutil::*};
use rusqlite::Connection;
use std::sync::atomic::Ordering::SeqCst;
use std::sync::Mutex;

const SENT: &str = "Your post was sent.";

impl Rig {
    fn link(&self) -> Option<String> {
        repo::get_view(&self.db.lock().unwrap(), &self.draft).unwrap().published_url
    }

    async fn look_later(&self) -> Vec<String> {
        missing_links(&self.db, &self.page.x.service(), &KillSwitch::new(false), &self.pid, Timing::INSTANT).await.unwrap()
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

fn start() -> (Mutex<Connection>, String) {
    let (conn, pid) = db();
    acknowledge(&conn);
    (Mutex::new(conn), pid)
}

async fn look_later(db: &Mutex<Connection>, pid: &str, page: &Compose) -> Vec<String> {
    missing_links(db, &BrowserService::new(Box::new(page.clone())), &KillSwitch::new(false), pid, Timing::INSTANT).await.unwrap()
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
    let approval = super::gate::approve_top_level(&db.lock().unwrap(), &pid, &id, text, 280, false).unwrap();
    let browser = BrowserService::new(Box::new(page.clone()));
    let kill = KillSwitch::new(false);
    let env = PublishEnv { db: &db, browser: &browser, kill: &kill, sink: &NullSink, profile_id: &pid, timing: Timing::INSTANT, step_gap_ms: (0, 0), shots_dir: None, vision: None, relaunch: None };
    assert!(execute_top_level(&env, &approval, ComposeTiming::default()).await.ok);
    let shown = ogc::get(&db.lock().unwrap(), &pid, &id).unwrap().unwrap();
    assert_eq!((shown.status.as_str(), shown.published_url.as_deref()), ("published", Some("https://x.com/me/status/700")));
    assert_eq!(page.posts.load(SeqCst), 1);
}
