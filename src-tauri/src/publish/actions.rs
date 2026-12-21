//! Page-level steps for the six engagement actions. Every state-changing step reads the page state
//! first and again after, so repeating a step is safe (like never un-likes, repost never un-reposts).
//! Clicks go through real CDP mouse events at the element's centre; text goes through `insert_text`.

use super::evidence::Lookout;
use super::posting::{Ledger, NotPosted, PostButton, PostResult};
use crate::browser::{BrowserDriver, BrowserError};
use crate::completion::{CompletionProvider, TaskSlot};
use crate::control::KillSwitch;
use crate::drafts::bundle::ActionKind;
use crate::selectors::{self, sel, Selector};
use serde::Deserialize;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::Duration;

static NEVER: AtomicBool = AtomicBool::new(false);

#[derive(Debug, Clone, Copy)]
pub struct Timing {
    pub poll_ms: u64,
    pub polls: u32,
    pub settle_ms: u64,
}

impl Timing {
    pub const LIVE: Timing = Timing { poll_ms: 400, polls: 12, settle_ms: 700 };
    pub const INSTANT: Timing = Timing { poll_ms: 0, polls: 6, settle_ms: 0 };
}

#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    Done { detail: Option<String> },
    AlreadyDone,
    Failed(String),
}

impl Outcome {
    fn done() -> Self {
        Outcome::Done { detail: None }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct Probe {
    pub page: String,
    pub found: bool,
    #[serde(default)]
    pub text: String,
    pub like: String,
    pub bookmark: String,
    pub repost: String,
    pub follow: String,
}

pub struct Page<'a> {
    pub d: &'a dyn BrowserDriver,
    pub post_id: &'a str,
    pub handle: &'a str,
    pub t: Timing,
    pub kill: &'a KillSwitch,
    /// Vision fallback for controls whose selector no longer matches. Only set when a model is routed.
    pub vision: Option<&'a dyn CompletionProvider>,
    pub vision_hits: AtomicU32,
}

fn err(e: BrowserError) -> String {
    e.to_string()
}

impl Page<'_> {
    async fn nap(&self, ms: u64) -> bool {
        ms == 0 || self.kill.sleep(Duration::from_millis(ms), &NEVER).await
    }

    pub async fn probe(&self) -> Result<Probe, BrowserError> {
        let v = self.d.eval_json(&selectors::probe_js(self.post_id)).await?;
        serde_json::from_value(v).map_err(|e| BrowserError::Evaluation(format!("unexpected probe payload: {e}")))
    }

    async fn rect(&self, scope: Option<&str>, s: &Selector, needle: Option<&str>) -> Result<Option<(f64, f64)>, BrowserError> {
        let v = self.d.eval_json(&selectors::rect_js(scope, s, needle)).await?;
        Ok(match (v.get("x").and_then(|x| x.as_f64()), v.get("y").and_then(|y| y.as_f64())) {
            (Some(x), Some(y)) => Some((x, y)),
            _ => None,
        })
    }

    /// Scrolls the element into view, waits briefly, then clicks its centre. When the selector finds nothing and a
    /// browser-navigation model is routed, asks it to point at the control from a screenshot (LLM-20).
    /// `false` when it is not on the page.
    async fn click(&self, scope: Option<&str>, s: &Selector, needle: Option<&str>) -> Result<bool, BrowserError> {
        self.click_with(scope, s, needle, true).await
    }

    async fn click_with(&self, scope: Option<&str>, s: &Selector, needle: Option<&str>, look: bool) -> Result<bool, BrowserError> {
        let found = match self.rect(scope, s, needle).await? {
            Some(p) => Some(p),
            None if look => self.look_for(s, needle).await,
            None => None,
        };
        let Some((x, y)) = found else { return Ok(false) };
        self.nap(self.t.settle_ms / 2).await;
        self.d.click_point(x, y).await?;
        self.nap(self.t.settle_ms).await;
        Ok(true)
    }

    async fn look_for(&self, s: &Selector, needle: Option<&str>) -> Option<(f64, f64)> {
        let provider = self.vision.filter(|p| p.is_configured(TaskSlot::BrowserNavigation))?;
        let what = s.name.to_lowercase().replace('_', " ");
        let goal = match needle {
            Some(n) => format!("the \"{n}\" menu item ({what})"),
            None => format!("the {what} control"),
        };
        let goal = format!("{goal} belonging to the post by @{} (post id {})", self.handle, self.post_id);
        let found = super::vision::locate(provider, self.d, self.kill, &goal).await.ok()?;
        self.vision_hits.fetch_add(1, Ordering::Relaxed);
        Some(found)
    }

