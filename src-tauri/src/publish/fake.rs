//! A small stateful X simulator plus the executor tests that run against it. The fake recognises each
//! generated script by its content and the clicks by the coordinates it handed out, so the executor's
//! real selectors, state probes and retry logic are exercised end to end without a browser.

use crate::browser::service::BrowserService;
use crate::browser::{BrowserDriver, BrowserError, ChromeLaunchConfig, WindowBounds};
use crate::control::KillSwitch;
use crate::selectors::sel;
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

pub const HANDLE: &str = "naval";

#[derive(Default)]
pub struct FakeState {
    pub page: String,
    pub found: bool,
    pub like: bool,
    pub bookmark: bool,
    pub repost: bool,
    pub follow: bool,
    pub inline_follow: bool,
    pub menu_open: bool,
    pub repost_menu: bool,
    pub composer_open: bool,
    pub hide_composer_probe: bool,
    pub composer_text: String,
    pub published: Vec<(String, String)>,
    pub calls: Vec<String>,
    pub ignore_like_clicks: bool,
    pub hide_like: bool,
    pub mangle_insert: bool,
    /// The reply posts but X leaves the composer open (the inline composer on a post page).
    pub submit_hangs: bool,
    /// Pressing Post does nothing: the text stays in the composer and nothing is published.
    pub submit_ignored: bool,
    /// The posted reply only shows up under the post after the page is reloaded.
    pub reply_lag: bool,
    pub reloaded: bool,
    pub url: String,
    pub quoting: bool,
    pub quote_window_stays_closed: bool,
    pub quotes: Vec<String>,
    pub toast: Option<String>,
    pub hide_profile: bool,
    pub hide_me: bool,
    pub reply_hidden: bool,
    pub on_replies_tab: bool,
    pub reply_clock_behind: bool,
    pub confirm_navigate_fails: bool,
    pub snapshot_errors: u32,
    pub snapshot_blind: bool,
    pub engage_on_look: Option<Arc<KillSwitch>>,
    pub engage_after_like: Option<Arc<KillSwitch>>,
    next_id: u64,
}

#[derive(Clone)]
pub struct FakeX(pub Arc<Mutex<FakeState>>);

const TARGETS: &[(f64, &str)] = &[
    (1.0, "like"),
    (2.0, "unlike"),
    (3.0, "bookmark"),
    (4.0, "unbookmark"),
    (5.0, "retweet"),
    (6.0, "unretweet"),
    (7.0, "retweet_confirm"),
    (8.0, "unretweet_confirm"),
    (9.0, "follow"),
    (10.0, "unfollow"),
    (11.0, "unfollow_confirm"),
    (12.0, "caret"),
    (13.0, "reply"),
    (14.0, "menu_quote"),
    (15.0, "menu_follow"),
    (16.0, "menu_unfollow"),
    (17.0, "submit"),
];

fn has(js: &str, s: &crate::selectors::Selector) -> bool {
    js.contains(&json!(s.all()).to_string())
}

pub fn own_card(id: &str, text: &str, at: i64) -> Value {
    json!({ "id": id, "handle": "me", "text": text, "at": at })
}

impl FakeState {
    fn snapshot(&self) -> Value {
        let now = crate::util::now_epoch_secs();
        let path = self.url.strip_prefix("https://x.com").unwrap_or_default();
        let on_profile = path == "/me";
        let shown = |id: &String| match path {
            "/me" => self.quotes.contains(id),
            "/me/with_replies" => !self.quotes.contains(id) && self.on_replies_tab,
            _ => path.contains("/status/") && !self.quotes.contains(id) && !self.reply_hidden && (!self.reply_lag || self.reloaded),
        };
        let reply_at = if self.reply_clock_behind { now - 5 } else { now };
        let mut cards: Vec<Value> = self.published.iter().rev().filter(|(id, _)| shown(id)).map(|(id, text)| own_card(id, text, reply_at)).collect();
        if on_profile {
            cards.extend((0..6).map(|n| own_card(&format!("{n}"), "an older post of mine", now - 90_000 - n)));
        }
        if on_profile && self.hide_profile {
            cards.clear();
        }
        if let Some((_, target)) = path.split_once("/status/") {
            cards.insert(0, json!({ "id": target, "handle": HANDLE, "text": "a post", "at": now - 100_000 }));
        }
        if self.snapshot_blind {
            cards.clear();
        }
        json!({ "path": path, "me": if self.hide_me { Value::Null } else { json!("me") }, "cards": cards, "toast_text": self.toast })
    }
}

