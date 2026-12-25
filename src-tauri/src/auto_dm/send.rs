use super::drafts;
use crate::browser::health::BrowserState;
use crate::browser::BrowserDriver;
use crate::drafts::attempts::nfc;
use crate::publish::executor::{JobResult, PublishEnv};
use crate::publish::gate::Approval;
use crate::publish::nav_heal::open_url;
use crate::publish::posting::NotPosted;
use crate::selectors::{list, prelude, Selector};
use serde::Deserialize;
use serde_json::json;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

static NEVER: AtomicBool = AtomicBool::new(false);
const OPEN_CHAT: Selector = Selector { name: "OPEN_CHAT", primary: "[data-testid=\"sendDMFromProfile\"]", fallbacks: &[] };
const COMPOSER: Selector = Selector { name: "CHAT_COMPOSER", primary: "[data-testid=\"dmComposerTextInput\"]", fallbacks: &["[data-testid=\"dm-composer-textarea\"]"] };
const SEND: Selector = Selector { name: "CHAT_SEND", primary: "[data-testid=\"dmComposerSendButton\"]", fallbacks: &["[data-testid=\"dm-composer-send-button\"]"] };
const MESSAGE: Selector = Selector { name: "CHAT_MESSAGE", primary: "[data-testid=\"messageEntry\"]", fallbacks: &["[data-testid^=\"message-text-\"]"] };
const PAUSED: &str = "Everything is paused. Resume it and send again.";

#[derive(Debug, Clone, Copy, Deserialize)]
struct Spot {
    x: f64,
    y: f64,
}

#[derive(Debug, Clone, Deserialize)]
struct Chat {
    state: String,
    path: String,
    passcode: bool,
    open: Option<Spot>,
    composer: Option<Spot>,
    typed: String,
    send: Option<Spot>,
    messages: Vec<String>,
}

pub(super) fn chat_js() -> String {
    format!(
        r#"(() => {{ {prelude}
const spot = (sels, usable) => {{
  for (const s of sels) for (const el of document.querySelectorAll(s)) {{
    if (!visible(el) || (usable && (el.disabled || el.getAttribute('aria-disabled') === 'true'))) continue;
    const r = el.getBoundingClientRect();
    return {{ x: r.left + r.width / 2, y: r.top + r.height / 2 }};
  }}
  return null;
}};
const words = (el) => {{
  const copy = el.cloneNode(true);
  for (const img of copy.querySelectorAll('img[alt]')) img.replaceWith(img.alt);
  return copy.textContent || '';
}};
const box = $all({composer});
const rows = {message}.map(s => [...document.querySelectorAll(s)]).find(found => found.length) || [];
return {{
  state: pageState(),
  path: location.pathname,
  passcode: /\/(pin|passcode)(\/|$)/.test(location.pathname) || (!box && /(enter|confirm) your (passcode|pin)|(passcode|pin) eingeben/i.test((document.body || {{}}).innerText || '')),
  open: spot({open}, true),
  composer: spot({composer}, false),
  typed: !box ? '' : 'value' in box ? box.value : words(box),
  send: spot({send}, true),
  messages: rows.map(words)
}};
}})()"#,
        prelude = prelude(),
        open = list(&OPEN_CHAT),
        composer = list(&COMPOSER),
        send = list(&SEND),
        message = list(&MESSAGE),
    )
}

fn select_typed_js() -> String {
    format!("(() => {{ {} const box = $all({}); if (!box) return false; box.focus(); return document.execCommand('selectAll'); }})()", prelude(), list(&COMPOSER))
}

fn plain(text: &str) -> String {
    nfc(text).chars().filter(|c| !c.is_whitespace() && *c != '\u{fe0f}').flat_map(char::to_lowercase).collect()
}

fn split_link(word: &str) -> Option<(&str, &str)> {
    let host_of = |link| str::trim_start_matches(link, "www.").split(['/', '?', '#', ')']).next();
    if let Some(at) = word.find("https://").or_else(|| word.find("http://")) {
        let (_, link) = word[at..].split_once("://")?;
        return Some((&word[..at], host_of(link)?));
    }
    host_of(word).filter(|host| host.len() < word.len() && host.contains('.')).map(|host| ("", host))
}

fn shows(message: &str, text: &str) -> bool {
    let message = plain(message);
    let mut parts = vec![String::new()];
    for word in text.split_whitespace() {
        let (own_words, host) = split_link(word).map_or((word, None), |(before, host)| (before, Some(host)));
        parts.last_mut().into_iter().for_each(|part| part.push_str(&plain(own_words)));
        if let Some(host) = host {
            parts.extend([plain(host), String::new()]);
        }
    }
    let mut from = 0;
    parts.iter().all(|part| match message[from..].find(part.as_str()) {
        Some(at) => {
            from += at + part.len();
            true
        }
        None => false,
    })
}

impl Chat {
    fn times(&self, text: &str) -> usize {
        self.messages.iter().filter(|m| shows(m, text)).count()
    }

    fn blocked(&self) -> Option<String> {
        if self.passcode {
            return Some("X asks for the passcode of your messages. Enter it in the X window, then send again.".into());
        }
        BrowserState::from_page_state(&self.state).map(|halt| halt.message().to_string())
    }
}

struct Messenger<'a> {
    env: &'a PublishEnv<'a>,
    draft_id: &'a str,
    handle: &'a str,
    text: &'a str,
}

