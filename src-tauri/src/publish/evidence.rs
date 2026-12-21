use super::actions::Timing;
use crate::browser::{BrowserDriver, BrowserError};
use crate::control::KillSwitch;
use crate::drafts::attempts::{nfc, Attempt, TextKind};
use crate::drafts::links::post_url;
use crate::selectors::{list, prelude, sel};
use serde::Deserialize;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

const FAILED_READS_ALLOWED: u32 = 3;
const SENT_MESSAGES: [&str; 4] = ["your post was sent", "your reply was sent", "your quote was sent", "your tweet was sent"];
static NEVER: AtomicBool = AtomicBool::new(false);

#[derive(Debug, Clone, Deserialize)]
pub struct Card {
    pub id: String,
    pub handle: String,
    #[serde(default)]
    pub at: Option<i64>,
    #[serde(default)]
    pub text: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Snapshot {
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub me: Option<String>,
    #[serde(default)]
    pub cards: Vec<Card>,
    #[serde(default)]
    pub toast_text: Option<String>,
    #[serde(default)]
    pub toast_link: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Proof {
    pub url: Option<String>,
}

pub fn snapshot_js() -> String {
    format!(
        r#"(() => {{ {prelude}
const hrefHandle = (href) => {{
  const path = (href || '').replace(/^https?:\/\/[^/]+/, '');
  const part = path.split('/').filter(Boolean)[0] || '';
  return /^[A-Za-z0-9_]{{1,15}}$/.test(part) ? part : null;
}};
const link = $all({profile});
let me = hrefHandle(link && link.getAttribute('href'));
if (!me) {{
  const sw = $all({switcher});
  const m = ((sw && (sw.innerText || sw.getAttribute('aria-label'))) || '').match(/@([A-Za-z0-9_]{{1,15}})/);
  me = m ? m[1] : null;
}}
const tweetCards = () => {{
  const out = [];
  const seenIds = new Set();
  for (const cardSel of TW) {{
    for (const a of document.querySelectorAll(cardSel)) {{
      const s = statusOf(a);
      if (!s || seenIds.has(s.id)) continue;
      seenIds.add(s.id);
      out.push({{ a, s }});
    }}
  }}
  return out;
}};
const cards = tweetCards().map(({{ a, s }}) => {{
  const body = $all({text}, a);
  const time = a.querySelector('time');
  const at = Date.parse(time ? time.getAttribute('datetime') || '' : '');
  return {{ id: s.id, handle: s.handle, at: Number.isFinite(at) ? Math.floor(at / 1000) : null, text: body ? body.innerText : '' }};
}});
const toast = $all({toast});
const toastLink = toast ? toast.querySelector('a[href*="/status/"]') : null;
return {{ path: location.pathname, me, cards, toast_text: toast ? toast.innerText : null, toast_link: toastLink ? toastLink.getAttribute('href') : null }};
}})()"#,
        prelude = prelude(),
        profile = list(&sel::PROFILE_LINK),
        switcher = list(&sel::ACCOUNT_SWITCHER),
        text = list(&sel::TWEET_TEXT),
        toast = list(&sel::TOAST),
    )
}

fn fold(text: &str) -> String {
    nfc(text).split_whitespace().collect::<Vec<_>>().join(" ")
}

fn shown_text(shown: &str) -> String {
    let mut text = fold(shown);
    for tail in [" Show more", "…", "..."] {
        if let Some(stripped) = text.strip_suffix(tail) {
            text = stripped.trim_end().to_string();
        }
    }
    text
}

fn same_on_page(sent: &str, shown: &str) -> bool {
    let sent = fold(sent);
    let shown = shown_text(shown);
    sent == shown || (shown.chars().count() >= 24 && sent.starts_with(&shown))
}

impl Snapshot {
    fn proof_of(&self, attempt: &Attempt) -> Option<Proof> {
        self.linked(attempt).or_else(|| self.seen(attempt)).or_else(|| self.says_sent())
    }

    fn linked(&self, attempt: &Attempt) -> Option<Proof> {
        let (handle, id) = self.toast_link.as_deref()?.trim_start_matches("https://x.com").trim_start_matches('/').split_once("/status/")?;
        let id: String = id.chars().take_while(char::is_ascii_digit).collect();
        let by_the_account = handle == "i" || attempt.account.as_deref().is_some_and(|a| a.eq_ignore_ascii_case(handle));
        (by_the_account && !id.is_empty() && id != attempt.submission.target_post_id).then(|| Proof { url: Some(post_url(handle, &id)) })
    }

