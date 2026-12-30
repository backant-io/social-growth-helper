use super::numbers::{extract_labeled_metric, find_int_by_keys, grid_metric, parse_compact_count};
use crate::browser::CapturedNetworkResponse;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct PostMetrics {
    pub platform_post_id: String,
    pub author: Option<String>,
    pub text: Option<String>,
    pub posted_at: Option<String>,
    pub is_reply: bool,
    pub impressions: Option<i64>,
    pub likes: Option<i64>,
    pub replies: Option<i64>,
    pub reposts: Option<i64>,
    pub bookmarks: Option<i64>,
    pub profile_visits: Option<i64>,
    pub link_clicks: Option<i64>,
    pub engagement_rate: Option<f64>,
    pub source: String,
    pub raw_json: Value,
}

pub const POST_ANALYTICS_DOM_JS: &str = r#"(() => {
  const url = location.href || '';
  const bodyText = (document.body?.innerText || '').slice(0, 4000);
  const lowerBody = bodyText.toLowerCase();
  let state = 'ok';
  if (/\/i\/(flow\/login|jf\/onboarding\/web)|\/login\b/i.test(url)) state = 'logged_out';
  else if (/\/account\/access|arkose|challenge/i.test(url) || /verify your identity|confirm you('|’)re human|unusual login/i.test(lowerBody)) state = 'challenge';
  else if (/account is locked/i.test(lowerBody)) state = 'locked';
  else if (/account is suspended/i.test(lowerBody)) state = 'suspended';
  const postId = (url.match(/\/status\/(\d+)/) || [])[1] || '';
  const postPage = postId ? document : null;
  const isOwnLink = (a) => (a.getAttribute('href') || '').split(/[?#]/)[0].split('/').includes(postId);
  const articles = Array.from(postPage?.querySelectorAll('article[data-testid="tweet"]') || []);
  const own = articles.find((a) => Array.from(a.querySelectorAll('a[href*="/status/"]')).some(isOwnLink)) || null;
  const grab = (root, sel) => root?.querySelector(sel)?.innerText?.trim() || null;
  const ariaCount = (sel) => {
    const el = own?.querySelector(sel);
    return el ? (el.getAttribute('aria-label') || el.innerText || '').trim() : null;
  };
  const viewLink = own?.querySelector('a[href*="/analytics"]');
  const hasArticle = articles.length > 0;
  const hasAnalytics = !!postPage && (/(impressions|profile visits|engagements|link clicks)/i.test(bodyText)
    || !!postPage.querySelector('[data-testid="impressions"], [data-testid="engagements"]'));
  const gone = !hasArticle && !hasAnalytics
    && /(this post doesn.t exist|page doesn.t exist|this post was deleted|account (?:no longer exists|doesn.t exist))/i.test(bodyText);
  const switcher = document.querySelector('[data-testid="SideNav_AccountSwitcher_Button"]')?.innerText || '';
  const handleMatch = switcher.match(/@([A-Za-z0-9_]{1,15})/);
  return {
    url,
    state,
    found: hasArticle || hasAnalytics,
    gone,
    handle: handleMatch ? handleMatch[1] : null,
    impressions: grab(postPage, '[data-testid="impressions"]') || (viewLink?.getAttribute('aria-label') || viewLink?.innerText || null),
    engagements: grab(postPage, '[data-testid="engagements"]'),
    likes: ariaCount('[data-testid="like"], [data-testid="unlike"]'),
    replies: ariaCount('[data-testid="reply"]'),
    reposts: ariaCount('[data-testid="retweet"], [data-testid="unretweet"]'),
    bookmarks: ariaCount('[data-testid="bookmark"], [data-testid="removeBookmark"]'),
    tweetText: grab(own, '[data-testid="tweetText"]'),
    postedAt: own?.querySelector('time')?.getAttribute('datetime') || null,
    bodySnippet: postPage ? bodyText.slice(0, 2500) : ''
  };
})()"#;

#[derive(Clone, Copy, PartialEq, Eq)]
enum PostResponse {
    Activity,
    Conversation,
}

impl PostResponse {
    fn of(url: &str) -> Option<Self> {
        let url = url.to_lowercase();
        if url.contains("tweetdetail") {
            return Some(Self::Conversation);
        }
        (url.contains("tweetactivity") || url.contains("analytics")).then_some(Self::Activity)
    }

    fn counters(self, body: &Value, post_id: &str) -> Option<(PostMetrics, Option<i64>)> {
        match self {
            Self::Activity => activity_counters(body),
            Self::Conversation => find_post(body, post_id).map(|post| (conversation_counters(post), None)),
        }
    }
}

fn activity_counters(body: &Value) -> Option<(PostMetrics, Option<i64>)> {
    let metric = |names: &[&str]| grid_metric(body, names).or_else(|| find_int_by_keys(body, names));
    let engagements = metric(&["Engagements", "engagements"]);
    let found = PostMetrics {
        impressions: metric(&["Impressions", "impressions", "impression_count", "views"]),
        likes: metric(&["Likes", "likes", "favorite_count"]),
        replies: metric(&["Replies", "replies", "reply_count"]),
        reposts: metric(&["Retweets", "Reposts", "reposts", "retweet_count"]),
        bookmarks: metric(&["Bookmarks", "bookmarks", "bookmark_count"]),
        profile_visits: metric(&["ProfileVisits", "profile_visits", "user_profile_clicks", "ProfileClicks"]),
        link_clicks: metric(&["LinkClicks", "link_clicks", "url_link_clicks", "UrlClicks"]),
        raw_json: body.clone(),
        ..Default::default()
    };
    (found.impressions.is_some() || found.likes.is_some() || engagements.is_some()).then_some((found, engagements))
}

fn find_post<'a>(body: &'a Value, post_id: &str) -> Option<&'a Value> {
    match body {
        Value::Object(map) if map.contains_key("legacy") && map.get("rest_id").and_then(Value::as_str) == Some(post_id) => Some(body),
        Value::Object(map) => map.values().find_map(|v| find_post(v, post_id)),
        Value::Array(items) => items.iter().find_map(|v| find_post(v, post_id)),
        _ => None,
    }
}

