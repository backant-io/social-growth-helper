use super::fake::{FakeState, FakeX, HANDLE};
use crate::browser::service::BrowserService;
use crate::control::{CollectSink, KillSwitch};
use crate::drafts::bundle::ActionKind;
use crate::drafts::repo::{self, testutil::*};
use crate::publish::actions::Timing;
use crate::publish::executor::{execute, PublishEnv};
use crate::publish::gate::{approve_action, approve_bundle};
use crate::publish::{pacing, repo as prepo};
use rusqlite::Connection;
use std::sync::{Arc, Mutex};

struct Rig {
    db: Mutex<Connection>,
    profile: String,
    observed: String,
    draft: String,
    browser: BrowserService,
    fake: FakeX,
    agent: crate::publish::fake::FakeReplyAgent,
    kill: Arc<KillSwitch>,
    sink: CollectSink,
}

fn rig(actions: &[&str], tweak: impl FnOnce(&mut FakeState)) -> Rig {
    let (conn, profile) = db();
    acknowledge(&conn);
    let observed = post(&conn, &profile, "111", HANDLE, "a post worth answering");
    let draft = repo::create(&conn, &profile, &observed, None).unwrap();
    repo::save_edit(&conn, &draft, "my considered reply").unwrap();
    repo::set_actions(&conn, &draft, &actions.iter().map(|a| a.to_string()).collect::<Vec<_>>()).unwrap();
    let fake = FakeX::new().with(tweak);
    let agent = crate::publish::fake::FakeReplyAgent(fake.clone());
    Rig { db: Mutex::new(conn), profile, observed, draft, browser: fake.service(), fake, agent, kill: Arc::new(KillSwitch::new(false)), sink: CollectSink::default() }
}

impl Rig {
    fn env(&self) -> PublishEnv<'_> {
        PublishEnv {
            db: &self.db,
            browser: &self.browser,
            kill: &self.kill,
            sink: &self.sink,
            profile_id: &self.profile,
            timing: Timing::INSTANT,
            step_gap_ms: (0, 0),
            shots_dir: None,
            vision: Some(&self.agent),
            relaunch: None,
        }
    }

    async fn publish(&self) -> crate::publish::executor::JobResult {
        let a = {
            let db = self.db.lock().unwrap();
            approve_bundle(&db, &self.profile, &self.draft, "my considered reply", self.kill.is_engaged()).unwrap()
        };
        execute(&self.env(), &a).await
    }

    async fn single(&self, action: ActionKind, undo: bool) -> crate::publish::executor::JobResult {
        let a = approve_action(&self.db.lock().unwrap(), &self.observed, action, undo, false).unwrap();
        execute(&self.env(), &a).await
    }

    fn steps(&self) -> Vec<(String, String)> {
        let db = self.db.lock().unwrap();
        repo::steps(&db, &self.draft).unwrap().into_iter().map(|s| (s.action, s.status)).collect()
    }

    fn status(&self) -> String {
        repo::get_view(&self.db.lock().unwrap(), &self.draft).unwrap().status
    }
}

#[tokio::test]
async fn a_bundle_runs_in_fixed_order_and_records_everything() {
    let r = rig(&["follow", "reply", "bookmark", "like"], |_| {});
    let res = r.publish().await;
    assert!(res.ok, "{:?}", res.message);
    assert_eq!(res.published_post_id.as_deref(), Some("9001"));
    assert_eq!(r.fake.clicks().iter().filter(|c| matches!(c.as_str(), "like" | "bookmark" | "follow" | "reply" | "submit")).cloned().collect::<Vec<_>>(), vec!["like", "bookmark", "follow", "reply", "submit"]);
    assert_eq!(r.status(), "published");
    assert!(r.steps().iter().all(|(_, s)| s == "done"), "{:?}", r.steps());
    let st = r.fake.0.lock().unwrap();
    assert_eq!(st.published, vec![("9001".to_string(), "my considered reply".to_string())]);
    assert!(st.like && st.bookmark && st.follow);
    drop(st);
    let db = r.db.lock().unwrap();
    let s = prepo::known_state(&db, &r.profile, "111").unwrap();
    assert!(s.like && s.bookmark && s.follow && s.replied);
    let audits: i64 = db.query_row("SELECT count(*) FROM publish_audit_log WHERE success = 1", [], |x| x.get(0)).unwrap();
    assert_eq!(audits, 1);
    assert!(r.sink.0.lock().unwrap().iter().any(|(k, _)| k == "publish:update"));
}