impl FakeX {
    pub fn new() -> Self {
        Self(Arc::new(Mutex::new(FakeState { page: "ok".into(), found: true, inline_follow: true, next_id: 9000, ..Default::default() })))
    }

    pub fn with(self, f: impl FnOnce(&mut FakeState)) -> Self {
        f(&mut self.0.lock().unwrap());
        self
    }

    pub fn service(&self) -> BrowserService {
        BrowserService::new(Box::new(self.clone()))
    }

    /// Names of the controls clicked so far, in order.
    pub fn clicks(&self) -> Vec<String> {
        self.0.lock().unwrap().calls.iter().filter_map(|c| c.strip_prefix("click ").map(str::to_string)).collect()
    }

    pub fn inserts(&self) -> usize {
        self.0.lock().unwrap().calls.iter().filter(|c| c.starts_with("insert ")).count()
    }

    fn pair(on: bool, inline: bool) -> &'static str {
        if !inline {
            "missing"
        } else if on {
            "done"
        } else {
            "todo"
        }
    }

    fn rect_target(&self, js: &str) -> Option<&'static str> {
        let s = self.0.lock().unwrap();
        let name = if s.hide_like && has(js, &sel::LIKE) {
            return None;
        } else if has(js, &sel::UNLIKE) {
            "unlike"
        } else if has(js, &sel::LIKE) {
            "like"
        } else if has(js, &sel::UNBOOKMARK) {
            "unbookmark"
        } else if has(js, &sel::BOOKMARK) {
            "bookmark"
        } else if has(js, &sel::UNRETWEET_CONFIRM) {
            "unretweet_confirm"
        } else if has(js, &sel::RETWEET_CONFIRM) {
            "retweet_confirm"
        } else if has(js, &sel::UNRETWEET) {
            "unretweet"
        } else if has(js, &sel::RETWEET) {
            "retweet"
        } else if has(js, &sel::UNFOLLOW_CONFIRM) {
            "unfollow_confirm"
        } else if has(js, &sel::UNFOLLOW) {
            "unfollow"
        } else if has(js, &sel::FOLLOW) {
            "follow"
        } else if has(js, &sel::CARET) {
            "caret"
        } else if has(js, &sel::REPLY) {
            "reply"
        } else if has(js, &sel::QUOTE_ITEM) {
            "menu_quote"
        } else if has(js, &sel::MENU_ITEM) {
            if js.contains("unfollow @") {
                "menu_unfollow"
            } else {
                "menu_follow"
            }
        } else {
            return None;
        };
        let available = match name {
            "like" => !s.like,
            "unlike" => s.like,
            "bookmark" => !s.bookmark,
            "unbookmark" => s.bookmark,
            "retweet" => !s.repost,
            "unretweet" => s.repost,
            "retweet_confirm" | "unretweet_confirm" | "menu_quote" => s.repost_menu,
            "follow" => s.inline_follow && !s.follow,
            "unfollow" => s.inline_follow && s.follow,
            "unfollow_confirm" => true,
            "menu_follow" | "menu_unfollow" => s.menu_open,
            _ => true,
        };
        if available {
            Some(name)
        } else {
            None
        }
    }

    fn click_effect(s: &mut FakeState, name: &str) {
        match name {
            "like" if !s.ignore_like_clicks => {
                s.like = true;
                if let Some(k) = &s.engage_after_like {
                    k.engage();
                }
            }
            "unlike" => s.like = false,
            "bookmark" => s.bookmark = true,
            "unbookmark" => s.bookmark = false,
            "retweet" | "unretweet" => s.repost_menu = true,
            "retweet_confirm" => {
                s.repost = true;
                s.repost_menu = false;
            }
            "unretweet_confirm" => {
                s.repost = false;
                s.repost_menu = false;
            }
            "follow" => s.follow = true,
            "unfollow" | "menu_unfollow" => s.follow = false,
            "menu_follow" => s.follow = true,
            "caret" => s.menu_open = true,
            "reply" => {
                s.composer_open = true;
                s.quoting = false;
            }
            "menu_quote" => {
                s.composer_open = true;
                s.quoting = !s.quote_window_stays_closed;
                s.repost_menu = false;
            }
            "submit" if s.composer_open && s.submit_ignored => {}
            "submit" if s.composer_open => {
                let text = std::mem::take(&mut s.composer_text);
                s.next_id += 1;
                let id = s.next_id.to_string();
                if s.quoting {
                    s.quotes.push(id.clone());
                }
                s.published.push((id, text));
                s.reloaded = false;
                if !s.submit_hangs {
                    s.composer_open = false;
                }
            }
            _ => {}
        }
    }
}

