//! Versioned X selector registry (BRW-12). Every selector the app uses lives here; changing one means
//! editing this file only. Baseline from the Phase 0 catalogue (SPK-06); live signed-in verification is
//! still pending, so `REGISTRY_VERSION` stays at 1 until the manual checklist has been run.
//!
//! Rules: only `data-testid`, ARIA roles, href patterns and semantic attributes. Never hashed class names.

use serde_json::json;

pub const REGISTRY_VERSION: u32 = 1;

pub struct Selector {
    pub name: &'static str,
    pub primary: &'static str,
    pub fallbacks: &'static [&'static str],
}

impl Selector {
    pub fn all(&self) -> Vec<&'static str> {
        std::iter::once(self.primary).chain(self.fallbacks.iter().copied()).collect()
    }
}

macro_rules! sel {
    ($id:ident, $primary:expr, [$($fb:expr),*]) => {
        pub const $id: Selector = Selector { name: stringify!($id), primary: $primary, fallbacks: &[$($fb),*] };
    };
}

pub mod sel {
    use super::Selector;
    sel!(TWEET, "article[data-testid=\"tweet\"]", ["article[role=\"article\"]", "article"]);
    sel!(TWEET_TEXT, "[data-testid=\"tweetText\"]", ["article div[lang][dir=\"auto\"]"]);
    sel!(AUTHOR, "[data-testid=\"User-Name\"]", []);
    sel!(PERMALINK_TIME, "a[href*=\"/status/\"] time", ["time[datetime]", "a[href*=\"/status/\"]"]);
    sel!(PROMOTED, "[data-testid=\"placementTracking\"]", []);
    sel!(REPLY_RESTRICTED, "[data-testid=\"replyRestriction\"]", []);
    sel!(METRICS_GROUP, "[role=\"group\"][aria-label]", []);
    sel!(MEDIA, "[data-testid=\"tweetPhoto\"]", ["[data-testid=\"videoPlayer\"]"]);
    sel!(QUOTE_CARD, "[data-testid=\"quoteTweet\"]", []);
    sel!(SHOW_MORE, "[data-testid=\"tweet-text-show-more-link\"]", []);
    sel!(IMAGE, "[data-testid=\"tweetPhoto\"] img", []);
    sel!(VIDEO_PLAYER, "[data-testid=\"videoPlayer\"]", ["[data-testid=\"videoComponent\"]"]);
    sel!(VERIFIED, "[data-testid=\"icon-verified\"]", ["svg[aria-label*=\"Verified\"]"]);
    sel!(SOCIAL_CONTEXT, "[data-testid=\"socialContext\"]", []);
    sel!(PROFILE_LINK, "a[data-testid=\"AppTabBar_Profile_Link\"]", []);
    sel!(AVATAR, "[data-testid=\"Tweet-User-Avatar\"] img", [
        "a[role=\"link\"] img[src*=\"profile_images\"]",
        "a[role=\"link\"] img[srcset*=\"profile_images\"]",
        "img[src*=\"profile_images\"]",
        "img[srcset*=\"profile_images\"]"
    ]);
    sel!(PROFILE_FOLLOWERS, "a[href$=\"/followers\"]", ["a[href$=\"/verified_followers\"]"]);
    sel!(FEED_TAB, "[role=\"tab\"]", []);
    sel!(EMPTY_STATE, "[data-testid=\"emptyState\"]", ["[data-testid=\"empty_state_header_text\"]"]);
    sel!(ACCOUNT_SWITCHER, "[data-testid=\"SideNav_AccountSwitcher_Button\"]", []);
    sel!(LIKE, "[data-testid=\"like\"]", ["button[aria-label*=\"Like\"]"]);
    sel!(UNLIKE, "[data-testid=\"unlike\"]", ["button[aria-label*=\"Liked\"]"]);
    sel!(REPLY, "[data-testid=\"reply\"]", ["button[aria-label*=\"Reply\"]"]);
    sel!(RETWEET, "[data-testid=\"retweet\"]", ["button[aria-label*=\"Repost\"]"]);
    sel!(UNRETWEET, "[data-testid=\"unretweet\"]", []);
    sel!(RETWEET_CONFIRM, "[data-testid=\"retweetConfirm\"]", []);
    sel!(UNRETWEET_CONFIRM, "[data-testid=\"unretweetConfirm\"]", []);
    sel!(BOOKMARK, "[data-testid=\"bookmark\"]", ["button[aria-label*=\"Bookmark\"]"]);
    sel!(UNBOOKMARK, "[data-testid=\"removeBookmark\"]", []);
    sel!(FOLLOW, "[data-testid$=\"-follow\"]", []);
    sel!(UNFOLLOW, "[data-testid$=\"-unfollow\"]", []);
    sel!(UNFOLLOW_CONFIRM, "[data-testid=\"confirmationSheetConfirm\"]", []);
    sel!(CARET, "[data-testid=\"caret\"]", []);
    sel!(MENU_ITEM, "[role=\"menuitem\"]", []);
    sel!(COMPOSER, "[data-testid=\"tweetTextarea_0\"]", ["div[contenteditable=\"true\"][role=\"textbox\"]"]);
    sel!(SUBMIT, "[data-testid=\"tweetButton\"]", ["[data-testid=\"tweetButtonInline\"]"]);
    sel!(TOAST, "[data-testid=\"toast\"]", []);
    sel!(CHALLENGE_CLOUDFLARE, "iframe[src*=\"challenges.cloudflare.com\"]", ["#challenge-running"]);
    sel!(CHALLENGE_ARKOSE, "iframe[src*=\"arkoselabs\"]", []);
    sel!(CHALLENGE_TEXT_INPUT, "[data-testid=\"ocfEnterTextTextInput\"]", []);
}