#[tokio::test]
async fn a_reply_that_is_visibly_posted_is_done_even_if_the_composer_stays_open() {
    let r = rig(&["like", "reply"], |s| s.submit_hangs = true);
    let res = r.publish().await;
    assert!(res.ok, "{:?}", res.message);
    assert_eq!(r.steps(), vec![("like".into(), "done".into()), ("reply".into(), "done".into())]);
    assert_eq!(r.status(), "published");
    assert_eq!(res.published_post_id.as_deref(), Some("9001"));
}

#[tokio::test]
async fn likes_and_replies_are_in_the_ledger_and_announced_the_moment_they_happen() {
    let r = rig(&["like", "reply"], |_| {});
    let res = r.publish().await;
    assert!(res.ok, "{:?}", res.message);
    let rows: Vec<(String, String)> = {
        let db = r.db.lock().unwrap();
        let mut st = db.prepare("SELECT action, source FROM action_events WHERE profile_id = ?1 AND ok = 1 ORDER BY action").unwrap();
        st.query_map([&r.profile], |row| Ok((row.get(0)?, row.get(1)?))).unwrap().map(|x| x.unwrap()).collect()
    };
    assert_eq!(rows, vec![("like".to_string(), "publish".to_string()), ("reply".to_string(), "publish".to_string())]);
    let announced = r.sink.0.lock().unwrap().iter().filter(|(k, _)| k == "analytics:updated").count();
    assert!(announced >= 2, "one announcement per recorded step, plus one at the end");
}

#[tokio::test]
async fn a_reply_whose_exact_text_is_under_the_post_is_confirmed_even_if_the_clock_or_account_read_fails() {
    let r = rig(&["like", "reply"], |s| {
        s.submit_hangs = true;
        s.reply_clock_behind = true;
        s.hide_me = true;
    });
    let res = r.publish().await;
    assert!(res.ok, "{:?}", res.message);
    assert_eq!(r.status(), "published");
    assert_eq!(res.published_post_id, None, "without an account the app cannot know whose post it is");
}

#[tokio::test]
async fn a_visible_reply_is_confirmed_when_reloading_the_post_fails() {
    let r = rig(&["like", "reply"], |s| {
        s.submit_hangs = true;
        s.snapshot_errors = 3;
        s.confirm_navigate_fails = true;
    });
    let res = r.publish().await;
    assert!(res.ok, "{:?}", res.message);
    assert_eq!(r.status(), "published");
    assert!(r.fake.0.lock().unwrap().calls.iter().any(|c| c.starts_with("navigate")), "confirmation still tries to reload the post");
}

#[tokio::test]
async fn a_reply_stays_unconfirmed_when_the_page_never_shows_the_reply_text() {
    let r = rig(&["like", "reply"], |s| s.snapshot_blind = true);
    let res = r.publish().await;
    assert!(!res.ok);
    assert_eq!(r.status(), "unconfirmed");
    assert_eq!(r.fake.0.lock().unwrap().published, vec![("9001".to_string(), "my considered reply".to_string())]);
    assert!(r.fake.0.lock().unwrap().calls.iter().any(|c| c.starts_with("navigate")), "the post is reloaded before giving up");
}

