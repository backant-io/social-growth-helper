use super::actions::Timing;
use crate::browser::{BrowserDriver, BrowserError};
use crate::control::KillSwitch;
use crate::creator::drafts::extract_status_id_from_url;
use crate::drafts::attempts::{nfc, Attempt, TextKind, REPLIES_TAB};
use crate::drafts::links::post_url;
use crate::selectors::{list, prelude, sel};
use serde::Deserialize;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

const SHOWN_TEXT_JS: &str = r#"
const shownText = (node) => {
  if (node.nodeType === Node.TEXT_NODE) return node.data;
  if (node.nodeName === 'IMG') return /\p{Emoji}/u.test(node.alt) ? node.alt : '';
  if (node.nodeName === 'BR') return '\n';
  if (node.nodeType !== Node.ELEMENT_NODE) return '';
  const text = node.querySelector('img') ? [...node.childNodes].map(shownText).join('') : node.innerText || '';
  return getComputedStyle(node).display.startsWith('inline') ? text : `\n${text}\n`;
};
"#;

const FAILED_READS_ALLOWED: u32 = 3;
const CLOCK_DIFFERENCE_SECS: i64 = 3600;
const EMOJI_STYLE_MARK: char = '\u{FE0F}';
const SENT_MESSAGES: [&str; 6] =
    ["your post was sent", "your reply was sent", "your quote was sent", "your tweet was sent", "dein post wurde gesendet", "deine antwort wurde gesendet"];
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

impl Card {
    fn is_directly_after(&self, attempt: &Attempt) -> bool {
        self.at.is_some_and(|at| (0..=CLOCK_DIFFERENCE_SECS).contains(&(at - attempt.clicked_at)))
    }

    fn can_be_directly_after(&self, attempt: &Attempt) -> bool {
        self.at.is_none_or(|at| (at - attempt.clicked_at).abs() <= CLOCK_DIFFERENCE_SECS)
    }