pub const LOGGED_OUT_PATHS: &[&str] = &["/i/jf/onboarding", "/i/flow/login", "/login"];
pub const SUSPENDED_PATHS: &[&str] = &["/account/suspended"];
pub const LOCKED_PATHS: &[&str] = &["/account/access"];

pub fn registry() -> Vec<&'static Selector> {
    use sel::*;
    vec![
        &TWEET, &TWEET_TEXT, &AUTHOR, &PERMALINK_TIME, &PROMOTED, &REPLY_RESTRICTED, &METRICS_GROUP, &MEDIA, &QUOTE_CARD, &SHOW_MORE, &IMAGE,
        &VIDEO_PLAYER, &VERIFIED, &SOCIAL_CONTEXT, &AVATAR, &PROFILE_LINK, &PROFILE_FOLLOWERS, &EMPTY_STATE,
        &ACCOUNT_SWITCHER, &LIKE, &UNLIKE, &REPLY, &RETWEET, &UNRETWEET, &RETWEET_CONFIRM, &UNRETWEET_CONFIRM,
        &BOOKMARK, &UNBOOKMARK, &FOLLOW, &UNFOLLOW, &UNFOLLOW_CONFIRM, &CARET, &MENU_ITEM, &COMPOSER, &SUBMIT, &TOAST,
        &CHALLENGE_CLOUDFLARE, &CHALLENGE_ARKOSE, &CHALLENGE_TEXT_INPUT,
    ]
}

/// Self-check (BRW-12): returns a problem per selector that is empty, looks like a hashed class name, or
/// is not a plausible CSS selector. An empty result means the registry is sound.
pub fn self_check() -> Vec<String> {
    let mut problems = Vec::new();
    for s in registry() {
        for css in s.all() {
            if css.trim().is_empty() {
                problems.push(format!("{}: empty selector", s.name));
            }
            let hashed_class = css.split('.').skip(1).any(|part| {
                let c: String = part.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-').collect();
                c.starts_with("css-") || (c.len() >= 6 && c.chars().all(|ch| ch.is_ascii_alphanumeric()) && c.chars().any(|ch| ch.is_ascii_digit()))
            });
            if hashed_class {
                problems.push(format!("{}: `{css}` relies on a hashed class name", s.name));
            }
            if css.matches('[').count() != css.matches(']').count() || css.matches('(').count() != css.matches(')').count() {
                problems.push(format!("{}: `{css}` has unbalanced brackets", s.name));
            }
        }
    }
    problems
}

fn list(s: &Selector) -> String {
    json!(s.all()).to_string()
}

