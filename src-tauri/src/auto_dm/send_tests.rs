use super::*;
use crate::auto_dm::drafts::{AutoDmDraft, SuggestInput};
use crate::auto_dm::{save_settings, AutoDmSettings};
use crate::browser::service::BrowserService;
use crate::browser::{BrowserError, ChromeLaunchConfig, WindowBounds};
use crate::control::{KillSwitch, NullSink};
use crate::drafts::repo::testutil::{acknowledge, db};
use crate::publish::actions::Timing;
use crate::publish::gate;
use rusqlite::Connection;
use serde_json::Value;
use std::sync::{Arc, Mutex};

const TEXT: &str = "Hi Alice 👋, here is the list:\nhttps://www.example.com/list/2027?ref=dm";

#[derive(Default)]
struct World {
    path: String,
    typed: String,
    selected: bool,
    unfinished: String,
    stored: Vec<String>,
    only_on_screen: Vec<String>,
    clicks_on_send: usize,
    no_button: bool,
    passcode: bool,
    logged_out: bool,
    changes_text: bool,
    server_loses_it: bool,
    slow_screen: bool,
    navigation_fails_after_send: bool,
    pause_after_typing: Option<Arc<KillSwitch>>,
}

#[derive(Clone, Default)]
struct FakeChat(Arc<Mutex<World>>);

fn as_x_shows_it(text: &str) -> String {
    format!("{} 10:32 AM", text.replace("https://www.example.com/list/2027?ref=dm", "example.com/list/2027?r…").replace('\n', " "))
}

#[async_trait::async_trait]
impl BrowserDriver for FakeChat {
    async fn launch(&mut self, _: ChromeLaunchConfig) -> Result<(), BrowserError> {
        Ok(())
    }
    fn is_running(&self) -> bool {
        true
    }
    async fn navigate(&self, url: &str) -> Result<(), BrowserError> {
        let mut w = self.0.lock().unwrap();
        if w.navigation_fails_after_send && w.clicks_on_send > 0 {
            return Err(BrowserError::Other("page crashed".into()));
        }
        w.path = url.trim_start_matches("https://x.com").to_string();
        w.only_on_screen.clear();
        w.typed.clear();
        Ok(())
    }
    async fn current_url(&self) -> Result<String, BrowserError> {
        Ok(format!("https://x.com{}", self.0.lock().unwrap().path))
    }
    async fn eval_json(&self, js: &str) -> Result<Value, BrowserError> {
        let mut w = self.0.lock().unwrap();
        if js.contains("selectAll") {
            w.selected = true;
            return Ok(json!(true));
        }
        let in_chat = w.path.starts_with("/messages/");
        let spot = |on: bool, x: f64| if on { json!({ "x": x, "y": 1.0 }) } else { Value::Null };
        let messages: Vec<String> = w.stored.iter().chain(&w.only_on_screen).map(|m| as_x_shows_it(m)).collect();
        Ok(json!({
            "state": if w.logged_out { "logged_out" } else { "ok" },
            "path": w.path,
            "passcode": in_chat && w.passcode,
            "open": spot(!in_chat && !w.no_button, 1.0),
            "composer": spot(in_chat && !w.passcode, 2.0),
            "typed": w.typed,
            "send": spot(in_chat && !w.typed.is_empty(), 3.0),
            "messages": if in_chat { messages } else { vec![] },
        }))
    }
    async fn screenshot_png(&self) -> Result<Vec<u8>, BrowserError> {
        Ok(vec![])
    }
    async fn ax_tree(&self, _: Option<u32>) -> Result<Value, BrowserError> {
        Ok(Value::Null)
    }
    async fn click_point(&self, x: f64, _: f64) -> Result<(), BrowserError> {
        let mut w = self.0.lock().unwrap();
        if x == 1.0 {
            w.path = "/messages/1-2".into();
            w.typed = w.unfinished.clone();
        }
        if x == 3.0 {
            w.clicks_on_send += 1;
            let text = std::mem::take(&mut w.typed);
            if !w.slow_screen {
                w.only_on_screen.push(text.clone());
            }
            if !w.server_loses_it {
                w.stored.push(text);
            }
        }
        Ok(())
    }
    async fn wheel_scroll(&self, _: f64, _: f64, _: f64) -> Result<(), BrowserError> {
        Ok(())
    }
    async fn insert_text(&self, text: &str) -> Result<(), BrowserError> {
        let mut w = self.0.lock().unwrap();
        let old = if std::mem::take(&mut w.selected) { String::new() } else { std::mem::take(&mut w.typed) };
        w.typed = format!("{old}{text}{}", if w.changes_text { "!" } else { "" });
        if let Some(kill) = &w.pause_after_typing {
            kill.engage();
        }
        Ok(())
    }
    async fn set_bounds(&self, _: WindowBounds) -> Result<(), BrowserError> {
        Ok(())
    }
    async fn get_bounds(&self) -> Result<WindowBounds, BrowserError> {
        Ok(WindowBounds { left: 0, top: 0, width: 1, height: 1 })
    }
    async fn close_gracefully(&mut self) -> Result<(), BrowserError> {
        Ok(())
    }
}

