use super::actions::Timing;
use super::attempts::{Attempt, TextKind};
use crate::browser::{BrowserDriver, BrowserError};
use crate::control::KillSwitch;
use crate::drafts::repo::post_url;
use crate::selectors::{list, prelude, sel};
use crate::util::now_epoch_secs;
use serde::Deserialize;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

const X_HOME: &str = "https://x.com/home";
const CLOCK_TOLERANCE_SECS: i64 = 600;
const SAME_TEXT_DAY_SECS: i64 = 86_400;
const CUT_TEXT_MIN_CHARS: usize = 60;
const SCROLL_STEP: f64 = 700.0;
static NEVER: AtomicBool = AtomicBool::new(false);

#[derive(Debug, Clone, Deserialize)]
pub struct Card {
    pub id: String,
    pub handle: String,
    #[serde(default)]
    pub at: Option<i64>,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub labelled: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Snapshot {
    pub page: String,
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub me: Option<String>,
    #[serde(default)]
    pub cards: Vec<Card>,
    #[serde(default)]
    pub toast_text: Option<String>,
    #[serde(default)]
    pub toast_post_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Sighting {
    Found { url: Option<String> },
    Absent,
    Unclear,
}

#[derive(Debug, PartialEq, Eq)]
enum View {
    Found(String),
    Similar,
    OlderPostsReached,
    Nothing,
}

pub fn snapshot_js() -> String {
    format!(
        r#"(() => {{ {prelude}
const link = $all({profile});
const me = link ? (link.getAttribute('href') || '').split('/')[1] || null : null;
const cards = feedCards().map(({{ a, s }}) => {{
  const body = $all({text}, a);
  const at = Date.parse(cardTime(a, s.link) || '');
  return {{ id: s.id, handle: s.handle, at: Number.isFinite(at) ? Math.floor(at / 1000) : null, text: body ? body.innerText : '', labelled: !!$all({label}, a) }};
}});
const toast = $all({toast});
const toastLink = toast ? toast.querySelector('a[href*="/status/"]') : null;
const toastPost = toastLink ? (toastLink.getAttribute('href') || '').match(/\/status\/(\d+)/) : null;
return {{ page: pageState(), path: location.pathname, me, cards, toast_text: toast ? toast.innerText : null, toast_post_id: toastPost ? toastPost[1] : null }};
}})()"#,
        prelude = prelude(),
        profile = list(&sel::PROFILE_LINK),
        text = list(&sel::TWEET_TEXT),
        label = list(&sel::SOCIAL_CONTEXT),
        toast = list(&sel::TOAST),
    )
}

fn looks_like_a_link(word: &str) -> bool {
    let chars: Vec<char> = word.chars().collect();
    word.contains("://") || chars.windows(3).any(|w| w[0].is_alphanumeric() && w[1] == '.' && w[2].is_alphanumeric())
}

fn words(text: &str) -> Vec<String> {
    text.split_whitespace()
        .filter(|w| !looks_like_a_link(w))
        .map(|w| w.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase())
        .filter(|w| !w.is_empty())
        .collect()
}

fn same_text(wanted: &[String], shown: &[String]) -> bool {
    let (wanted, shown) = (wanted.join(" "), shown.join(" "));
    !wanted.is_empty() && (wanted == shown || (shown.chars().count() >= CUT_TEXT_MIN_CHARS && wanted.starts_with(&shown)))
}

fn similar_text(wanted: &[String], shown: &[String]) -> bool {
    let hits = wanted.iter().filter(|w| shown.contains(w)).count();
    hits > 0 && hits * 10 >= wanted.len() * 6
}

impl Snapshot {
    fn own_cards(&self) -> impl Iterator<Item = &Card> {
        self.cards.iter().filter(|c| self.me.as_deref().is_some_and(|me| me.eq_ignore_ascii_case(&c.handle)))
    }

    fn url_of(&self, id: &str) -> String {
        post_url(self.me.as_deref().unwrap_or_default(), id)
    }

    fn view(&self, text: &str, clicked_at: i64) -> View {
        let wanted = words(text);
        if wanted.is_empty() {
            return View::Similar;
        }
        let since = clicked_at - CLOCK_TOLERANCE_SECS;
        let mut similar = false;
        for card in self.own_cards() {
            let shown = words(&card.text);
            let same = same_text(&wanted, &shown);
            if same && card.at.is_some_and(|at| at >= since) {
                return View::Found(self.url_of(&card.id));
            }
            similar |= same && card.at.is_none_or(|at| at >= since - SAME_TEXT_DAY_SECS);
            similar |= similar_text(&wanted, &shown) && card.at.is_none_or(|at| at >= since);
        }
        if similar {
            return View::Similar;
        }
        match self.own_cards().filter(|c| !c.labelled).last().and_then(|c| c.at) {
            Some(at) if at < since => View::OlderPostsReached,
            _ => View::Nothing,
        }
    }

