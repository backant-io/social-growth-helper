use super::actions::Timing;
use super::attempts;
use super::compose::{execute_top_level, ComposeTiming};
use super::executor::PublishEnv;
use super::fake::own_card;
use super::gate::{approve_bundle, approve_top_level};
use super::replay_tests::{compose, own_post, publish_own, Fault, Rig};
use crate::browser::service::BrowserService;
use crate::control::{KillSwitch, NullSink};
use crate::creator::drafts as ogc;
use crate::drafts::repo::{self, testutil::*};
use crate::util::{format_unix, now_epoch_secs};
use std::sync::atomic::Ordering::SeqCst;
use std::sync::Mutex;

fn second_draft(r: &Rig, target: &str, action: &str) -> String {
    let db = r.db.lock().unwrap();
    let observed = super::repo::ensure_observed(&db, &r.pid, "bob", target).unwrap();
    let d = repo::create(&db, &r.pid, &observed, None).unwrap();
    repo::save_edit(&db, &d, "my words").unwrap();
    repo::set_actions(&db, &d, &[action.to_string()]).unwrap();
    d
}

#[tokio::test]
async fn two_drafts_with_the_same_text_in_the_queue_go_out_once() {
    for (action, target) in [("quote", "111"), ("reply", "111"), ("quote", "222"), ("reply", "222")] {
        let r = Rig::new(action, Fault::None);
        let other = second_draft(&r, target, action);
        let (first, second) = {
            let db = r.db.lock().unwrap();
            (approve_bundle(&db, &r.pid, &r.draft, "my words", false).unwrap(), approve_bundle(&db, &r.pid, &other, "my words", false).unwrap())
        };
        assert!(r.run(&first).await.ok);
        let result = r.run(&second).await;
        assert_eq!(r.on_x(), 1, "{action} {target}");
        assert!(!result.ok, "{action} {target}: the text of the first draft is not proof for the second one");
    }
}

#[tokio::test]
async fn two_own_posts_with_the_same_text_in_the_queue_go_out_once() {
    let (conn, pid) = db();
    acknowledge(&conn);
    let approvals = ["a", "b"].map(|_| {
        let id = own_post(&conn, &pid, "my own post");
        approve_top_level(&conn, &pid, &id, "my own post", 280, false).unwrap()
    });
    let db = Mutex::new(conn);
    let page = compose(Fault::None);
    let browser = BrowserService::new(Box::new(page.clone()));
    let kill = KillSwitch::new(false);
    let env = PublishEnv { db: &db, browser: &browser, kill: &kill, sink: &NullSink, profile_id: &pid, timing: Timing::INSTANT, step_gap_ms: (0, 0), shots_dir: None, vision: None };
    for a in &approvals {
        execute_top_level(&env, a, ComposeTiming::default()).await;
    }
    assert_eq!(page.posts.load(SeqCst), 1);
}

#[tokio::test]
async fn a_new_draft_days_later_finds_the_unknown_post_and_gives_the_first_draft_its_result() {
    let (conn, pid) = db();
    acknowledge(&conn);
    let first = own_post(&conn, &pid, "my own post");
    let db = Mutex::new(conn);
    let page = compose(Fault::ClickAnswerLost);
    page.profile_hidden.store(true, SeqCst);
    publish_own(&db, &pid, &first, &page).await.unwrap();
    page.profile_hidden.store(false, SeqCst);
    let second = {
        let conn = db.lock().unwrap();
        conn.execute("UPDATE publish_attempts SET clicked_at = ?1", [format_unix(now_epoch_secs() - 200_000)]).unwrap();
        own_post(&conn, &pid, "My own  post")
    };
    {
        let conn = db.lock().unwrap();
        assert!(matches!(attempts::standing(&conn, &first).unwrap(), attempts::Standing::Unknown));
    }
    let a = approve_top_level(&db.lock().unwrap(), &pid, &second, "My own  post", 280, false).unwrap();
    let browser = BrowserService::new(Box::new(page.clone()));
    let kill = KillSwitch::new(false);
    let env = PublishEnv { db: &db, browser: &browser, kill: &kill, sink: &NullSink, profile_id: &pid, timing: Timing::INSTANT, step_gap_ms: (0, 0), shots_dir: None, vision: None };
    execute_top_level(&env, &a, ComposeTiming::default()).await;
    assert_eq!(page.posts.load(SeqCst), 1);
    assert_eq!(ogc::get(&db.lock().unwrap(), &pid, &first).unwrap().unwrap().status, "published");
}

#[tokio::test]
async fn an_old_post_above_a_new_answer_does_not_end_the_search() {
    let r = Rig::new("reply", Fault::ChromeCloses);
    r.click_publish().await;
    r.all_good_again();
    {
        let mut x = r.page.x.0.lock().unwrap();
        x.reply_hidden = true;
        x.scrolled = false;
        x.profile_start = vec![own_card("3", "an old post with a new answer", now_epoch_secs() - 90_000)];
    }
    assert!(r.click_publish().await.ok);
    assert_eq!(r.on_x(), 1);
}

#[tokio::test]
async fn an_own_post_with_the_same_words_is_not_taken_for_the_reply() {
    let r = Rig::new("reply", Fault::None);
    r.page.x.0.lock().unwrap().published.push(("111".into(), "my words".into()));
    r.click_publish().await;
    let url = repo::get_view(&r.db.lock().unwrap(), &r.draft).unwrap().published_url;
    assert_ne!(url.as_deref(), Some("https://x.com/me/status/111"), "this is the post that the owner answers");
    assert_eq!(r.page.x.clicks().iter().filter(|c| *c == "submit").count(), 1);
}