#[tokio::test]
async fn a_reply_that_only_appears_after_reloading_the_post_is_still_confirmed() {
    let r = rig(&["like", "reply"], |s| {
        s.submit_hangs = true;
        s.reply_lag = true;
    });
    let res = r.publish().await;
    assert!(res.ok, "{:?}", res.message);
    assert_eq!(res.published_post_id.as_deref(), Some("9001"));
    assert_eq!(r.status(), "published");
    assert!(r.fake.0.lock().unwrap().calls.iter().filter(|c| c.starts_with("navigate")).count() >= 2, "the post is reloaded to look for the reply");
}

#[tokio::test]
async fn text_still_in_the_composer_with_no_confirmation_is_uncertain_and_retry_does_not_repeat_finished_steps() {
    let r = rig(&["like", "reply"], |s| s.submit_ignored = true);
    let first = r.publish().await;
    assert!(!first.ok);
    assert_eq!(r.steps(), vec![("like".into(), "done".into()), ("reply".into(), "uncertain".into())]);
    assert_eq!(r.status(), "unconfirmed");
    let msg = first.message.unwrap();
    assert_eq!(msg, "Not confirmed yet");
    let likes_before = r.fake.clicks().iter().filter(|c| *c == "like").count();

    r.fake.0.lock().unwrap().submit_ignored = false;
    crate::publish::outcome::owner_says_not_on_x(&r.db.lock().unwrap(), &r.draft).unwrap();
    let second = r.publish().await;
    assert!(second.ok, "{:?}", second.message);
    assert_eq!(r.fake.0.lock().unwrap().published.len(), 1);
    assert_eq!(r.fake.clicks().iter().filter(|c| *c == "like").count(), likes_before, "finished steps are skipped on retry");
    assert_eq!(r.status(), "published");
}

#[tokio::test]
async fn a_failed_like_stops_the_bundle_and_retry_resumes_it() {
    let r = rig(&["like", "bookmark"], |s| s.ignore_like_clicks = true);
    let first = r.publish().await;
    assert!(!first.ok);
    assert!(first.message.unwrap().contains("like"));
    assert_eq!(r.steps(), vec![("like".into(), "failed".into()), ("bookmark".into(), "pending".into())]);
    assert!(!r.fake.0.lock().unwrap().bookmark, "later steps do not run after a failure");

    r.fake.0.lock().unwrap().ignore_like_clicks = false;
    assert!(r.publish().await.ok);
    assert!(r.steps().iter().all(|(_, s)| s == "done"));
}

#[tokio::test]
async fn text_that_does_not_read_back_identically_is_never_submitted() {
    let r = rig(&["reply"], |s| s.mangle_insert = true);
    let res = r.publish().await;
    assert!(!res.ok);
    assert!(res.message.unwrap().contains("did not match"));
    assert!(!r.fake.clicks().contains(&"submit".to_string()));
    assert!(r.fake.0.lock().unwrap().published.is_empty());
}

#[tokio::test]
async fn a_reply_is_not_sent_when_the_agent_sees_the_text_but_the_app_cannot_read_the_field() {
    let r = rig(&["like", "reply"], |s| s.hide_composer_probe = true);
    let res = r.publish().await;
    assert!(res.message.unwrap_or_default().contains("the reply field could not be read"));
    assert_eq!(r.status(), "failed");
    assert!(r.fake.0.lock().unwrap().published.is_empty());
    assert!(!r.fake.clicks().contains(&"submit".to_string()));
}