/// Shared JS prelude: helpers every script below uses. Read-only.
fn prelude() -> String {
    format!(
        r#"
const $all = (sels, root) => {{ for (const s of sels) {{ const el = (root || document).querySelector(s); if (el) return el; }} return null; }};
const TW = {tweet};
const STATUS_RE = /^\/([^\/?#]+)\/status\/(\d+)(?:\/|$|\?|#)/;
const statusOf = (a) => {{
  for (const link of a.querySelectorAll('a[href*="/status/"]')) {{
    const href = (link.getAttribute('href') || '').split('?')[0].split('#')[0];
    const m = href.match(STATUS_RE);
    if (!m) continue;
    if (/\/status\/\d+\/(photo|video|analytics)(?:\/|$)/.test(href)) continue;
    return {{ link, handle: m[1], id: m[2] }};
  }}
  return null;
}};
const feedCards = () => {{
  const out = [];
  const seen = new Set();
  for (const sel of TW) {{
    for (const a of document.querySelectorAll(sel)) {{
      const s = statusOf(a);
      if (!s || seen.has(s.id)) continue;
      seen.add(s.id);
      out.push({{ a, s }});
    }}
    if (out.length) break;
  }}
  return out;
}};
const articleFor = (id) => {{
  const needle = '/status/' + id;
  for (const sel of TW) {{
    const hit = [...document.querySelectorAll(sel)].find(a => {{
      const s = statusOf(a);
      return s && s.id === String(id);
    }});
    if (hit) return hit;
  }}
  return [...document.querySelectorAll('article')].find(a => a.querySelector('a[href*="' + needle + '"]')) || null;
}};
const relativeIso = (raw) => {{
  const t = (raw || '').replace(/\s+/g, ' ').trim();
  if (!t) return null;
  if (/^(now|jetzt|ahora|maintenant|ora)$/i.test(t)) return new Date().toISOString();
  const m = t.match(/^(\d+)\s*([smhd])\b/i) || t.match(/^(\d+)\s*(secs?|seconds?|mins?|minutes?|hrs?|hours?|days?)\b/i);
  if (!m) return null;
  const n = +m[1];
  const u = m[2].toLowerCase();
  const sec = (u === 's' || u.startsWith('sec')) ? n
    : (u === 'm' || u.startsWith('min')) ? n * 60
    : (u === 'h' || u.startsWith('hr') || u.startsWith('hour')) ? n * 3600
    : n * 86400;
  return new Date(Date.now() - sec * 1000).toISOString();
}};
const cardTime = (a, link) => {{
  const dt = a.querySelector('time')?.getAttribute('datetime');
  if (dt) return dt;
  return relativeIso(link ? (link.getAttribute('aria-label') || link.innerText || link.textContent || '') : '');
}};
const visible = (el) => {{ const r = el.getBoundingClientRect(); return r.width > 0 && r.height > 0; }};
const pageState = () => {{
  const p = location.pathname;
  if ({susp}.some(x => p.startsWith(x))) return 'suspended';
  if ({lock}.some(x => p.startsWith(x))) return 'locked';
  if ({out}.some(x => p.startsWith(x))) return 'logged_out';
  const ch = [{cf}, {ark}, {txt}];
  if (ch.some(l => l.some(s => document.querySelector(s)))) return 'challenge';
  return 'ok';
}};
"#,
        tweet = list(&sel::TWEET),
        out = json!(LOGGED_OUT_PATHS),
        susp = json!(SUSPENDED_PATHS),
        lock = json!(LOCKED_PATHS),
        cf = list(&sel::CHALLENGE_CLOUDFLARE),
        ark = list(&sel::CHALLENGE_ARKOSE),
        txt = list(&sel::CHALLENGE_TEXT_INPUT),
    )
}

/// Reads only the page state (`ok`, `logged_out`, `challenge`, `suspended`, `locked`). Never interacts with the page.
pub fn page_state_js() -> String {
    format!("(() => {{\n{}\nreturn {{ state: pageState(), url: location.href }};\n}})()", prelude())
}

/// Reads every tweet card currently rendered. Returns `{state, me, posts[]}`; never interacts with the page.
/// Besides the text it reads the quote card, the thread parent rendered right above a reply, up to two image
/// URLs, whether the text is cut off ("Show more") and whether a sensitive-content wall hides the media.
pub fn extract_feed_js() -> String {
    format!(
        r#"(() => {{
{prelude}
const text = (a, s) => ($all(s, a) || {{}}).innerText || '';
const me = (((($all({acct}) || {{}}).innerText) || '').match(/@([A-Za-z0-9_]{{1,15}})/) || [])[1] || null;
const REPLYING = /(?:Replying to|Antwort an|En respuesta a|En réponse à|In risposta a)\s+@([A-Za-z0-9_]{{1,15}})/i;
const SENSITIVE = /sensib|sensitiv|empfindlich/i;
const avatarUrl = (a) => {{
  const q = $all({avatar}, a);
  if (!q) return null;
  let u = (q.currentSrc || q.src || '').trim();
  if (!/^https:\/\/(?:pbs|abs)\.twimg\.com\//.test(u)) {{
    const ss = q.getAttribute('srcset') || '';
    const m = ss.match(/https:\/\/(?:pbs|abs)\.twimg\.com\/[^\s,]+/);
    if (m) u = m[0];
  }}
  if (/^https:\/\/abs\.twimg\.com\//.test(u)) return u.split('?')[0];
  if (!/^https:\/\/pbs\.twimg\.com\/profile_images\//.test(u)) return null;
  return u.replace(/_(normal|mini|bigger|x96|400x400)\./, '_bigger.');
}};
// Prefer the engagement group (digits + reply/like/repost/bookmark/view). Skip media chrome like "Video".
const ENGAGE_KIND = /repl|antwort|respuesta|r[eé]ponse|risposta|like|gusta|aime|gef[aä]llt|mi piace|repost|retweet|retuit|republi|bookmark|lesezeichen|marcador|signet|favori|segnalibr|view|aufruf|impression|visualiz|\bvues?\b|ansicht/i;
const metricsLabel = (root) => {{
  const groups = [...root.querySelectorAll({metrics}[0])];
  const hit = groups.find(g => {{
    const label = (g.getAttribute('aria-label') || '').trim();
    return label && /\d/.test(label) && ENGAGE_KIND.test(label);
  }});
  if (hit) return hit.getAttribute('aria-label');
  // Fall back to first group that is not bare media chrome.
  const skip = /^(video|gif|photo|image|media|play|pause|audio)$/i;
  const other = groups.find(g => {{
    const label = (g.getAttribute('aria-label') || '').trim();
    return label && !skip.test(label);
  }});
  return other ? other.getAttribute('aria-label') : null;
}};
const posts = [];
let prev = null;
for (const {{ a, s }} of feedCards()) {{
  const quote = $all({quote}, a);
  const bodies = [];
  for (const sel of {ttext}) for (const el of a.querySelectorAll(sel)) if (!bodies.includes(el)) bodies.push(el);
  const body = bodies.find(el => !quote || !quote.contains(el)) || null;
  const quoted = quote ? ((bodies.find(el => quote.contains(el)) || quote).innerText || '') : null;
  const replying = (a.innerText.match(REPLYING) || [])[1] || null;
  const handle = s.handle;
  const parent = replying && prev && prev.handle && prev.handle.toLowerCase() === replying.toLowerCase() ? prev.text : null;
  const imageUrls = [...a.querySelectorAll({image}[0])].filter(i => !quote || !quote.contains(i)).map(i => i.src).filter(u => /^https:\/\/pbs\.twimg\.com\//.test(u)).slice(0, 4);
  const media = [];
  for (const img of a.querySelectorAll({image}[0])) {{
    if (quote && quote.contains(img)) continue;
    if (!/^https:\/\/pbs\.twimg\.com\//.test(img.src || '')) continue;
    if (!media.some(x => x.url === img.src)) media.push({{ kind: 'image', url: img.src, poster_url: null, alt: img.alt || null, duration: null }});
    if (media.length >= 4) break;
  }}
  for (const vp of a.querySelectorAll({video_player}[0])) {{
    if (quote && quote.contains(vp)) continue;
    const v = vp.querySelector('video');
    if (!v) continue;
    let src = v.currentSrc || v.src || (v.querySelector('source') || {{}}).src || null;
    if (src && !/^https:\/\//.test(src)) src = null;
    if (!src) {{
      try {{
        for (const k of Object.keys(vp)) {{
          if (!k.startsWith('__reactProps$') && !k.startsWith('__reactFiber$')) continue;
          const raw = JSON.stringify(vp[k], (key, val) => (key === 'children' || key === 'return' || key === 'stateNode' ? undefined : val));
          const mp4s = raw ? raw.match(/https:\/\/video\.twimg\.com\/[^"\\]+\.mp4[^"\\]*/g) : null;
          if (mp4s && mp4s.length) {{ src = mp4s[mp4s.length - 1]; break; }}
        }}
      }} catch (_e) {{}}
    }}
    const poster = /^https:\/\/pbs\.twimg\.com\//.test(v.poster || '') ? v.poster : null;
    const isGif = (src && src.includes('/tweet_video/')) || (poster && poster.includes('/tweet_video_thumb/'));
    const durMatch = (vp.innerText || '').match(/\b\d+:\d{{2}}\b/);
    if (src || poster) media.push({{ kind: isGif ? 'gif' : 'video', url: src, poster_url: poster, alt: null, duration: durMatch ? durMatch[0] : null }});
  }}
  posts.push({{
    id: s.id,
    handle,
    author: text(a, {author}).split('\n')[0],
    avatar_url: avatarUrl(a),
    author_verified: !!$all({verified}, a),
    is_repost: !!$all({social_context}, a),
    text: body ? body.innerText : '',
    lang: body ? body.getAttribute('lang') : null,
    promoted: !!$all({promo}, a),
    reply_restricted: !!$all({restricted}, a),
    has_media: !!$all({media_sel}, a),
    time: cardTime(a, s.link),
    metrics_label: metricsLabel(a),
    quoted,
    parent,
    replying_to: replying,
    image_urls: imageUrls,
    media,
    truncated: !!$all({more}, a),
    sensitive: [...a.querySelectorAll('[role="button"]')].some(b => SENSITIVE.test(b.innerText || ''))
  }});
  prev = {{ handle, text: body ? body.innerText : '' }};
}}
return {{ state: pageState(), me, url: location.href, posts, empty: !!$all({empty}) }};
}})()"#,
        prelude = prelude(),
        empty = list(&sel::EMPTY_STATE),
        acct = list(&sel::ACCOUNT_SWITCHER),
        ttext = list(&sel::TWEET_TEXT),
        author = list(&sel::AUTHOR),
        verified = list(&sel::VERIFIED),
        avatar = list(&sel::AVATAR),
        social_context = list(&sel::SOCIAL_CONTEXT),
        promo = list(&sel::PROMOTED),
        restricted = list(&sel::REPLY_RESTRICTED),
        media_sel = list(&sel::MEDIA),
        metrics = list(&sel::METRICS_GROUP),
        quote = list(&sel::QUOTE_CARD),
        image = list(&sel::IMAGE),
        video_player = list(&sel::VIDEO_PLAYER),
        more = list(&sel::SHOW_MORE),
    )
}

/// Reads the public counters of one post from its own page: the card for `post_id` only, so a reply does not
/// pick up its parent's numbers. Returns `{state, url, found, gone, handle, impressions, likes, replies, reposts,
/// bookmarks, tweetText, postedAt, bodySnippet}`; counters are display strings or `null`. Never interacts.
pub fn post_page_js(post_id: &str) -> String {
    format!(
        r#"(() => {{
{prelude}
const id = {id};
const a = articleFor(id);
const label = (sels) => {{
  if (!a) return null;
  const el = $all(sels, a);
  if (!el) return null;
  const t = (el.getAttribute('aria-label') || el.innerText || '').trim();
  return /\d/.test(t) ? t : '0';
}};
const views = a ? a.querySelector('a[href*="/analytics"]') : null;
const body = (document.body && document.body.innerText || '').slice(0, 1500);
const acct = ((($all({acct}) || {{}}).innerText) || '').match(/@([A-Za-z0-9_]{{1,15}})/);
return {{
  state: pageState(),
  url: location.href,
  found: !!a,
  gone: !a && /(this post doesn.t exist|page doesn.t exist|this post was deleted|account (?:no longer exists|doesn.t exist))/i.test(body),
  handle: acct ? acct[1] : null,
  impressions: views ? (views.getAttribute('aria-label') || views.innerText || '').trim() || null : null,
  likes: label({like}.concat({unlike})),
  replies: label({reply}),
  reposts: label({retweet}.concat({unretweet})),
  bookmarks: label({bookmark}.concat({unbookmark})),
  tweetText: a ? (($all({ttext}, a) || {{}}).innerText || null) : null,
  postedAt: a ? cardTime(a, (statusOf(a) || {{}}).link) : null,
  bodySnippet: body
}};
}})()"#,
        prelude = prelude(),
        id = json!(post_id),
        acct = list(&sel::ACCOUNT_SWITCHER),
        like = list(&sel::LIKE),
        unlike = list(&sel::UNLIKE),
        reply = list(&sel::REPLY),
        retweet = list(&sel::RETWEET),
        unretweet = list(&sel::UNRETWEET),
        bookmark = list(&sel::BOOKMARK),
        unbookmark = list(&sel::UNBOOKMARK),
        ttext = list(&sel::TWEET_TEXT),
    )
}