#[async_trait::async_trait]
impl BrowserDriver for FakeX {
    async fn launch(&mut self, _cfg: ChromeLaunchConfig) -> Result<(), BrowserError> {
        Ok(())
    }
    fn is_running(&self) -> bool {
        true
    }
    async fn navigate(&self, url: &str) -> Result<(), BrowserError> {
        let mut s = self.0.lock().unwrap();
        s.calls.push(format!("navigate {url}"));
        if s.confirm_navigate_fails && !s.published.is_empty() {
            return Err(BrowserError::Other("navigation failed: net::ERR_INVALID_RESPONSE".into()));
        }
        s.url = url.to_string();
        s.reloaded = true;
        Ok(())
    }
    async fn current_url(&self) -> Result<String, BrowserError> {
        Ok("https://x.com/home".into())
    }
    async fn eval_json(&self, js: &str) -> Result<Value, BrowserError> {
        let me = self.clone();
        let mut s = me.0.lock().unwrap();
        let out = if js.contains("toast_link") {
            if let Some(kill) = &s.engage_on_look {
                kill.engage();
            }
            if s.snapshot_errors > 0 && !s.published.is_empty() {
                s.snapshot_errors -= 1;
                return Err(BrowserError::Evaluation("snapshot failed".into()));
            }
            s.snapshot()
        } else if js.contains("posts.push") {
            json!({ "state": s.page, "me": "me", "posts": [] })
        } else if js.contains("const pair =") {
            if !s.found {
                json!({ "page": s.page, "found": false, "text": "", "like": "missing", "bookmark": "missing", "repost": "missing", "follow": "unknown" })
            } else {
                let follow = if s.inline_follow { Self::pair(s.follow, true) } else { "unknown" };
                json!({ "page": s.page, "found": true, "text": "a post", "like": Self::pair(s.like, true), "bookmark": Self::pair(s.bookmark, true), "repost": Self::pair(s.repost, true), "follow": follow })
            }
        } else if js.contains("scrollIntoView") {
            drop(s);
            return Ok(match self.rect_target(js) {
                Some(name) => {
                    let x = TARGETS.iter().find(|(_, n)| *n == name).map(|(x, _)| *x).unwrap_or(99.0);
                    json!({ "x": x, "y": 5.0 })
                }
                None => Value::Null,
            });
        } else if js.contains("return c ? c.innerText : null") {
            if s.composer_open && s.quoting && !s.hide_composer_probe {
                json!(s.composer_text)
            } else {
                Value::Null
            }
        } else if js == crate::publish::shown::reply_field_js() {
            if s.composer_open && !s.hide_composer_probe { json!(s.composer_text) } else { Value::Null }
        } else if js.contains("composeWindow.querySelectorAll") {
            if s.composer_open && s.quoting && !s.composer_text.is_empty() { json!({ "x": 17.0, "y": 5.0 }) } else { Value::Null }
        } else if js.contains("menuitem") && js.contains("map(e =>") {
            if s.menu_open {
                json!([if s.follow { format!("Unfollow @{HANDLE}") } else { format!("Follow @{HANDLE}") }])
            } else {
                json!([])
            }
        } else if js.contains("return !$all(") {
            json!(!s.composer_open)
        } else {
            Value::Null
        };
        Ok(out)
    }
    async fn screenshot_png(&self) -> Result<Vec<u8>, BrowserError> {
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        png.extend(100u32.to_be_bytes());
        png.extend(100u32.to_be_bytes());
        Ok(png)
    }
    async fn ax_tree(&self, _max_depth: Option<u32>) -> Result<Value, BrowserError> {
        Ok(Value::Null)
    }
    async fn click_point(&self, x: f64, _y: f64) -> Result<(), BrowserError> {
        let mut s = self.0.lock().unwrap();
        match TARGETS.iter().find(|(tx, _)| *tx == x) {
            Some((_, name)) => {
                s.calls.push(format!("click {name}"));
                Self::click_effect(&mut s, name);
            }
            None => {
                s.calls.push("click outside".into());
                s.menu_open = false;
            }
        }
        Ok(())
    }
    async fn wheel_scroll(&self, _x: f64, _y: f64, _d: f64) -> Result<(), BrowserError> {
        Ok(())
    }
    async fn insert_text(&self, text: &str) -> Result<(), BrowserError> {
        let mut s = self.0.lock().unwrap();
        s.calls.push(format!("insert {text}"));
        if s.composer_open {
            let mangle = s.mangle_insert;
            s.composer_text = if mangle { format!("{text} (autocorrected)") } else { text.to_string() };
        }
        Ok(())
    }
    async fn set_bounds(&self, _b: WindowBounds) -> Result<(), BrowserError> {
        Ok(())
    }
    async fn get_bounds(&self) -> Result<WindowBounds, BrowserError> {
        Ok(WindowBounds { left: 0, top: 0, width: 560, height: 900 })
    }
    async fn close_gracefully(&mut self) -> Result<(), BrowserError> {
        Ok(())
    }
}