const OPEN_THE_FIELD: [&str; 2] = [r#"{"action":"click","x":13,"y":5}"#, r#"{"action":"composer_ready"}"#];
const TEXT_OK: &str = r#"{"action":"text_ok"}"#;
const CLICK_ON_POST: &str = r#"{"action":"click","x":17,"y":5}"#;
const SUBMIT: &str = r#"{"action":"submit","x":17,"y":5}"#;

impl Rig {
    async fn publish_with_answers(&self, answers: &[&str]) -> crate::publish::executor::JobResult {
        let model = crate::completion::ScriptedProvider::new(answers.to_vec());
        let a = approve_bundle(&self.db.lock().unwrap(), &self.profile, &self.draft, "my considered reply", false).unwrap();
        execute(&PublishEnv { vision: Some(&model), ..self.env() }, &a).await
    }

    fn texts_on_x(&self) -> Vec<String> {
        self.fake.0.lock().unwrap().published.iter().map(|(_, text)| text.clone()).collect()
    }
}

#[tokio::test]
async fn one_confirmation_sends_one_reply_when_the_model_answers_click_on_the_post_button() {
    for (phase, answers) in [("aim", vec![TEXT_OK, CLICK_ON_POST, SUBMIT]), ("confirm", vec![CLICK_ON_POST, TEXT_OK, SUBMIT])] {
        for keeps_the_field_open in [false, true] {
            let r = rig(&["reply"], |s| s.submit_hangs = keeps_the_field_open);
            let res = r.publish_with_answers(&[&OPEN_THE_FIELD[..], &answers].concat()).await;
            assert!(res.ok, "{phase}: {:?}", res.message);
            assert_eq!((r.status().as_str(), r.texts_on_x()), ("published", vec!["my considered reply".to_string()]), "{phase}");
            assert_eq!(r.fake.clicks(), ["reply", "submit"], "{phase}");
            let again = approve_bundle(&r.db.lock().unwrap(), &r.profile, &r.draft, "my considered reply", false);
            assert!(again.is_err(), "{phase}: the app knows that the reply is on X");
        }
    }
}

#[tokio::test]
async fn a_click_of_the_model_never_sends_a_text_that_the_user_did_not_confirm() {
    let changed_by_x = |s: &mut FakeState| s.mangle_insert = true;
    let old_draft = |s: &mut FakeState| (s.composer_open, s.composer_text) = (true, "an old draft".into());
    for (phase, r, answers) in [
        ("open", rig(&["reply"], old_draft), vec![CLICK_ON_POST, OPEN_THE_FIELD[1], TEXT_OK, SUBMIT]),
        ("confirm", rig(&["reply"], changed_by_x), [&OPEN_THE_FIELD[..], &[CLICK_ON_POST, TEXT_OK, SUBMIT]].concat()),
        ("aim", rig(&["reply"], changed_by_x), [&OPEN_THE_FIELD[..], &[TEXT_OK, CLICK_ON_POST, SUBMIT]].concat()),
    ] {
        let res = r.publish_with_answers(&answers).await;
        assert_eq!((res.ok, r.status().as_str(), r.texts_on_x()), (false, "failed", vec![]), "{phase}");
        assert!(!r.fake.clicks().contains(&"submit".to_string()), "{phase}");
        assert!(res.message.unwrap().contains("nothing was posted"), "{phase}");
    }
}

#[tokio::test]
async fn a_reply_without_a_browser_model_asks_for_the_model() {
    let r = rig(&["reply"], |_| {});
    let approval = {
        let db = r.db.lock().unwrap();
        approve_bundle(&db, &r.profile, &r.draft, "my considered reply", false).unwrap()
    };
    let env = PublishEnv { vision: None, ..r.env() };
    let res = execute(&env, &approval).await;
    assert!(!res.ok);
    assert!(res.message.unwrap().contains(crate::publish::reply_agent::MODEL_NEEDED));
    assert!(r.fake.0.lock().unwrap().published.is_empty());
    assert_eq!(r.fake.inserts(), 0);
    assert!(!r.fake.clicks().contains(&"reply".to_string()));
}

#[tokio::test]
async fn a_kill_switch_mid_bundle_keeps_finished_steps_and_runs_nothing_more() {
    let r = rig(&["like", "reply", "bookmark"], |_| {});
    r.fake.0.lock().unwrap().engage_after_like = Some(r.kill.clone());
    let res = r.publish().await;
    assert!(!res.ok);
    assert!(r.fake.0.lock().unwrap().published.is_empty());
    assert!(!r.fake.0.lock().unwrap().bookmark);
    let steps = r.steps();
    assert_eq!(steps[0], ("like".into(), "done".into()));
    assert_eq!(steps[1].1, "pending");
    assert_eq!(r.status(), "failed");
}

#[tokio::test]
async fn an_engaged_kill_switch_prevents_any_browser_activity() {
    let r = rig(&["like"], |_| {});
    r.kill.engage();
    let a = {
        let db = r.db.lock().unwrap();
        approve_bundle(&db, &r.profile, &r.draft, "my considered reply", false).unwrap()
    };
    let res = execute(&r.env(), &a).await;
    assert!(!res.ok);
    assert!(r.fake.0.lock().unwrap().calls.is_empty());
    let db = r.db.lock().unwrap();
    assert!(approve_bundle(&db, &r.profile, &r.draft, "my considered reply", true).unwrap_err().to_string().contains("paused"));
    assert!(approve_action(&db, &r.observed, ActionKind::Like, false, true).is_err());
}

#[tokio::test]
async fn pacing_caps_block_only_when_turned_on() {
    let r = rig(&["like"], |_| {});
    {
        let db = r.db.lock().unwrap();
        prepo::record_event(&db, &r.profile, "other", "like", "publish", true).unwrap();
        let cfg = pacing::PacingConfig { enabled: false, like: 1, ..Default::default() };
        pacing::set(&db, &cfg).unwrap();
    }
    assert!(r.publish().await.ok, "pacing is off by default and when disabled");

    let r = rig(&["like"], |_| {});
    {
        let db = r.db.lock().unwrap();
        prepo::record_event(&db, &r.profile, "other", "like", "publish", true).unwrap();
        pacing::set(&db, &pacing::PacingConfig { enabled: true, like: 1, ..Default::default() }).unwrap();
    }
    let res = r.publish().await;
    assert!(!res.ok);
    assert!(r.fake.clicks().is_empty(), "a blocked step never touches the page");
    assert_eq!(r.steps()[0].1, "failed");
}

#[tokio::test]
async fn logged_out_and_challenge_pages_stop_before_any_click() {
    for (page, needle) in [("logged_out", "logged out"), ("challenge", "challenge"), ("suspended", "suspended"), ("locked", "locked")] {
        let r = rig(&["like"], |s| s.page = page.into());
        let res = r.publish().await;
        assert!(!res.ok);
        assert!(res.message.unwrap().contains(needle));
        assert!(r.fake.clicks().is_empty());
        let ev = r.sink.0.lock().unwrap();
        assert!(ev.iter().any(|(k, v)| k == "notify" && v["kind"] == "attention"));
        assert!(ev.iter().any(|(k, v)| k == "browser:halt" && v["state"] == page && v["source"] == "publish"));
    }
}

#[tokio::test]
async fn a_missing_post_fails_cleanly() {
    let r = rig(&["like"], |s| s.found = false);
    let res = r.publish().await;
    assert!(!res.ok);
    assert!(res.message.unwrap().contains("could not be found"));
}

#[tokio::test]
async fn single_actions_toggle_and_reverse_and_skip_when_already_in_state() {
    let r = rig(&["like"], |_| {});
    let run = |action: ActionKind, undo: bool| r.single(action, undo);
    assert!(run(ActionKind::Repost, false).await.ok);
    assert!(r.fake.0.lock().unwrap().repost);
    assert!(run(ActionKind::Repost, false).await.ok);
    assert_eq!(r.fake.clicks().iter().filter(|c| *c == "retweet_confirm").count(), 1, "second repost is a no-op");
    assert!(run(ActionKind::Repost, true).await.ok);
    assert!(!r.fake.0.lock().unwrap().repost);
    assert!(run(ActionKind::Like, false).await.ok && run(ActionKind::Like, true).await.ok);
    assert!(!r.fake.0.lock().unwrap().like);
    assert!(run(ActionKind::Follow, false).await.ok && run(ActionKind::Follow, true).await.ok);
    assert!(r.fake.clicks().contains(&"unfollow_confirm".to_string()));
    assert!(!r.fake.0.lock().unwrap().follow);
    let db = r.db.lock().unwrap();
    let s = prepo::known_state(&db, &r.profile, "111").unwrap();
    assert!(!s.like && !s.repost && !s.follow);
}

#[tokio::test]
async fn follow_falls_back_to_the_author_menu() {
    let r = rig(&["follow"], |s| s.inline_follow = false);
    let res = r.publish().await;
    assert!(res.ok, "{:?}", res.message);
    assert!(r.fake.0.lock().unwrap().follow);
    assert!(r.fake.clicks().contains(&"menu_follow".to_string()));
}

#[tokio::test]
async fn quote_goes_through_the_repost_menu() {
    let r = rig(&["quote"], |_| {});
    let res = r.publish().await;
    assert!(res.ok, "{:?}", res.message);
    let clicks = r.fake.clicks();
    assert_eq!(clicks.iter().filter(|c| matches!(c.as_str(), "retweet" | "menu_quote" | "submit")).cloned().collect::<Vec<_>>(), vec!["retweet", "menu_quote", "submit"]);
    assert!(!r.fake.0.lock().unwrap().repost, "quote is not a plain repost");
}

#[tokio::test]
async fn a_quote_never_goes_out_as_a_reply_when_the_quote_window_stays_closed() {
    let r = rig(&["quote"], |s| s.quote_window_stays_closed = true);
    let result = r.publish().await;
    assert!(!result.ok);
    assert!(result.message.unwrap().contains("the quote window did not open"));
    assert_eq!((r.fake.inserts(), r.fake.clicks().iter().filter(|c| *c == "submit").count()), (0, 0));
    assert_eq!(r.status(), "failed");
}

#[test]
fn only_the_command_layer_can_approve_and_scout_or_drafts_cannot_publish() {
    use std::path::Path;
    fn walk(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, out);
            } else if p.extension().is_some_and(|x| x == "rs") && !p.to_string_lossy().ends_with("_tests.rs") {
                out.push(p);
            }
        }
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = vec![];
    walk(&root, &mut files);
    for f in files {
        let rel = f.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/");
        let text = std::fs::read_to_string(&f).unwrap();
        let prod: String = text.split("#[cfg(test)]").next().unwrap_or("").lines().filter(|l| !l.trim_start().starts_with("//")).collect::<Vec<_>>().join("\n");
        let approves = prod.contains("approve_bundle(")
            || prod.contains("approve_confirmed(")
            || prod.contains("approve_confirmed_post(")
            || prod.contains("approve_action(")
            || prod.contains("approve_top_level(")
            || prod.contains("approve_dm(");
        let allowed = matches!(
            rel.as_str(),
            "publish/gate.rs" | "publish/commands.rs" | "creator/commands.rs" | "auto_dm/commands.rs"
        );
        assert!(!approves || allowed, "{rel} must not mint approvals");
        if rel.starts_with("scout/") || rel.starts_with("drafts/") || rel == "auto_dm/drafts.rs" || rel == "auto_dm/mod.rs" {
            assert!(!prod.contains("publish::") && !prod.contains("Approval"), "{rel} must not reach the publish layer");
        }
    }
}