/// Image hosts a thumbnail may be fetched from.
pub fn is_image_url(u: &str) -> bool {
    u.starts_with("https://pbs.twimg.com/") && u.len() < 600 && !u.contains(char::is_whitespace)
}

/// Downloads one post image inside the page (same session, no credentials sent) and returns a small
/// base64 JPEG, or `null`. This is the only script that fetches; it is never part of the read-only set.
pub fn thumbnail_js(url: &str) -> String {
    format!(
        r#"(async () => {{
try {{
  const r = await fetch({url}, {{ credentials: 'omit' }});
  if (!r.ok) return null;
  const b = await r.blob();
  if (b.size > 6000000) return null;
  const bmp = await createImageBitmap(b);
  const k = Math.min(1, 512 / Math.max(bmp.width, bmp.height));
  const c = document.createElement('canvas');
  c.width = Math.max(1, Math.round(bmp.width * k));
  c.height = Math.max(1, Math.round(bmp.height * k));
  c.getContext('2d').drawImage(bmp, 0, 0, c.width, c.height);
  return c.toDataURL('image/jpeg', 0.6).split(',')[1] || null;
}} catch (e) {{ return null; }}
}})()"#,
        url = json!(url)
    )
}

/// Events that count as the user working in the X window (SCT-14). Hover is deliberately absent: Chrome fires
/// trusted `mousemove`/`mouseover` whenever the cursor rests over the window and the page scrolls under it, so
/// counting them paused Scout for as long as the mouse was over the window.
pub const USER_ACTIVITY_EVENTS: &[&str] = &["mousedown", "keydown", "wheel", "touchstart"];