    fn seen(&self, attempt: &Attempt) -> Option<Proof> {
        let s = &attempt.submission;
        let path = self.path.trim_end_matches('/');
        let first = match s.kind {
            TextKind::Reply if path.ends_with(&format!("/status/{}", s.target_post_id)) => self.cards.iter().position(|c| c.id == s.target_post_id)? + 1,
            TextKind::Quote | TextKind::Post => {
                let account = attempt.account.as_deref()?;
                path.eq_ignore_ascii_case(&format!("/{account}")).then_some(0)?
            }
            _ => return None,
        };
        let card = self.cards[first..].iter().find(|c| self.card_proves(attempt, c))?;
        let handle = attempt.account.as_deref().unwrap_or(card.handle.as_str());
        Some(Proof { url: Some(post_url(handle, &card.id)) })
    }

    fn card_proves(&self, attempt: &Attempt, card: &Card) -> bool {
        let s = &attempt.submission;
        if card.id == s.target_post_id || !same_on_page(&s.text, &card.text) {
            return false;
        }
        match s.kind {
            TextKind::Reply => match attempt.account.as_deref() {
                Some(account) => card.handle.eq_ignore_ascii_case(account),
                None => !card.handle.eq_ignore_ascii_case(&s.target_handle),
            },
            TextKind::Quote | TextKind::Post => {
                attempt.account.as_deref().is_some_and(|account| card.handle.eq_ignore_ascii_case(account)) && card.at.is_some_and(|at| at >= attempt.clicked_at)
            }
        }
    }

    fn says_sent(&self) -> Option<Proof> {
        let first_line = self.toast_text.as_deref()?.trim().lines().next()?.trim().trim_end_matches('.').to_lowercase();
        SENT_MESSAGES.contains(&first_line.as_str()).then_some(Proof { url: None })
    }
}

pub struct Lookout<'a> {
    pub d: &'a dyn BrowserDriver,
    pub kill: &'a KillSwitch,
    pub t: Timing,
}

impl Lookout<'_> {
    async fn nap(&self, ms: u64) {
        if ms > 0 {
            self.kill.sleep(Duration::from_millis(ms), &NEVER).await;
        }
    }

    async fn snapshot(&self) -> Result<Snapshot, BrowserError> {
        let raw = self.d.eval_json(&snapshot_js()).await?;
        serde_json::from_value(raw).map_err(|e| BrowserError::Evaluation(format!("unexpected page snapshot: {e}")))
    }

    pub async fn account(&self) -> Option<String> {
        self.snapshot().await.ok()?.me
    }

    pub async fn proof_of(&self, attempt: &Attempt) -> Option<Proof> {
        let first = self.t.polls.clamp(1, 4);
        if let Some(proof) = self.watch(attempt, first).await {
            return Some(proof);
        }
        let s = &attempt.submission;
        let page = match s.kind {
            TextKind::Reply => post_url(&s.target_handle, &s.target_post_id),
            TextKind::Quote | TextKind::Post => format!("https://x.com/{}", attempt.account.as_deref()?),
        };
        if self.kill.is_engaged() {
            return None;
        }
        if let Err(e) = self.d.navigate(&page).await {
            log::warn!("could not reload {page} to confirm the post ({e}); rechecking the page that is already open");
        } else {
            self.nap(self.t.settle_ms.saturating_mul(2)).await;
        }
        self.watch(attempt, self.t.polls).await
    }

    async fn watch(&self, attempt: &Attempt, polls: u32) -> Option<Proof> {
        let mut failed_reads = 0;
        for _ in 0..polls {
            match self.snapshot().await {
                Ok(page) => {
                    if let Some(proof) = page.proof_of(attempt) {
                        return Some(proof);
                    }
                }
                Err(_) => failed_reads += 1,
            }
            if self.kill.is_engaged() || failed_reads >= FAILED_READS_ALLOWED {
                return None;
            }
            self.nap(self.t.poll_ms).await;
        }
        None
    }
}

#[cfg(test)]
#[path = "evidence_tests.rs"]
mod tests;