#[tokio::test]
async fn vision_fallback_finds_a_control_the_selector_missed_and_the_result_is_still_verified() {
    use crate::completion::ScriptedProvider;
    let r = rig(&["like"], |s| s.hide_like = true);
    let res = r.single(ActionKind::Like, false).await;
    assert!(!res.ok, "without a model the missing selector fails the step");
    assert!(!r.fake.0.lock().unwrap().like);

    let p = ScriptedProvider::new(vec![r#"{"action":"click","x":1,"y":5}"#]);
    let mut env = r.env();
    env.vision = Some(&p);
    let a = approve_action(&r.db.lock().unwrap(), &r.observed, ActionKind::Like, false, false).unwrap();
    let res = execute(&env, &a).await;
    assert!(res.ok, "{:?}", res.message);
    assert!(r.fake.0.lock().unwrap().like, "the page state confirms the like");
    assert_eq!(p.call_count(), 1);
    let log = crate::activity::list(&r.db.lock().unwrap(), &r.profile, 10).unwrap();
    assert!(log.iter().any(|e| e.title.contains("Vision fallback")));
}

#[tokio::test]
async fn vision_giving_up_leaves_the_page_untouched() {
    use crate::completion::ScriptedProvider;
    let r = rig(&["like"], |s| s.hide_like = true);
    let p = ScriptedProvider::new(vec![r#"{"action":"give_up","reason":"no heart icon"}"#]);
    let mut env = r.env();
    env.vision = Some(&p);
    let a = approve_action(&r.db.lock().unwrap(), &r.observed, ActionKind::Like, false, false).unwrap();
    let res = execute(&env, &a).await;
    assert!(!res.ok);
    assert!(r.fake.clicks().is_empty());
}

struct FakeToggler<'a> {
    r: &'a Rig,
}

#[async_trait::async_trait]
impl crate::publish::checklist::Toggler for FakeToggler<'_> {
    async fn probe(&self) -> Result<Option<crate::publish::actions::Probe>, String> {
        let page = crate::publish::actions::Page { d: &self.r.fake, post_id: "111", handle: HANDLE, t: Timing::INSTANT, kill: &self.r.kill, vision: None, vision_hits: Default::default() };
        Ok(page.probe().await.ok().filter(|p| p.found))
    }

    async fn toggle(&self, kind: ActionKind, undo: bool) -> crate::publish::executor::JobResult {
        self.r.single(kind, undo).await
    }
}

#[tokio::test]
async fn the_live_check_does_and_undoes_each_toggle_and_stores_a_report() {
    let r = rig(&["like"], |s| s.follow = true);
    let items = crate::publish::checklist::run(&FakeToggler { r: &r }).await;
    let status = |a: &str| items.iter().find(|i| i.action == a).map(|i| i.status.clone()).unwrap();
    for a in ["like", "bookmark", "repost", "follow"] {
        assert_eq!(status(a), "pass", "{a}: {items:?}");
    }
    assert_eq!((status("reply"), status("quote")), ("manual".into(), "manual".into()));
    let s = r.fake.0.lock().unwrap();
    assert!(!s.like && !s.bookmark && !s.repost && s.follow, "every toggle ends in its starting state");
    drop(s);
    assert!(r.fake.inserts() == 0, "the check never types");

    let db = r.db.lock().unwrap();
    let saved = crate::publish::checklist::save(&db, &r.profile, "https://x.com/naval/status/111", &items).unwrap();
    assert_eq!(saved.registry_version, crate::selectors::REGISTRY_VERSION);
    let listed = crate::publish::checklist::list(&db, &r.profile, 5).unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].items, items);
    assert!(crate::activity::list(&db, &r.profile, 5).unwrap().iter().any(|e| e.title.contains("passed")));
}

#[tokio::test]
async fn the_live_check_reports_failures_and_skips_follow_when_absent() {
    let r = rig(&["like"], |s| {
        s.ignore_like_clicks = true;
        s.inline_follow = false;
    });
    let items = crate::publish::checklist::run(&FakeToggler { r: &r }).await;
    let status = |a: &str| items.iter().find(|i| i.action == a).map(|i| i.status.clone()).unwrap();
    assert_eq!(status("like"), "fail");
    assert_eq!(status("bookmark"), "pass");
    assert_eq!(status("follow"), "skipped");

    let r = rig(&["like"], |s| s.found = false);
    let items = crate::publish::checklist::run(&FakeToggler { r: &r }).await;
    assert_eq!(items[0].status, "fail");
    assert!(items.iter().any(|i| i.action == "reply" && i.status == "manual"));
}