#[derive(Clone)]
pub struct FakeReplyAgent(pub FakeX);

#[async_trait::async_trait]
impl crate::completion::CompletionProvider for FakeReplyAgent {
    fn is_configured(&self, _task: crate::completion::TaskSlot) -> bool {
        true
    }

    async fn complete(&self, req: crate::completion::CompletionRequest) -> Result<crate::completion::Completion, crate::completion::CompletionError> {
        let s = self.0.0.lock().unwrap();
        let approved = req.system.split("never invent text): ").nth(1).and_then(|rest| rest.split('\n').next()).unwrap_or("");
        let text = if req.system.contains("Confirm the approved reply is now visible") {
            if s.published.iter().any(|(_, t)| t == approved) {
                r#"{"action":"posted"}"#
            } else {
                r#"{"action":"give_up","reason":"the reply is not visible yet"}"#
            }
        } else if req.system.contains("Confirm that exact text") {
            if s.composer_text == approved {
                r#"{"action":"text_ok"}"#
            } else {
                r#"{"action":"give_up","reason":"the composer text did not match the approved text; nothing was posted"}"#
            }
        } else if req.system.contains("enter the approved text") {
            r#"{"action":"type"}"#
        } else if req.system.contains("Point at the Reply") {
            r#"{"action":"submit","x":17,"y":5}"#
        } else if !s.composer_open {
            r#"{"action":"click","x":13,"y":5}"#
        } else {
            r#"{"action":"composer_ready"}"#
        };
        Ok(crate::completion::Completion { text: text.into(), model: "fake-reply-agent".into() })
    }
}