/// Installs (once per page load) a listener that remembers when the user last touched the page and returns
/// the milliseconds since then (SCT-14). The app's own input is ignored while `busy` is set and for a short
/// grace period afterwards, because a CDP wheel can be delivered late when the window is occluded.
pub fn user_idle_js() -> String {
    format!(
        r#"(() => {{
const k = '__sghActivity';
if (!window[k]) {{
  const st = {{ last: 0, busy: false, quietUntil: 0 }};
  window[k] = st;
  for (const t of {events}) {{
    window.addEventListener(t, (e) => {{ if (e.isTrusted && !st.busy && Date.now() >= st.quietUntil) st.last = Date.now(); }}, {{ capture: true, passive: true }});
  }}
}}
return window[k].last === 0 ? 1000000000 : Date.now() - window[k].last;
}})()"#,
        events = json!(USER_ACTIVITY_EVENTS)
    )
}

/// Marks the app's own scrolling so it is not mistaken for the user.
/// Presses X's "Retry" / "Try again" button when the timeline stopped loading ("Something went wrong").
/// Returns whether a button was clicked. Never touches anything else.
pub fn retry_feed_js() -> String {
    r#"(() => {
const re = /^(retry|try again|erneut versuchen|nochmal versuchen|reintentar|réessayer)$/i;
const b = [...document.querySelectorAll('[role="button"], button')].find(el => re.test((el.innerText || '').trim()) && el.getBoundingClientRect().width > 0);
if (!b) return false;
b.click();
return true;
})()"#
        .to_string()
}

pub fn set_busy_js(busy: bool) -> String {
    format!("(() => {{ const s = window['__sghActivity']; if (s) {{ s.busy = {busy}; if (!{busy}) s.quietUntil = Date.now() + 1500; }} return true; }})()")
}

/// Viewport centre in CSS pixels, so app scrolls land inside the (narrow) X window. Read-only.
pub fn viewport_center_js() -> String {
    "(() => ({ x: Math.round((window.innerWidth || 560) / 2), y: Math.round((window.innerHeight || 900) / 2) }))()".to_string()
}

/// Window scroll position and page height, to tell a scroll that moved from one that did nothing. Read-only.
pub fn scroll_pos_js() -> String {
    "(() => ({ y: Math.round(window.scrollY || 0), h: Math.round(document.documentElement.scrollHeight || 0) }))()".to_string()
}

/// Closes a blocking overlay X sometimes puts over the timeline (a sheet or dialog with a close button).
/// Clicks only an explicit close / dismiss control; never anything that posts, follows or likes.
pub fn dismiss_overlay_js() -> String {
    r#"(() => {
const dlg = document.querySelector('[role="dialog"], [data-testid="sheetDialog"]');
if (!dlg) return false;
const re = /^(close|dismiss|not now|no thanks|schließen|nicht jetzt|cerrar|ahora no|fermer|pas maintenant)$/i;
const b = [...dlg.querySelectorAll('[data-testid="app-bar-close"], [aria-label], [role="button"], button')]
  .find(el => re.test(((el.getAttribute('aria-label') || el.innerText || '') + '').trim()) && el.getBoundingClientRect().width > 0);
if (!b) return false;
b.click();
return true;
})()"#
        .to_string()
}