fn conversation_counters(post: &Value) -> PostMetrics {
    let counter = |field: &str| post["legacy"][field].as_i64();
    PostMetrics {
        impressions: post["views"]["count"].as_str().and_then(parse_compact_count),
        likes: counter("favorite_count"),
        replies: counter("reply_count"),
        reposts: counter("retweet_count"),
        bookmarks: counter("bookmark_count"),
        raw_json: post.clone(),
        ..Default::default()
    }
}

pub fn parse_post_metrics(
    platform_post_id: &str,
    network: &[CapturedNetworkResponse],
    dom: &Value,
) -> PostMetrics {
    let mut out = PostMetrics {
        platform_post_id: platform_post_id.to_string(),
        text: dom.get("tweetText").and_then(Value::as_str).map(ToString::to_string),
        posted_at: dom.get("postedAt").and_then(Value::as_str).map(ToString::to_string),
        raw_json: dom.clone(),
        ..Default::default()
    };

    let mut engagements = None;
    for source in [PostResponse::Activity, PostResponse::Conversation] {
        for resp in network.iter().filter(|r| r.status == 200 && PostResponse::of(&r.url) == Some(source)) {
            let Ok(body) = serde_json::from_str::<Value>(&resp.body) else { continue };
            let Some((found, found_engagements)) = source.counters(&body, platform_post_id) else { continue };
            out.impressions = out.impressions.or(found.impressions);
            out.likes = out.likes.or(found.likes);
            out.replies = out.replies.or(found.replies);
            out.reposts = out.reposts.or(found.reposts);
            out.bookmarks = out.bookmarks.or(found.bookmarks);
            out.profile_visits = out.profile_visits.or(found.profile_visits);
            out.link_clicks = out.link_clicks.or(found.link_clicks);
            engagements = engagements.or(found_engagements);
            if out.source.is_empty() {
                out.source = "graphql".into();
                out.raw_json = found.raw_json;
            }
        }
    }
    if !out.source.is_empty() {
        out.engagement_rate = compute_engagement_rate(out.impressions, engagements, out.likes, out.replies, out.reposts, out.bookmarks);
        return out;
    }

    let str_field = |k: &str| dom.get(k).and_then(Value::as_str);
    out.impressions = str_field("impressions").and_then(parse_compact_count);
    out.likes = str_field("likes").and_then(parse_compact_count);
    out.replies = str_field("replies").and_then(parse_compact_count);
    out.reposts = str_field("reposts").and_then(parse_compact_count);
    out.bookmarks = str_field("bookmarks").and_then(parse_compact_count);
    let dom_eng = str_field("engagements").and_then(parse_compact_count);

    let snippet = str_field("bodySnippet").unwrap_or_default();
    if out.impressions.is_none() {
        out.impressions = extract_labeled_metric(snippet, "Impressions").and_then(|s| parse_compact_count(&s));
    }
    if out.profile_visits.is_none() {
        out.profile_visits = extract_labeled_metric(snippet, "Profile visits").and_then(|s| parse_compact_count(&s));
    }
    if out.link_clicks.is_none() {
        out.link_clicks = extract_labeled_metric(snippet, "Link clicks").and_then(|s| parse_compact_count(&s));
    }

    out.engagement_rate = compute_engagement_rate(out.impressions, dom_eng, out.likes, out.replies, out.reposts, out.bookmarks);
    out.source = if out.impressions.is_some()
        || out.likes.is_some()
        || out.replies.is_some()
        || out.profile_visits.is_some()
        || out.link_clicks.is_some()
    {
        "dom_fallback".into()
    } else {
        "empty".into()
    };
    out
}