    pub fn vision_used(&self) -> u32 {
        self.vision_hits.load(Ordering::Relaxed)
    }

    async fn wait_probe(&self, want: impl Fn(&Probe) -> bool) -> Result<bool, String> {
        for _ in 0..self.t.polls {
            if let Ok(p) = self.probe().await {
                if want(&p) {
                    return Ok(true);
                }
            }
            if self.kill.is_engaged() {
                return Err("stopped by the kill switch".into());
            }
            self.nap(self.t.poll_ms).await;
        }
        Ok(false)
    }

    async fn wait_eval_bool(&self, script: &str, want: bool) -> Result<bool, NotPosted> {
        for _ in 0..self.t.polls {
            if let Ok(v) = self.d.eval_json(script).await {
                if v.as_bool() == Some(want) || (want && v.is_string()) {
                    return Ok(true);
                }
            }
            if self.kill.is_engaged() {
                return Err(NotPosted::because("stopped by the kill switch before submitting"));
            }
            self.nap(self.t.poll_ms).await;
        }
        Ok(false)
    }

    pub async fn perform_toggle(&self, kind: ActionKind, undo: bool) -> Outcome {
        match self.toggle(kind, undo).await {
            Ok(o) => o,
            Err(e) => Outcome::Failed(e),
        }
    }

    async fn toggle(&self, kind: ActionKind, undo: bool) -> Result<Outcome, String> {
        let p = self.probe().await.map_err(err)?;
        if !p.found {
            return Ok(Outcome::Failed("the post is not on the page".into()));
        }
        let (state, on, off): (&str, &Selector, &Selector) = match kind {
            ActionKind::Like => (&p.like, &sel::LIKE, &sel::UNLIKE),
            ActionKind::Bookmark => (&p.bookmark, &sel::BOOKMARK, &sel::UNBOOKMARK),
            ActionKind::Repost => (&p.repost, &sel::RETWEET, &sel::UNRETWEET),
            ActionKind::Follow => return self.follow(&p.follow, undo).await,
            _ => return Ok(Outcome::Failed("not a toggle action".into())),
        };
        let wanted = if undo { "todo" } else { "done" };
        if state == wanted {
            return Ok(Outcome::AlreadyDone);
        }
        if state == "missing" {
            return Ok(Outcome::Failed(format!("the {} button was not found on this post", kind.as_str())));
        }
        let target = if undo { off } else { on };
        if !self.click(Some(self.post_id), target, None).await.map_err(err)? {
            return Ok(Outcome::Failed(format!("the {} button was not clickable", kind.as_str())));
        }
        if kind == ActionKind::Repost {
            let confirm = if undo { &sel::UNRETWEET_CONFIRM } else { &sel::RETWEET_CONFIRM };
            if !self.click(None, confirm, None).await.map_err(err)? {
                return Ok(Outcome::Failed("the repost confirmation menu did not appear".into()));
            }
        }
        let ok = self
            .wait_probe(|p| match kind {
                ActionKind::Like => p.like == wanted,
                ActionKind::Bookmark => p.bookmark == wanted,
                _ => p.repost == wanted,
            })
            .await?;
        Ok(if ok { Outcome::done() } else { Outcome::Failed(format!("{} did not register on the page", kind.as_str())) })
    }

    /// Inline follow button when the card renders one, otherwise the post's caret menu.
    async fn follow(&self, inline: &str, undo: bool) -> Result<Outcome, String> {
        let wanted = if undo { "todo" } else { "done" };
        match inline {
            "done" | "todo" => {
                if inline == wanted {
                    return Ok(Outcome::AlreadyDone);
                }
                let target = if undo { &sel::UNFOLLOW } else { &sel::FOLLOW };
                if !self.click(Some(self.post_id), target, None).await.map_err(err)? {
                    return Ok(Outcome::Failed("the follow button was not clickable".into()));
                }
                if undo {
                    self.click_with(None, &sel::UNFOLLOW_CONFIRM, None, false).await.map_err(err)?;
                }
                let ok = self.wait_probe(|p| p.follow == wanted).await?;
                Ok(if ok { Outcome::done() } else { Outcome::Failed("follow did not register on the page".into()) })
            }
            _ => self.follow_via_menu(undo).await,
        }
    }