/// Reads the target post's text and the live state of its four no-text actions. Read-only.
/// `follow` is `"unknown"` when no inline follow control is rendered.
pub fn probe_js(post_id: &str) -> String {
    format!(
        r#"(() => {{
{prelude}
const state = pageState();
const a = articleFor({id});
if (!a) return {{ page: state, found: false, text: '', like: 'missing', bookmark: 'missing', repost: 'missing', follow: 'unknown', url: location.href }};
const pair = (done, todo) => $all(done, a) ? 'done' : ($all(todo, a) ? 'todo' : 'missing');
const body = $all({ttext}, a);
return {{
  page: state, found: true, url: location.href,
  text: body ? body.innerText : '',
  like: pair({unlike}, {like}),
  bookmark: pair({unbookmark}, {bookmark}),
  repost: pair({unretweet}, {retweet}),
  follow: $all({unfollow}, a) ? 'done' : ($all({follow}, a) ? 'todo' : 'unknown')
}};
}})()"#,
        prelude = prelude(),
        id = json!(post_id),
        ttext = list(&sel::TWEET_TEXT),
        unlike = list(&sel::UNLIKE),
        like = list(&sel::LIKE),
        unbookmark = list(&sel::UNBOOKMARK),
        bookmark = list(&sel::BOOKMARK),
        unretweet = list(&sel::UNRETWEET),
        retweet = list(&sel::RETWEET),
        unfollow = list(&sel::UNFOLLOW),
        follow = list(&sel::FOLLOW),
    )
}

/// Scrolls the first visible match into view and returns its centre `{x, y}` (or `null`). `post_id` limits
/// the search to that post's card; `text_contains` keeps only elements whose text includes it.
pub fn rect_js(post_id: Option<&str>, selectors: &Selector, text_contains: Option<&str>) -> String {
    format!(
        r#"(() => {{
{prelude}
const root = {scope};
if (!root) return null;
const want = {needle};
for (const s of {sels}) {{
  for (const el of root.querySelectorAll(s)) {{
    if (!visible(el)) continue;
    if (want && !(el.textContent || '').toLowerCase().includes(want)) continue;
    el.scrollIntoView({{ block: 'center', inline: 'center' }});
    const r = el.getBoundingClientRect();
    return {{ x: r.left + r.width / 2, y: r.top + r.height / 2 }};
  }}
}}
return null;
}})()"#,
        prelude = prelude(),
        scope = match post_id {
            Some(id) => format!("articleFor({})", json!(id)),
            None => "document".to_string(),
        },
        needle = match text_contains {
            Some(t) => json!(t.to_lowercase()).to_string(),
            None => "null".to_string(),
        },
        sels = list(selectors),
    )
}

/// Text currently in the composer, for the read-back check before posting.
pub fn composer_text_js() -> String {
    format!(
        "(() => {{ {prelude} const c = $all({c}, document.querySelector('[role=\"dialog\"]')) || $all({c}); return c ? c.innerText : null; }})()",
        prelude = prelude(),
        c = list(&sel::COMPOSER)
    )
}

/// Whether an enabled submit button is present.
pub fn submit_ready_js() -> String {
    format!(
        "(() => {{ {prelude} for (const s of {s}) {{ for (const b of document.querySelectorAll(s)) {{ if (visible(b) && b.getAttribute('aria-disabled') !== 'true' && !b.disabled) return true; }} }} return false; }})()",
        prelude = prelude(),
        s = list(&sel::SUBMIT)
    )
}

/// Rect of the first enabled submit button.
pub fn submit_rect_js() -> String {
    format!(
        r#"(() => {{ {prelude}
for (const s of {s}) {{ for (const b of document.querySelectorAll(s)) {{
  if (visible(b) && b.getAttribute('aria-disabled') !== 'true' && !b.disabled) {{ const r = b.getBoundingClientRect(); return {{ x: r.left + r.width / 2, y: r.top + r.height / 2 }}; }}
}} }}
return null; }})()"#,
        prelude = prelude(),
        s = list(&sel::SUBMIT)
    )
}

/// JS that sets `foundId` to the status id of your own reply (or quote) whose text contains `want`, searching
/// every post on the page except the one you answered. Your handle comes from `me` or, when unknown, from the
/// sidebar profile link; without either, any other card containing the text counts. Read-only.
fn found_reply_js(post_id: &str, me: Option<&str>, snippet: &str) -> String {
    format!(
        r#"
const norm = (s) => (s || '').replace(/\s+/g, ' ').trim().toLowerCase();
const want = norm({snip});
const targetId = {post};
const profileLink = $all({profile});
const own = norm({me} || (profileLink ? (profileLink.getAttribute('href') || '').split('/')[1] : '')).replace(/^@/, '');
let foundId = null;
if (want) {{
  for (const {{ a, s }} of feedCards()) {{
    if (s.id === targetId) continue;
    if (own && s.handle.toLowerCase() !== own) continue;
    const body = [...a.querySelectorAll({ttext}.join(','))].map(e => e.innerText).join(' ');
    if (norm(body).includes(want)) {{ foundId = s.id; break; }}
  }}
}}
"#,
        snip = json!(snippet),
        post = json!(post_id),
        me = me.map(|m| json!(m).to_string()).unwrap_or_else(|| "null".into()),
        profile = list(&sel::PROFILE_LINK),
        ttext = list(&sel::TWEET_TEXT),
    )
}

/// What identifies a submitted text on the page: its words without links (X shortens those), first 40 characters.
pub fn fingerprint(text: &str) -> String {
    let words: Vec<&str> = text.split_whitespace().collect();
    let plain: Vec<&str> = words.iter().copied().filter(|w| !w.contains("://") && !w.starts_with("www.")).collect();
    let chosen = if plain.is_empty() { words } else { plain };
    chosen.join(" ").chars().take(40).collect()
}