pub fn compute_engagement_rate(
    impressions: Option<i64>,
    explicit_engagements: Option<i64>,
    likes: Option<i64>,
    replies: Option<i64>,
    reposts: Option<i64>,
    bookmarks: Option<i64>,
) -> Option<f64> {
    let imp = impressions.filter(|views| *views > 0)?;
    let eng = match explicit_engagements {
        Some(total) => total,
        None => likes? + replies? + reposts? + bookmarks.unwrap_or(0),
    };
    Some(((eng as f64 / imp as f64) * 10000.0).round() / 100.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_post_activity_graphql_visits_and_clicks() {
        let gql = vec![CapturedNetworkResponse {
            url: "https://x.com/i/api/graphql/abc/TweetActivityQuery".into(),
            status: 200,
            body: json!({
                "data": {
                    "tweetResult": {
                        "result": {
                            "impressions": 4200,
                            "likes": 88,
                            "replies": 12,
                            "retweets": 9,
                            "bookmarks": 21,
                            "ProfileVisits": 64,
                            "LinkClicks": 17,
                            "Engagements": 147
                        }
                    }
                }
            })
            .to_string(),
        }];
        let m = parse_post_metrics("9001", &gql, &json!({}));
        assert_eq!(m.source, "graphql");
        assert_eq!(m.impressions, Some(4200));
        assert_eq!(m.profile_visits, Some(64));
        assert_eq!(m.link_clicks, Some(17));
        assert_eq!(m.engagement_rate, Some(3.5));
    }

    #[test]
    fn a_rate_needs_views_and_each_public_counter() {
        let rate = |views, total, likes, replies| compute_engagement_rate(views, total, likes, replies, Some(0), None);
        assert_eq!(rate(Some(1000), None, Some(40), Some(10)), Some(5.0), "the bookmarks are not on each page of X");
        assert_eq!(rate(Some(1000), Some(60), None, None), Some(6.0));
        assert_eq!(rate(Some(1000), None, Some(40), None), None, "unknown replies are not 0 replies");
        assert_eq!(rate(Some(0), None, Some(0), Some(0)), None);
        assert_eq!(rate(None, None, Some(40), Some(10)), None);
    }

    #[test]
    fn parses_post_analytics_dom_labeled_visits_and_clicks() {
        let dom = json!({
            "state": "ok",
            "found": true,
            "gone": false,
            "impressions": "4.2K",
            "likes": "88 Likes",
            "replies": "12",
            "bodySnippet": "Impressions\n4.2K\nProfile visits\n64\nLink clicks\n17\nEngagements\n147"
        });
        let m = parse_post_metrics("9001", &[], &dom);
        assert_eq!(m.source, "dom_fallback");
        assert_eq!(m.impressions, Some(4200));
        assert_eq!(m.profile_visits, Some(64));
        assert_eq!(m.link_clicks, Some(17));
    }

    fn response(operation: &str, body: Value) -> CapturedNetworkResponse {
        CapturedNetworkResponse { url: format!("https://x.com/i/api/graphql/abc/{operation}"), status: 200, body: body.to_string() }
    }

    fn grid(metrics: &[(&str, Value)]) -> Value {
        let rows: Vec<Value> = metrics.iter().map(|(kind, value)| json!({ "metric_type": kind, "metric_value": value })).collect();
        json!({ "data": { "tweet_result": { "result": { "rest_id": "9001", "analytics": { "grid_metrics": rows } } } } })
    }

    fn conversation() -> Value {
        json!({ "data": { "threaded_conversation": { "entries": [
            { "result": { "rest_id": "5000", "views": { "count": "900000" }, "legacy": { "favorite_count": 12000, "reply_count": 800, "retweet_count": 950, "bookmark_count": 400 } } },
            { "result": { "rest_id": "9001", "views": { "count": "310" }, "legacy": { "favorite_count": 7, "reply_count": 1, "retweet_count": 0, "bookmark_count": 2 } } }
        ] } } })
    }

    #[test]
    fn reads_impressions_visits_and_clicks_from_grid_metrics() {
        let body = grid(&[
            ("Engagements", json!(41)),
            ("Impressions", json!(1640)),
            ("ProfileVisits", json!("23")),
            ("LinkClicks", json!(6)),
            ("DetailExpands", json!(11)),
        ]);
        let m = parse_post_metrics("9001", &[response("TweetActivityQuery", body)], &json!({}));
        assert_eq!((m.impressions, m.profile_visits, m.link_clicks), (Some(1640), Some(23), Some(6)));
        assert_eq!(m.engagement_rate, Some(2.5));
        assert_eq!(m.source, "graphql");
    }

    #[test]
    fn a_grid_metric_without_a_value_stays_unknown() {
        let m = parse_post_metrics("9001", &[response("TweetActivityQuery", grid(&[("Impressions", json!(90)), ("UrlClicks", Value::Null)]))], &json!({}));
        assert_eq!((m.impressions, m.link_clicks), (Some(90), None));
    }

    #[test]
    fn a_reply_never_gets_the_counters_of_the_post_above_it() {
        let detail = response("TweetDetail", conversation());
        let alone = parse_post_metrics("9001", std::slice::from_ref(&detail), &json!({}));
        assert_eq!((alone.impressions, alone.likes, alone.replies, alone.reposts, alone.bookmarks), (Some(310), Some(7), Some(1), Some(0), Some(2)));

        let activity = response("TweetActivityQuery", grid(&[("Impressions", json!(320)), ("LinkClicks", json!(4))]));
        let both = parse_post_metrics("9001", &[detail, activity], &json!({}));
        assert_eq!((both.impressions, both.likes, both.link_clicks), (Some(320), Some(7), Some(4)));

        let other = parse_post_metrics("7777", &[response("TweetDetail", conversation())], &json!({}));
        assert_eq!((other.source.as_str(), other.likes), ("empty", None));
    }
}