struct Desk {
    db: Mutex<Connection>,
    profile: String,
    draft: String,
    x: FakeChat,
    kill: Arc<KillSwitch>,
}

impl Desk {
    fn new(world: World) -> Self {
        let (conn, profile) = db();
        acknowledge(&conn);
        save_settings(&conn, &AutoDmSettings { enabled: true, daily_cap: 1 }).unwrap();
        let input = SuggestInput { recipient_handle: "Alice".into(), trigger_kind: "prior_ask".into(), trigger_note: String::new(), text: Some(TEXT.into()) };
        let draft = drafts::suggest(&conn, &profile, &input).unwrap().id;
        Self { db: Mutex::new(conn), profile, draft, x: FakeChat(Arc::new(Mutex::new(world))), kill: Arc::new(KillSwitch::new(false)) }
    }

    async fn send(&self) -> (JobResult, AutoDmDraft) {
        let approval = gate::approve_dm(&self.db.lock().unwrap(), &self.profile, &self.draft, TEXT, false).unwrap();
        let browser = BrowserService::new(Box::new(self.x.clone()));
        let env = PublishEnv { db: &self.db, browser: &browser, kill: &self.kill, sink: &NullSink, profile_id: &self.profile, timing: Timing::INSTANT, step_gap_ms: (0, 0), shots_dir: None, vision: None, relaunch: None };
        let result = execute(&env, &approval).await;
        (result, drafts::get(&self.db.lock().unwrap(), &self.profile, &self.draft).unwrap().unwrap())
    }

    fn sent_on_x(&self) -> usize {
        self.x.0.lock().unwrap().stored.len()
    }

    fn change(&self, f: impl FnOnce(&mut World)) {
        f(&mut self.x.0.lock().unwrap());
    }
}

#[tokio::test]
async fn a_confirmed_message_goes_out_one_time_and_shows_sent() {
    let desk = Desk::new(World::default());
    let (result, draft) = desk.send().await;
    assert!(result.ok, "{result:?}");
    assert_eq!((draft.status.as_str(), draft.sent_at.is_some(), draft.error_message), ("sent", true, None));
    assert_eq!(desk.x.0.lock().unwrap().stored, [TEXT]);
    assert!(gate::approve_dm(&desk.db.lock().unwrap(), &desk.profile, &desk.draft, TEXT, false).is_err(), "a second click sends nothing");
}

#[tokio::test]
async fn a_message_that_cannot_go_out_says_why_and_is_not_counted() {
    let cases: [(World, &str); 4] = [
        (World { no_button: true, ..Default::default() }, "does not accept messages"),
        (World { passcode: true, ..Default::default() }, "passcode"),
        (World { logged_out: true, ..Default::default() }, BrowserState::LoggedOut.message()),
        (World { changes_text: true, ..Default::default() }, "not the text that you confirmed"),
    ];
    for (world, reason) in cases {
        let desk = Desk::new(world);
        let (result, draft) = desk.send().await;
        let message = result.message.unwrap();
        assert!(!result.ok && message.contains(reason), "{message}");
        assert_eq!((draft.status.as_str(), draft.error_message.as_deref(), desk.sent_on_x()), ("failed", Some(message.as_str()), 0));
        assert_eq!(drafts::confirmed_today(&desk.db.lock().unwrap(), &desk.profile).unwrap(), 0);
        assert!(drafts::edit(&desk.db.lock().unwrap(), &desk.profile, &desk.draft, "a new text").is_ok());
    }
}