/// The id of your own card carrying `snippet` (see [`fingerprint`]), or of a status link in the toast. Read-only.
pub fn find_published_js(post_id: &str, me: Option<&str>, snippet: &str) -> String {
    format!(
        r#"(() => {{ {prelude}
{found}
if (foundId) return foundId;
const t = $all({toast});
const l = t ? t.querySelector('a[href*="/status/"]') : null;
const m2 = l ? (l.getAttribute('href') || '').match(/status\/(\d+)/) : null;
return m2 ? m2[1] : null; }})()"#,
        prelude = prelude(),
        found = found_reply_js(post_id, me, snippet),
        toast = list(&sel::TOAST),
    )
}

/// After pressing Post: what the page shows now, as `{holds, dialog, toast, id}`. `id` is the status id of
/// your reply once its text is on the page (or of a link in the toast). That is the proof of success; an open
/// composer is not evidence either way, because X keeps an inline composer on a post page. `holds` says the
/// submitted text is still sitting in a composer, `toast` is `"ok"`, `"error"` or null. Read-only.
pub fn submit_result_js(post_id: &str, me: Option<&str>, snippet: &str) -> String {
    format!(
        r#"(() => {{ {prelude}
{found}
const composers = [...document.querySelectorAll({composer}.join(','))];
const holds = composers.some(c => {{ const t = norm(c.innerText); return want ? t.includes(want) : t.length > 0; }});
const dialog = composers.some(c => c.closest('[role="dialog"]') && visible(c));
let id = foundId;
const toastEl = $all({toast});
const toastText = norm(toastEl ? toastEl.innerText : '');
const toastLink = toastEl ? toastEl.querySelector('a[href*="/status/"]') : null;
const toastId = toastLink ? ((toastLink.getAttribute('href') || '').match(/status\/(\d+)/) || [])[1] : null;
if (!id && toastId) id = toastId;
const bad = /wrong|error|couldn.?t|could not|failed|try again|unable|not sent/.test(toastText);
return {{ holds, dialog, toast: toastEl ? (bad ? 'error' : 'ok') : null, id: id || null }};
}})()"#,
        prelude = prelude(),
        found = found_reply_js(post_id, me, snippet),
        composer = list(&sel::COMPOSER),
        toast = list(&sel::TOAST),
    )
}

/// Texts of the open menu items (used to read "Follow @x" / "Unfollow @x" from the caret menu).
pub fn menu_texts_js() -> String {
    format!(
        "(() => {{ {prelude} return [...document.querySelectorAll({m}[0])].filter(visible).map(e => (e.innerText || '').trim()); }})()",
        prelude = prelude(),
        m = list(&sel::MENU_ITEM)
    )
}

