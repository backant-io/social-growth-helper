use super::actions::Timing;
use super::compose::{execute_top_level, ComposeTiming};
use super::executor::PublishEnv;
use super::gate::{approve_bundle, approve_top_level};
use super::outcome::owner_says_not_on_x;
use super::replay_tests::{compose, own_post, Fault, Rig};
use crate::browser::service::BrowserService;
use crate::control::{KillSwitch, NullSink};
use crate::creator::drafts as ogc;
use crate::drafts::attempts::{self, Submission, TextKind};
use crate::drafts::repo::{self, testutil::*};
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
        approve_top_level(&conn, &pid, &id, "my own post", &[], 280, false).unwrap()
    });
    let db = Mutex::new(conn);
    let page = compose(Fault::None);
    let browser = BrowserService::new(Box::new(page.clone()));
    let kill = KillSwitch::new(false);
    let env = PublishEnv { db: &db, browser: &browser, kill: &kill, sink: &NullSink, profile_id: &pid, timing: Timing::INSTANT, step_gap_ms: (0, 0), shots_dir: None, vision: None, relaunch: None };
    for a in &approvals {
        execute_top_level(&env, a, ComposeTiming::default()).await;
    }
    assert_eq!(page.posts.load(SeqCst), 1);
}

#[test]
fn a_second_draft_names_the_first_one_and_is_free_after_the_owner_decides() {
    let (conn, pid) = db();
    acknowledge(&conn);
    let [first, second, other] = ["Caf\u{e9} v2.0", " Cafe\u{301} v2.0 ", "Caf\u{e9} v3.0"].map(|t| own_post(&conn, &pid, t));
    let submission = Submission { draft_id: first.clone(), kind: TextKind::Post, target_handle: String::new(), target_post_id: String::new(), text: "Caf\u{e9} v2.0".into() };
    attempts::record_click(&conn, &pid, &submission, None).unwrap();
    ogc::mark_failed(&conn, &pid, &first, "Not confirmed yet", true).unwrap();
    ogc::discard(&conn, &pid, &first).unwrap();

    let why = approve_top_level(&conn, &pid, &second, " Cafe\u{301} v2.0 ", &[], 280, false).unwrap_err().to_string();
    assert!(why.contains("your own post of 2"), "{why}");
    let blocked = ogc::get(&conn, &pid, &second).unwrap().unwrap();
    assert_eq!((blocked.status.as_str(), blocked.unknown_result.unwrap().draft_id), ("draft", first.clone()));
    assert_eq!(ogc::get(&conn, &pid, &other).unwrap().unwrap().unknown_result, None);
    approve_top_level(&conn, &pid, &other, "Caf\u{e9} v3.0", &[], 280, false).unwrap();

    owner_says_not_on_x(&conn, &first).unwrap();
    assert_eq!(ogc::get(&conn, &pid, &first).unwrap().unwrap().status, "discarded");
    approve_top_level(&conn, &pid, &second, " Cafe\u{301} v2.0 ", &[], 280, false).unwrap();
}

#[tokio::test]
async fn an_own_post_with_the_same_words_is_not_taken_for_the_reply() {
    let r = Rig::new("reply", Fault::Refused);
    r.page.x.0.lock().unwrap().published.push(("111".into(), "my words".into()));
    r.click_publish().await;
    assert_eq!(r.shown().0, "unconfirmed");
}