#[tokio::test]
async fn an_unfinished_text_in_the_chat_does_not_go_out() {
    let desk = Desk::new(World { unfinished: "old words".into(), ..Default::default() });
    assert!(desk.send().await.0.ok);
    assert_eq!(desk.x.0.lock().unwrap().stored, [TEXT]);
}

#[tokio::test]
async fn a_message_that_shows_only_after_a_reload_is_sent() {
    let desk = Desk::new(World { slow_screen: true, ..Default::default() });
    let (result, draft) = desk.send().await;
    assert_eq!((result.ok, draft.status.as_str(), desk.sent_on_x()), (true, "sent", 1));
}

#[tokio::test]
async fn a_message_that_x_lost_is_not_called_sent_and_a_retry_sends_it() {
    let desk = Desk::new(World { server_loses_it: true, ..Default::default() });
    let (result, draft) = desk.send().await;
    assert!(!result.ok && draft.error_message.unwrap().contains("did not show this message yet"));
    assert!(drafts::edit(&desk.db.lock().unwrap(), &desk.profile, &desk.draft, "a new text").is_err(), "the old text is possibly on X");
    desk.change(|w| w.server_loses_it = false);
    let (result, _) = desk.send().await;
    assert_eq!((result.ok, desk.sent_on_x()), (true, 1));
}

#[tokio::test]
async fn a_retry_after_a_lost_answer_finds_the_message_and_does_not_send_it_again() {
    let desk = Desk::new(World { navigation_fails_after_send: true, ..Default::default() });
    let (result, draft) = desk.send().await;
    assert_eq!((result.ok, draft.status.as_str(), desk.sent_on_x()), (false, "failed", 1));
    desk.change(|w| {
        w.navigation_fails_after_send = false;
        w.clicks_on_send = 0;
    });
    let (result, draft) = desk.send().await;
    assert_eq!((result.ok, draft.status.as_str()), (true, "sent"));
    assert_eq!((desk.sent_on_x(), desk.x.0.lock().unwrap().clicks_on_send), (1, 0));
}

#[tokio::test]
async fn the_pause_button_stops_before_the_click_on_send() {
    let desk = Desk::new(World::default());
    let kill = desk.kill.clone();
    desk.change(|w| w.pause_after_typing = Some(kill));
    let (result, draft) = desk.send().await;
    assert!(result.message.unwrap().contains("paused"));
    assert_eq!((draft.status.as_str(), desk.x.0.lock().unwrap().clicks_on_send), ("failed", 0));
}

#[test]
fn a_crash_after_the_click_does_not_offer_a_blind_second_message() {
    let desk = Desk::new(World::default());
    let conn = desk.db.lock().unwrap();
    gate::approve_dm(&conn, &desk.profile, &desk.draft, TEXT, false).unwrap();
    drafts::record_click(&conn, &desk.draft).unwrap();
    crate::publish::outcome::recover_interrupted(&conn).unwrap();
    let draft = drafts::get(&conn, &desk.profile, &desk.draft).unwrap().unwrap();
    assert!(draft.error_message.unwrap().contains("looks in the chat first"));
    assert_eq!(drafts::confirmed_today(&conn, &desk.profile).unwrap(), 1, "it is possibly on X");
    assert!(gate::approve_dm(&conn, &desk.profile, &desk.draft, TEXT, false).is_ok(), "the check itself is not a new message");
}

#[test]
fn a_shown_message_is_recognised_with_links_emoji_and_time() {
    assert!(shows(&as_x_shows_it(TEXT), TEXT));
    assert!(!shows("Hi Alice 👋, here is the list: 10:32 AM", TEXT), "the link is missing");
    assert!(!shows("Hi Bob", TEXT));
    for (sent, shown) in [
        ("Look (https://a.io/x?y=1) now", "Look (a.io/x?y=1) now"),
        ("docs.example.com/a/very/long/path/to/read", "docs.example.com/a/very/lon…"),
        ("https://a.io", "a.io"),
        ("Nice 👍🏽", "Nice👍🏽Sent"),
    ] {
        assert!(shows(shown, sent), "{sent}");
    }
}

#[test]
fn the_chat_script_only_reads() {
    for banned in [".click(", ".submit(", "dispatchEvent", "fetch(", "XMLHttpRequest", "innerHTML =", ".value ="] {
        assert!(!chat_js().contains(banned), "{banned}");
    }
}