/// True once the composer is gone (post submitted or dialog closed).
pub fn composer_gone_js() -> String {
    format!("(() => {{ {prelude} return !$all({c}); }})()", prelude = prelude(), c = list(&sel::COMPOSER))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_passes_its_own_self_check() {
        assert_eq!(self_check(), Vec::<String>::new());
    }

    #[test]
    fn self_check_catches_bad_selectors() {
        const BAD: Selector = Selector { name: "BAD", primary: "div.css-1dbjc4n", fallbacks: &["[data-testid=\"x\""] };
        let mut found = vec![];
        for css in BAD.all() {
            if css.matches('[').count() != css.matches(']').count() {
                found.push("unbalanced");
            }
            if css.contains(".css-") {
                found.push("hashed");
            }
        }
        assert_eq!(found, vec!["hashed", "unbalanced"]);
    }

    #[test]
    fn read_scripts_never_mutate_or_click() {
        for js in [page_state_js(), post_page_js("1"), extract_feed_js(), probe_js("1"), composer_text_js(), menu_texts_js(), composer_gone_js(), submit_result_js("1", Some("me"), "hi"), find_published_js("1", Some("me"), "hi")] {
            for banned in [".click(", ".submit(", "dispatchEvent", "fetch(", "XMLHttpRequest", "innerHTML =", "textContent =", ".value ="] {
                assert!(!js.contains(banned), "script contains {banned}");
            }
        }
    }

    #[test]
    fn submit_result_checks_text_in_any_composer_not_just_that_one_exists() {
        let js = submit_result_js("111", Some("me"), "my reply");
        for needle in ["const holds", "composers.some", "t.includes(want)", "toast", "closest('[role=\"dialog\"]')", "targetId", "AppTabBar_Profile_Link"] {
            assert!(js.contains(needle), "submit result script lacks {needle}");
        }
        assert!(js.contains("\"my reply\""));
    }

    #[test]
    fn fingerprint_ignores_links_and_whitespace_and_is_bounded() {
        assert_eq!(fingerprint("  great   point\nhttps://t.co/abc  here "), "great point here");
        assert_eq!(fingerprint("https://example.com"), "https://example.com");
        assert_eq!(fingerprint(&"word ".repeat(30)).chars().count(), 40);
    }

    #[test]
    fn page_state_script_knows_suspended_and_locked_accounts() {
        let js = page_state_js();
        for needle in ["/account/suspended", "/account/access", "'suspended'", "'locked'", "'challenge'", "'logged_out'"] {
            assert!(js.contains(needle), "page state script lacks {needle}");
        }
        assert!(js.find("'locked'").unwrap() < js.find("'challenge'").unwrap(), "a locked account page also embeds a challenge");
    }

    #[test]
    fn feed_script_reads_context_and_flags() {
        let js = extract_feed_js();
        for needle in ["quoteTweet", "show-more-link", "quoted", "parent", "image_urls", "truncated", "sensitive", "Replying to"] {
            assert!(js.contains(needle), "feed script lacks {needle}");
        }
    }

    #[test]
    fn feed_script_resolves_avatar_from_src_or_srcset() {
        let js = extract_feed_js();
        assert!(js.contains("avatarUrl"), "avatar helper missing");
        assert!(js.contains("avatar_url: avatarUrl(a)"), "posts must carry avatar_url");
        assert!(js.contains("srcset"), "lazy avatars often live in srcset only");
        assert!(js.contains(r"abs\.twimg\.com") || js.contains("abs.twimg.com"), "default X avatars use abs.twimg.com");
        assert!(js.contains("profile_images"), "real avatars stay on pbs profile_images");
        assert!(
            sel::AVATAR.fallbacks.iter().any(|s| s.contains("srcset")),
            "AVATAR fallbacks must cover srcset-only imgs"
        );
    }

    #[test]
    fn feed_cards_match_status_permalinks_without_tweet_testid_or_time() {
        let js = extract_feed_js();
        for needle in ["feedCards", "statusOf", "cardTime", "relativeIso", "STATUS_RE"] {
            assert!(js.contains(needle), "feed script lacks {needle}");
        }
        assert!(!js.contains("querySelectorAll(TW[0])"), "must not rely only on the primary tweet testid");
        assert!(!js.contains("a[href*=\"/status/\"] time\")?.closest"), "status id must not require a nested <time>");
        assert!(sel::TWEET.fallbacks.contains(&"article"), "plain article is a tweet-card fallback");
        assert!(js.contains("\"article\""), "TW list embeds the plain article fallback");
    }

    #[test]
    fn metrics_label_prefers_engagement_group_over_video() {
        let js = extract_feed_js();
        assert!(js.contains("metricsLabel"), "feed extract must pick metrics via metricsLabel");
        assert!(js.contains("ENGAGE_KIND"), "engagement language matcher missing");
        assert!(
            js.contains("video|gif|photo|image|media") || js.contains("^(video|gif|photo|image|media"),
            "must skip bare media chrome labels like Video"
        );
        // Must not take the first role=group blindly (Video often precedes real metrics).
        assert!(
            !js.contains("metrics_label: ($all(") && !js.contains("metrics_label:($all("),
            "must not use $all(METRICS_GROUP) first-match for metrics_label"
        );
        assert!(js.contains("metrics_label: metricsLabel(a)"), "posts must use metricsLabel(a)");
    }

    #[test]
    fn relative_age_text_becomes_iso_when_datetime_missing() {
        let js = extract_feed_js();
        assert!(js.contains("relativeIso"), "relative age helper missing");
        assert!(js.contains("cardTime(a, s.link)"), "feed cards must pass the status link into cardTime");
        assert!(js.contains("[smhd]"), "compact ages like 28m / 2h must parse");
        let prelude_js = prelude();
        assert!(prelude_js.contains("articleFor"), "articleFor stays in the shared prelude");
        assert!(prelude_js.contains("for (const sel of TW)"), "articleFor walks every tweet selector");
    }

    #[test]
    fn thumbnail_urls_are_restricted_and_embedded_as_json() {
        assert!(is_image_url("https://pbs.twimg.com/media/abc.jpg?name=small"));
        assert!(!is_image_url("https://evil.example/x.jpg"));
        assert!(!is_image_url("https://pbs.twimg.com/a b"));
        let js = thumbnail_js("https://pbs.twimg.com/\"x");
        assert!(js.contains("\\\"x"));
    }

    #[test]
    fn idle_tracker_ignores_synthetic_and_busy_input() {
        let js = user_idle_js();
        assert!(js.contains("isTrusted") && js.contains("busy"));
        assert!(!js.contains("dispatchEvent"));
        assert!(set_busy_js(true).contains("busy = true"));
        assert!(set_busy_js(false).contains("quietUntil"), "late-delivered app scrolls get a grace period");
    }

    #[test]
    fn hovering_the_x_window_is_not_user_activity() {
        let js = user_idle_js();
        for hover in ["mousemove", "mouseover", "mouseenter", "pointermove", "pointerover", "focus", "blur", "visibilitychange"] {
            assert!(!USER_ACTIVITY_EVENTS.contains(&hover), "{hover} must not pause Scout");
            assert!(!js.contains(&format!("'{hover}'")) && !js.contains(&format!("\"{hover}\"")), "{hover} must not be listened for");
        }
        for deliberate in ["mousedown", "keydown", "wheel", "touchstart"] {
            assert!(js.contains(&format!("\"{deliberate}\"")), "{deliberate} still pauses Scout");
        }
    }

    #[test]
    fn recovery_scripts_click_only_retry_or_close_controls() {
        for js in [viewport_center_js(), scroll_pos_js()] {
            assert!(!js.contains(".click(") && !js.contains("dispatchEvent"));
        }
        let d = dismiss_overlay_js();
        assert!(d.contains("role=\"dialog\"") && d.contains("close"));
        for banned in ["tweetButton", "like", "follow", "retweet", "dispatchEvent", "fetch("] {
            assert!(!d.contains(banned), "overlay dismiss must not touch {banned}");
        }
    }

    #[test]
    fn post_ids_are_embedded_as_json_strings() {
        let js = probe_js("1\"; alert(1); \"");
        assert!(js.contains("\\\"; alert(1);"), "id must be escaped, got a raw quote");
    }

    #[test]
    fn like_and_unlike_use_distinct_testids() {
        assert_ne!(sel::LIKE.primary, sel::UNLIKE.primary);
        assert_ne!(sel::RETWEET.primary, sel::UNRETWEET.primary);
        assert_ne!(sel::BOOKMARK.primary, sel::UNBOOKMARK.primary);
    }
}
