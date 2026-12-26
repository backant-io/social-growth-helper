use super::{list, prelude, sel};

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
const ENGAGE_KIND = /repl|antwort|respuesta|r[eé]ponse|risposta|like|gusta|aime|gef[aä]llt|mi piace|repost|retweet|retuit|republi|bookmark|lesezeichen|marcador|signet|favori|segnalibr|view|aufruf|impression|visualiz|\bvues?\b|ansicht|angezeigt/i;
const VIEW_KIND = /view|aufruf|impression|visualiz|\bvues?\b|ansicht|angezeigt/i;
const metricsLabel = (root) => {{
  const groups = [...root.querySelectorAll({metrics}[0])];
  const hit = groups.find(g => {{
    const label = (g.getAttribute('aria-label') || '').trim();
    return label && /\d/.test(label) && ENGAGE_KIND.test(label);
  }});
  let label = hit ? (hit.getAttribute('aria-label') || '').trim() : '';
  if (!label) {{
    // Fall back to first group that is not bare media chrome.
    const skip = /^(video|gif|photo|image|media|play|pause|audio)$/i;
    const other = groups.find(g => {{
      const gLabel = (g.getAttribute('aria-label') || '').trim();
      return gLabel && !skip.test(gLabel);
    }});
    if (other) label = (other.getAttribute('aria-label') || '').trim();
  }}
  // Current X timelines keep views on the analytics link, not in the engagement group.
  const quoted = $all({quote}, root);
  const viewsLink = [...root.querySelectorAll({views}[0])].find(el => !(quoted && quoted.contains(el)));
  if (viewsLink) {{
    const aria = (viewsLink.getAttribute('aria-label') || '').trim();
    const text = (viewsLink.innerText || '').trim().replace(/\s+/g, ' ');
    let bit = /\d/.test(aria) ? aria : text;
    if (bit && /\d/.test(bit)) {{
      if (!VIEW_KIND.test(bit)) bit = bit + ' views';
      const already = label && /\d/.test(label) && VIEW_KIND.test(label);
      if (!already) label = label ? (label + ', ' + bit) : bit;
    }}
  }}
  if (label) return label;
  const lines = (root.innerText || '').split('\n').map(s => s.trim()).filter(Boolean);
  const written = [...root.querySelectorAll('[data-testid="tweetText"]')].map(el => el.innerText || '').join('\n');
  const metricLines = lines.filter(line => /\d/.test(line) && ENGAGE_KIND.test(line) && line.length < 80 && !written.includes(line));
  return metricLines.length ? metricLines.join(', ') : null;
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
    has_media: {media_sel}.some(sel => [...a.querySelectorAll(sel)].some(el => !quote || !quote.contains(el))),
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
        views = list(&sel::VIEWS_LINK),
        quote = list(&sel::QUOTE_CARD),
        image = list(&sel::IMAGE),
        video_player = list(&sel::VIDEO_PLAYER),
        more = list(&sel::SHOW_MORE),
    )
}