    fn secs_from(&self, attempt: &Attempt) -> i64 {
        self.at.map_or(i64::MAX, |at| (at - attempt.clicked_at).abs())
    }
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

fn has_link(proof: &Option<Proof>) -> bool {
    proof.as_ref().is_some_and(|p| p.url.is_some())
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
{SHOWN_TEXT_JS}const cards = tweetCards().map(({{ a, s }}) => {{
  const body = $all({text}, a);
  const time = a.querySelector('time');
  const at = Date.parse(time ? time.getAttribute('datetime') || '' : '');
  return {{ id: s.id, handle: s.handle, at: Number.isFinite(at) ? Math.floor(at / 1000) : null, text: body ? shownText(body) : '' }};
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

pub(super) fn fold(text: &str) -> String {
    nfc(text).replace(EMOJI_STYLE_MARK, "").split_whitespace().collect::<Vec<_>>().join(" ")
}

fn without_the_end(text: &str, ends: [&str; 2]) -> String {
    ends.iter().find_map(|end| text.strip_suffix(end)).unwrap_or(text).trim_end().to_string()
}

fn same_on_page(sent: &str, shown: &str) -> bool {
    let sent = fold(sent);
    let shown = without_the_end(&fold(shown), [" Show more", " Mehr anzeigen"]);
    let start = without_the_end(&shown, ["…", "..."]);
    same_words(&sent, &shown) || (start.chars().count() >= 24 && sent.starts_with(&start))
}

fn same_words(sent: &str, shown: &str) -> bool {
    let mut shown = shown.split_whitespace().peekable();
    sent.split_whitespace().all(|word| shown.next_if(|w| same_word(word, w)).is_some() || becomes_a_quote_card(word)) && shown.next().is_none()
}

fn same_word(sent: &str, shown: &str) -> bool {
    let (sent, shown) = (without_start_of_link(sent), without_start_of_link(shown));
    let is_domain = |word: &str| word.contains('.');
    sent == shown
        || sent.strip_suffix('/').is_some_and(|link| link == shown && is_domain(link))
        || shown.match_indices('…').any(|(at, cut)| {
            let (start, end) = (&shown[..at], &shown[at + cut.len()..]);
            is_domain(start) && start.contains('/') && sent.strip_prefix(start).is_some_and(|rest| rest.ends_with(end))
        })
}

fn without_start_of_link(word: &str) -> String {
    word.replacen("https://", "", 1).replacen("http://", "", 1).replacen("www.", "", 1)
}

fn becomes_a_quote_card(word: &str) -> bool {
    let link = without_start_of_link(word);
    (link.starts_with("x.com/") || link.starts_with("twitter.com/")) && link.contains("/status/")
}

impl Snapshot {
    fn proof_of(&self, attempt: &Attempt) -> Option<Proof> {
        let own = attempt.account.as_deref().or(self.me.as_deref());
        self.linked(attempt).or_else(|| self.seen(attempt, own, &[])).or_else(|| self.says_sent())
    }

    fn later_proof_of(&self, attempt: &Attempt, used_ids: &[String]) -> Option<Proof> {
        let sent_by = attempt.account.as_deref()?;
        let is_logged_in = self.me.as_deref()?.eq_ignore_ascii_case(sent_by);
        self.seen(attempt, Some(sent_by), used_ids).filter(|_| is_logged_in)
    }

    fn linked(&self, attempt: &Attempt) -> Option<Proof> {
        let (handle, id) = self.toast_link.as_deref()?.trim_start_matches("https://x.com").trim_start_matches('/').split_once("/status/")?;
        let id: String = id.chars().take_while(char::is_ascii_digit).collect();
        let by_the_account = handle == "i" || attempt.account.as_deref().is_some_and(|a| a.eq_ignore_ascii_case(handle));
        (by_the_account && !id.is_empty() && id != attempt.submission.target_post_id).then(|| Proof { url: Some(post_url(handle, &id)) })
    }

    fn seen(&self, attempt: &Attempt, own: Option<&str>, used_ids: &[String]) -> Option<Proof> {
        let s = &attempt.submission;
        let path = self.path.trim_end_matches('/');
        let tab = if s.answers_a_post() { REPLIES_TAB } else { "" };
        let on_own_page = own.is_some_and(|own| path.eq_ignore_ascii_case(&format!("/{own}{tab}")));
        let candidates: Vec<&Card> = if on_own_page {
            let is_own = |i: usize, c: &Card| c.is_directly_after(attempt) && !self.answers_a_different_post(i, attempt, own);
            self.cards.iter().enumerate().filter(|(i, c)| is_own(*i, c)).map(|(_, c)| c).collect()
        } else if s.answers_a_post() && path.ends_with(&format!("/status/{}", s.target_post_id)) {
            let below = self.cards.iter().position(|c| c.id == s.target_post_id)? + 1;
            self.cards[below..].iter().filter(|c| c.can_be_directly_after(attempt)).collect()
        } else {
            vec![]
        };
        let card = candidates.into_iter().filter(|c| card_proves(attempt, own, c) && !used_ids.contains(&c.id)).min_by_key(|c| c.secs_from(attempt))?;
        Some(Proof { url: own.map(|own| post_url(own, &card.id)) })
    }

    fn answers_a_different_post(&self, card: usize, attempt: &Attempt, own: Option<&str>) -> bool {
        let s = &attempt.submission;
        let Some(above) = card.checked_sub(1).map(|i| &self.cards[i]).filter(|_| s.answers_a_post()) else { return false };
        above.id != s.target_post_id && !own.is_some_and(|own| own.eq_ignore_ascii_case(&above.handle))
    }

    fn says_sent(&self) -> Option<Proof> {
        let first_line = self.toast_text.as_deref()?.trim().lines().next()?.trim().trim_end_matches('.').to_lowercase();
        SENT_MESSAGES.contains(&first_line.as_str()).then_some(Proof { url: None })
    }
}

fn card_proves(attempt: &Attempt, own: Option<&str>, card: &Card) -> bool {
    let s = &attempt.submission;
    if card.id == s.target_post_id || !same_on_page(&s.text, &card.text) {
        return false;
    }
    match own {
        Some(own) => card.handle.eq_ignore_ascii_case(own),
        None => s.kind == TextKind::Reply && !card.handle.eq_ignore_ascii_case(&s.target_handle),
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
        self.look_for(attempt, |page| page.proof_of(attempt)).await
    }

    pub async fn later_proof_of(&self, attempt: &Attempt) -> Option<Proof> {
        self.look_for(attempt, |page| page.later_proof_of(attempt, &[])).await
    }

    async fn look_for(&self, attempt: &Attempt, proves: impl Fn(&Snapshot) -> Option<Proof>) -> Option<Proof> {
        let first = self.watch(&proves, self.t.polls.clamp(1, 4)).await;
        let Some(page) = attempt.pages_with_the_link().into_iter().next() else { return first };
        if has_link(&first) || self.kill.is_engaged() {
            return first;
        }
        if let Err(e) = self.d.navigate(&page).await {
            log::warn!("could not reload {page} to confirm the post ({e}); rechecking the page that is already open");
        } else {
            self.nap(self.t.settle_ms.saturating_mul(2)).await;
        }
        let second = self.watch(&proves, self.t.polls).await;
        if has_link(&second) { second } else { first.or(second) }
    }

    pub async fn links_on(&self, page: &str, attempts: &[Attempt], mut used_ids: Vec<String>) -> Vec<(Attempt, String)> {
        if let Err(e) = self.d.navigate(page).await {
            log::warn!("could not open {page} to find the link of a post ({e})");
            return vec![];
        }
        self.nap(self.t.settle_ms.saturating_mul(2)).await;
        let mut found: Vec<(Attempt, String)> = vec![];
        for _ in 0..self.t.polls {
            if let Ok(page) = self.snapshot().await {
                for attempt in attempts {
                    if found.iter().any(|(a, _)| a.id == attempt.id) {
                        continue;
                    }
                    if let Some(url) = page.later_proof_of(attempt, &used_ids).and_then(|p| p.url) {
                        used_ids.extend(extract_status_id_from_url(&url));
                        found.push((attempt.clone(), url));
                    }
                }
            }
            if found.len() == attempts.len() || self.kill.is_engaged() {
                break;
            }
            self.nap(self.t.poll_ms).await;
        }
        found
    }

    async fn watch(&self, proves: impl Fn(&Snapshot) -> Option<Proof>, polls: u32) -> Option<Proof> {
        let mut without_link = None;
        let mut failed_reads = 0;
        for _ in 0..polls {
            match self.snapshot().await.map(|page| proves(&page)) {
                Ok(Some(proof)) if proof.url.is_some() => return Some(proof),
                Ok(Some(proof)) => without_link = Some(proof),
                Ok(None) => {}
                Err(_) => failed_reads += 1,
            }
            if self.kill.is_engaged() || failed_reads >= FAILED_READS_ALLOWED {
                break;
            }
            self.nap(self.t.poll_ms).await;
        }
        without_link
    }
}

#[cfg(test)]
#[path = "evidence_tests.rs"]
mod tests;