    fn proof_of(&self, attempt: &Attempt) -> Option<Sighting> {
        if let Some(id) = self.toast_post_id.as_deref().filter(|id| *id != attempt.submission.target_post_id) {
            return Some(Sighting::Found { url: Some(self.url_of(id)) });
        }
        if let View::Found(url) = self.view(&attempt.submission.text, attempt.clicked_at) {
            return Some(Sighting::Found { url: Some(url) });
        }
        let says_sent = self.toast_text.as_deref().is_some_and(|t| words(t).join(" ").contains("was sent"));
        says_sent.then_some(Sighting::Found { url: None })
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

    pub async fn earlier_reply_below(&self, text: &str) -> Result<Option<String>, BrowserError> {
        let page = self.snapshot().await?;
        let wanted = words(text);
        let earlier = page.own_cards().find(|c| same_text(&wanted, &words(&c.text)));
        Ok(earlier.map(|c| page.url_of(&c.id)))
    }

    pub async fn result_of(&self, attempt: &Attempt) -> Sighting {
        for _ in 0..self.t.polls.saturating_mul(2) {
            if let Some(proof) = self.snapshot().await.ok().and_then(|page| page.proof_of(attempt)) {
                return proof;
            }
            if self.kill.is_engaged() {
                return Sighting::Unclear;
            }
            self.nap(self.t.poll_ms).await;
        }
        self.look_for(attempt).await
    }

    pub async fn look_for(&self, attempt: &Attempt) -> Sighting {
        match self.search(attempt).await {
            Ok(sighting) => sighting,
            Err(e) => {
                log::warn!("could not look for the earlier text of draft {}: {e}", attempt.submission.draft_id);
                Sighting::Unclear
            }
        }
    }

    async fn search(&self, attempt: &Attempt) -> Result<Sighting, BrowserError> {
        let s = &attempt.submission;
        if s.kind == TextKind::Reply {
            self.open(&post_url(&s.target_handle, &s.target_post_id)).await?;
            for _ in 0..self.t.polls {
                if let View::Found(url) = self.snapshot().await?.view(&s.text, attempt.clicked_at) {
                    return Ok(Sighting::Found { url: Some(url) });
                }
                if self.kill.is_engaged() {
                    return Ok(Sighting::Unclear);
                }
                self.nap(self.t.poll_ms).await;
            }
        }
        let Some(me) = self.own_handle().await? else { return Ok(Sighting::Unclear) };
        let path = if s.kind == TextKind::Reply { format!("/{me}/with_replies") } else { format!("/{me}") };
        self.open(&format!("https://x.com{path}")).await?;
        self.search_profile(attempt, &path).await
    }

    async fn search_profile(&self, attempt: &Attempt, path: &str) -> Result<Sighting, BrowserError> {
        let mut older_posts_seen = false;
        for _ in 0..self.t.polls.saturating_mul(3) {
            if self.kill.is_engaged() {
                return Ok(Sighting::Unclear);
            }
            let page = self.snapshot().await?;
            if page.page != "ok" {
                return Ok(Sighting::Unclear);
            }
            if page.path.trim_end_matches('/').eq_ignore_ascii_case(path) {
                match page.view(&attempt.submission.text, attempt.clicked_at) {
                    View::Found(url) => return Ok(Sighting::Found { url: Some(url) }),
                    View::Similar => return Ok(Sighting::Unclear),
                    View::OlderPostsReached if older_posts_seen => return Ok(self.absent_if_x_had_time(attempt)),
                    View::OlderPostsReached => older_posts_seen = true,
                    View::Nothing => {
                        older_posts_seen = false;
                        if !page.cards.is_empty() {
                            self.d.wheel_scroll(640.0, 450.0, SCROLL_STEP).await?;
                        }
                    }
                }
            }
            self.nap(self.t.poll_ms).await;
        }
        Ok(Sighting::Unclear)
    }

    fn absent_if_x_had_time(&self, attempt: &Attempt) -> Sighting {
        if now_epoch_secs() - attempt.clicked_at < self.t.show_secs {
            Sighting::Unclear
        } else {
            Sighting::Absent
        }
    }

    async fn open(&self, url: &str) -> Result<(), BrowserError> {
        self.d.navigate(url).await?;
        self.nap(self.t.settle_ms.saturating_mul(4)).await;
        Ok(())
    }

    async fn own_handle(&self) -> Result<Option<String>, BrowserError> {
        if let Some(me) = self.snapshot().await?.me {
            return Ok(Some(me));
        }
        self.open(X_HOME).await?;
        for _ in 0..self.t.polls {
            if let Some(me) = self.snapshot().await?.me {
                return Ok(Some(me));
            }
            self.nap(self.t.poll_ms).await;
        }
        Ok(None)
    }
}

#[cfg(test)]
#[path = "evidence_tests.rs"]
mod tests;