    async fn follow_via_menu(&self, undo: bool) -> Result<Outcome, String> {
        if !self.click(Some(self.post_id), &sel::CARET, None).await.map_err(err)? {
            return Ok(Outcome::Failed("no follow control was found for this author".into()));
        }
        let texts = self.d.eval_json(&selectors::menu_texts_js()).await.map_err(err)?;
        let lower: Vec<String> = texts.as_array().map(|a| a.iter().filter_map(|t| t.as_str()).map(|t| t.to_lowercase()).collect()).unwrap_or_default();
        let handle = self.handle.to_lowercase();
        let following = lower.iter().any(|t| t.starts_with("unfollow") && t.contains(&format!("@{handle}")));
        let followable = lower.iter().any(|t| t.starts_with("follow") && t.contains(&format!("@{handle}")));
        let _ = self.d.click_point(1.0, 1.0).await;
        if undo && !following || !undo && following {
            return Ok(Outcome::AlreadyDone);
        }
        if !undo && !followable || undo && !following {
            return Ok(Outcome::Failed("the author menu has no follow option (you may not be able to follow this account)".into()));
        }
        if !self.click(Some(self.post_id), &sel::CARET, None).await.map_err(err)? {
            return Ok(Outcome::Failed("the author menu could not be reopened".into()));
        }
        let needle = format!("{}follow @{handle}", if undo { "un" } else { "" });
        if !self.click(None, &sel::MENU_ITEM, Some(&needle)).await.map_err(err)? {
            return Ok(Outcome::Failed("the follow menu item was not clickable".into()));
        }
        if undo {
            self.click_with(None, &sel::UNFOLLOW_CONFIRM, None, false).await.map_err(err)?;
        }
        Ok(Outcome::Done { detail: Some("via the author menu".into()) })
    }

    pub async fn perform_text(&self, kind: ActionKind, text: &str, ledger: &Ledger<'_>) -> Result<PostResult, NotPosted> {
        let eyes = Lookout { d: self.d, kill: self.kill, t: self.t };
        let button = self.write_text(kind, text).await?;
        let pressed = ledger.press(self.d, button, &eyes).await?;
        let mut proof = eyes.proof_of(pressed.attempt()).await;
        if proof.is_none() && kind == ActionKind::Reply {
            match super::reply_agent::confirm_posted(self.vision, self.d, self.kill, self.handle, self.post_id, text).await {
                Ok(true) => proof = eyes.proof_of(pressed.attempt()).await,
                Ok(false) => log::warn!("reply agent did not see the posted reply under the target post"),
                Err(e) => log::warn!("reply agent could not confirm the posted reply ({})", e.reason()),
            }
        }
        Ok(ledger.finish(&pressed, proof))
    }

    async fn write_text(&self, kind: ActionKind, text: &str) -> Result<PostButton, NotPosted> {
        if kind == ActionKind::Reply {
            return super::reply_agent::prepare_reply(self.vision, self.d, self.kill, self.handle, self.post_id, text).await;
        }
        if !self.click(Some(self.post_id), &sel::RETWEET, None).await? {
            return Err(NotPosted::because("the repost menu was not found"));
        }
        if !self.click(None, &sel::MENU_ITEM, Some("quote")).await? {
            return Err(NotPosted::because("the Quote option was not found in the menu"));
        }
        let composer = selectors::composer_text_js();
        if !self.wait_eval_bool(&composer, true).await? {
            return Err(NotPosted::because("the composer did not open"));
        }
        self.d.insert_text(text).await?;
        self.nap(self.t.settle_ms).await;
        let norm = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
        let read_back = self.d.eval_json(&composer).await?;
        if read_back.as_str().map(norm).as_deref() != Some(norm(text).as_str()) {
            return Err(NotPosted::because("the composer text did not match the approved text; nothing was posted"));
        }
        if !self.wait_eval_bool(&selectors::submit_ready_js(), true).await? {
            return Err(NotPosted::because("the post button never became ready"));
        }
        let rect = self.d.eval_json(&selectors::submit_rect_js()).await?;
        let (Some(x), Some(y)) = (rect.get("x").and_then(|v| v.as_f64()), rect.get("y").and_then(|v| v.as_f64())) else {
            return Err(NotPosted::because("the post button could not be located"));
        };
        if self.kill.is_engaged() {
            return Err(NotPosted::because("stopped by the kill switch before submitting"));
        }
        Ok(PostButton { x, y })
    }
}