impl Messenger<'_> {
    async fn look(&self, d: &dyn BrowserDriver) -> Result<Chat, NotPosted> {
        let raw = d.eval_json(&chat_js()).await?;
        serde_json::from_value(raw).map_err(|e| NotPosted::because(format!("X gave an unexpected message page: {e}")))
    }

    async fn wait_for(&self, d: &dyn BrowserDriver, ready: impl Fn(&Chat) -> bool) -> Result<Result<Chat, Chat>, NotPosted> {
        let mut looks = self.env.timing.polls * 2;
        loop {
            let chat = self.look(d).await?;
            if let Some(why) = chat.blocked() {
                return Err(NotPosted::because(why));
            }
            if ready(&chat) {
                return Ok(Ok(chat));
            }
            looks = looks.saturating_sub(1);
            if looks == 0 {
                return Ok(Err(chat));
            }
            self.env.kill.sleep(Duration::from_millis(self.env.timing.poll_ms), &NEVER).await;
            if self.env.kill.is_engaged() {
                return Err(NotPosted::because(PAUSED));
            }
        }
    }

    async fn deliver(&self) -> Result<bool, NotPosted> {
        let profile = format!("https://x.com/{}", self.handle);
        open_url(self.env.browser, &profile, self.env.kill, self.env.relaunch).await.map_err(NotPosted::because)?;
        let d = self.env.browser.lock().await;
        let mut chat = self.open_chat(&*d).await?;
        if drafts::was_clicked(&self.env.db.lock().unwrap(), self.draft_id)? {
            chat = self.wait_for(&*d, |c| c.times(self.text) > 0).await?.unwrap_or_else(|c| c);
            if chat.times(self.text) > 0 {
                return Ok(true);
            }
            drafts::forget_click(&self.env.db.lock().unwrap(), self.draft_id)?;
        }
        let send = self.write(&*d, &chat).await?;
        let before = self.look(&*d).await?.times(self.text);
        if self.env.kill.is_engaged() {
            return Err(NotPosted::because(PAUSED));
        }
        drafts::record_click(&self.env.db.lock().unwrap(), self.draft_id)?;
        d.click_point(send.x, send.y).await?;
        let gone = |c: &Chat| c.times(self.text) > before && c.typed.trim().is_empty();
        if self.wait_for(&*d, gone).await?.is_err() {
            log::warn!("X did not show the message for draft {} at once; the app loads the chat again", self.draft_id);
        }
        drop(d);
        open_url(self.env.browser, &format!("https://x.com{}", chat.path), self.env.kill, self.env.relaunch).await.map_err(NotPosted::because)?;
        let d = self.env.browser.lock().await;
        Ok(self.wait_for(&*d, |c| c.path == chat.path && c.times(self.text) > before).await?.is_ok())
    }

    async fn open_chat(&self, d: &dyn BrowserDriver) -> Result<Chat, NotPosted> {
        let on_profile = |c: &Chat| c.path.trim_matches('/').eq_ignore_ascii_case(self.handle);
        let Ok(Chat { open: Some(open), .. }) = self.wait_for(d, |c| on_profile(c) && c.open.is_some()).await? else {
            return Err(NotPosted::because(format!("X shows no Message button for @{}. This person does not accept messages from you.", self.handle)));
        };
        d.click_point(open.x, open.y).await?;
        self.wait_for(d, |c| !on_profile(c) && c.composer.is_some())
            .await?
            .map_err(|_| NotPosted::because(format!("The chat with @{} did not open. Nothing was sent.", self.handle)))
    }

    async fn write(&self, d: &dyn BrowserDriver, chat: &Chat) -> Result<Spot, NotPosted> {
        let Some(composer) = chat.composer else {
            return Err(NotPosted::because("The message field is not on the page. Nothing was sent."));
        };
        d.click_point(composer.x, composer.y).await?;
        if !chat.typed.trim().is_empty() {
            d.eval_json(&select_typed_js()).await?;
        }
        d.insert_text(self.text).await?;
        let ready = self.wait_for(d, |c| c.send.is_some() && plain(&c.typed) == plain(self.text)).await?;
        match ready {
            Ok(Chat { send: Some(send), .. }) => Ok(send),
            Ok(_) | Err(Chat { send: None, .. }) => Err(NotPosted::because("The Send button did not become ready. Nothing was sent.")),
            Err(_) => Err(NotPosted::because("The text in the message field is not the text that you confirmed. Nothing was sent.")),
        }
    }
}

pub async fn execute(env: &PublishEnv<'_>, a: &Approval) -> JobResult {
    let Some((draft_id, text)) = a.dm() else {
        return JobResult { ok: false, message: Some("This approval is not a message.".into()), published_post_id: None };
    };
    let delivered = Messenger { env, draft_id, handle: a.handle(), text }.deliver().await;
    let db = env.db.lock().unwrap();
    let stored = match delivered {
        Ok(true) => drafts::mark_sent(&db, env.profile_id, draft_id),
        Ok(false) => drafts::close(&db, env.profile_id, draft_id, "X did not show the message."),
        Err(why) => drafts::close(&db, env.profile_id, draft_id, why.reason()),
    };
    let (ok, message) = match stored {
        Ok(d) => (d.status == "sent", d.error_message),
        Err(e) => (false, Some(format!("The result could not be stored: {e}"))),
    };
    let title = format!("Message to @{}", a.handle());
    crate::activity::record(&db, env.profile_id, "publish", &title, Some(message.as_deref().unwrap_or("Sent")), Some(ok), None);
    drop(db);
    let (kind, head) = if ok { ("publish_done", "Message sent") } else { ("publish_failed", "Message not sent") };
    env.sink.emit("notify", json!({ "kind": kind, "title": head, "body": message.as_deref().unwrap_or(&title) }));
    JobResult { ok, message, published_post_id: None }
}

#[cfg(test)]
#[path = "send_tests.rs"]
mod tests;
