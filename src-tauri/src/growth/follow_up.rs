use super::depth::depth_among;
use super::what_worked::{self, OwnPost};
use crate::drafts::repo as drepo;
use crate::error::AppResult;
use crate::learning::outcomes::{median, parse_ts, MIN_BASELINE_ITEMS};
use crate::util::{new_id, now_rfc3339};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;

const MUCH_BETTER: f64 = 2.0;
const MIN_VIEWS: f64 = 200.0;
const MIN_DEPTH: f64 = 10.0;
const WINDOW_SECS: i64 = 3 * 86_400;
const FEED_SOURCE: &str = "own_post";

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FollowUp {
    pub post_id: String,
    pub draft_id: String,
    pub text: String,
}

fn beats_the_usual(post: &OwnPost, others: &[&OwnPost], at_least: f64, value: impl Fn(&OwnPost) -> Option<f64>) -> bool {
    let mut usual: Vec<f64> = others.iter().filter_map(|p| value(p)).collect();
    if usual.len() < MIN_BASELINE_ITEMS {
        return false;
    }
    value(post).zip(median(&mut usual)).is_some_and(|(reached, usual)| reached >= at_least && reached >= MUCH_BETTER * usual)
}

fn does_much_better(post: &OwnPost, posts: &[OwnPost]) -> bool {
    let others: Vec<&OwnPost> = posts.iter().filter(|p| p.mature && p.platform_post_id != post.platform_post_id).collect();
    beats_the_usual(post, &others, MIN_VIEWS, |p| p.impressions.filter(|v| *v > 0).map(|v| v as f64))
        || beats_the_usual(post, &others, MIN_DEPTH, depth_among(posts))
}

fn last_link(conn: &Connection, profile_id: &str) -> AppResult<Option<String>> {
    let mut st = conn.prepare(
        "SELECT edited_text, published_at FROM ogc_drafts WHERE profile_id = ?1 AND status = 'published' AND edited_text LIKE '%https://%'
         UNION ALL
         SELECT edited_text, published_at FROM reply_drafts WHERE profile_id = ?1 AND status = 'published' AND edited_text LIKE '%https://%'
         ORDER BY 2 DESC LIMIT 20",
    )?;
    let texts: Vec<String> = st.query_map([profile_id], |r| r.get(0))?.collect::<Result<_, _>>()?;
    let is_own = |link: &&str| !link.starts_with("https://x.com/") && !link.starts_with("https://t.co/");
    Ok(texts.iter().flat_map(|t| t.split_whitespace()).filter(|w| w.starts_with("https://")).find(is_own).map(str::to_string))
}

fn own_post_row(conn: &Connection, profile_id: &str, handle: &str, post: &OwnPost) -> AppResult<String> {
    conn.execute(
        "INSERT OR IGNORE INTO observed_posts (id, profile_id, platform_post_id, author_handle, text, has_media, feed_source, posted_at, first_seen_at, metrics_at_capture_json)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, '{}')",
        params![new_id(), profile_id, post.platform_post_id, handle, post.text, post.has_media.unwrap_or(false), FEED_SOURCE, post.posted_at, now_rfc3339()],
    )?;
    Ok(conn.query_row("SELECT id FROM observed_posts WHERE profile_id = ?1 AND platform_post_id = ?2", params![profile_id, post.platform_post_id], |r| r.get(0))?)
}

pub fn offer(conn: &Connection, profile_id: &str, post_id: &str, now: i64) -> AppResult<Option<FollowUp>> {
    let (posts, _) = what_worked::load(conn, profile_id)?;
    let Some(post) = posts.iter().find(|p| p.platform_post_id == post_id) else { return Ok(None) };
    let fresh = post.posted_at.as_deref().and_then(parse_ts).is_some_and(|at| now - at < WINDOW_SECS);
    let Some(handle) = crate::analytics::ingest::profile_handle(conn, profile_id)?.filter(|_| fresh && does_much_better(post, &posts)) else {
        return Ok(None);
    };
    let observed = own_post_row(conn, profile_id, &handle, post)?;
    let draft: Option<(String, String)> = conn
        .query_row("SELECT id, status FROM reply_drafts WHERE observed_post_id = ?1 ORDER BY created_at LIMIT 1", [&observed], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?;
    let draft_id = match draft {
        Some((id, status)) if matches!(status.as_str(), "draft" | "failed") => id,
        Some(_) => return Ok(None),
        None => {
            let id = drepo::create(conn, profile_id, &observed, None)?;
            drepo::set_actions(conn, &id, &["reply".to_string()])?;
            if let Some(link) = last_link(conn, profile_id)? {
                drepo::save_edit(conn, &id, &format!("More on this: {link}"))?;
            }
            id
        }
    };
    let text = drepo::get_view(conn, &draft_id)?.edited_text;
    Ok(Some(FollowUp { post_id: post_id.to_string(), draft_id, text }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drafts::repo::testutil::{acknowledge, db};
    use crate::util::format_unix;

    const NOW: i64 = 1_800_000_000;

    fn own(conn: &Connection, profile: &str, id: &str, impressions: Option<i64>, likes: i64, hours_ago: i64) {
        let at = format_unix(NOW - hours_ago * 3_600);
        conn.execute(
            "INSERT INTO ogc_drafts (id, profile_id, topic_seed, initial_text, edited_text, model_used, status, published_at, published_post_id, created_at)
             VALUES ('d' || ?1, ?2, '', 't', 'Post ' || ?1, 'm', 'published', ?3, ?1, ?3)",
            params![id, profile, at],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO analytics_snapshots (id, profile_id, scope, platform_post_id, draft_kind, draft_id, captured_at, age_hours, impressions, likes, replies, reposts, bookmarks, raw_json)
             VALUES ('s' || ?1, ?2, 'post', ?1, 'ogc', 'd' || ?1, ?3, ?4, ?5, ?6, 0, 0, 0, '{}')",
            params![id, profile, format_unix(NOW), hours_ago as f64, impressions, likes],
        )
        .unwrap();
    }

    fn account() -> (Connection, String) {
        let (conn, profile) = db();
        acknowledge(&conn);
        conn.execute("UPDATE profiles SET handle = 'me' WHERE id = ?1", [&profile]).unwrap();
        (conn, profile)
    }

    #[test]
    fn a_post_far_above_the_usual_gets_one_follow_up_and_no_second_one() {
        let (conn, profile) = account();
        for (id, views, hours) in [("1", 900, 200), ("2", 1_000, 150), ("3", 1_100, 100), ("4", 2_500, 5), ("5", 1_500, 4)] {
            own(&conn, &profile, id, Some(views), 10, hours);
        }
        assert_eq!(offer(&conn, &profile, "5", NOW).unwrap(), None, "a little better is usual");
        assert_eq!(offer(&conn, &profile, "unknown", NOW).unwrap(), None);
        let first = offer(&conn, &profile, "4", NOW).unwrap().unwrap();
        assert_eq!((first.post_id.as_str(), first.text.as_str()), ("4", ""), "without a known link the user writes the text");
        drepo::save_edit(&conn, &first.draft_id, "The full story is in my newsletter.").unwrap();
        let again = offer(&conn, &profile, "4", NOW).unwrap().unwrap();
        assert_eq!((again.draft_id.as_str(), again.text.as_str()), (first.draft_id.as_str(), "The full story is in my newsletter."));

        let view = drepo::get_view(&conn, &first.draft_id).unwrap();
        assert_eq!((view.post.platform_post_id.as_str(), view.post.handle.as_str(), view.actions), ("4", "me", vec!["reply".to_string()]));
        crate::publish::repo::mark_published(&conn, &first.draft_id, Some("44"), None).unwrap();
        assert_eq!(offer(&conn, &profile, "4", NOW).unwrap(), None, "one follow-up for one post");
    }

    #[test]
    fn a_follow_up_that_the_user_discarded_does_not_come_back() {
        let (conn, profile) = account();
        for (id, views, hours) in [("1", 900, 200), ("2", 1_000, 150), ("3", 1_100, 100), ("4", 5_000, 5)] {
            own(&conn, &profile, id, Some(views), 10, hours);
        }
        let f = offer(&conn, &profile, "4", NOW).unwrap().unwrap();
        drepo::discard(&conn, &f.draft_id, None).unwrap();
        assert_eq!(offer(&conn, &profile, "4", NOW).unwrap(), None);
    }

    #[test]
    fn the_last_own_link_is_the_suggestion_and_old_posts_get_no_offer() {
        let (conn, profile) = account();
        for (id, views, hours) in [("1", 900, 200), ("2", 1_000, 150), ("3", 1_100, 100), ("4", 9_000, 90), ("5", 9_000, 5)] {
            own(&conn, &profile, id, Some(views), 10, hours);
        }
        conn.execute("UPDATE ogc_drafts SET edited_text = 'My guide https://example.com/guide and https://x.com/me/status/1' WHERE id = 'd1'", []).unwrap();
        assert_eq!(offer(&conn, &profile, "4", NOW).unwrap(), None, "nobody reads a reply under an old post");
        assert_eq!(offer(&conn, &profile, "5", NOW).unwrap().unwrap().text, "More on this: https://example.com/guide");
    }

    #[test]
    fn without_views_the_engagement_decides_and_a_new_account_gets_no_offer() {
        let (conn, profile) = account();
        own(&conn, &profile, "9", None, 80, 5);
        assert_eq!(offer(&conn, &profile, "9", NOW).unwrap(), None, "nothing to compare with");
        for (id, likes) in [("1", 10), ("2", 12), ("3", 9)] {
            own(&conn, &profile, id, Some(500), likes, 100);
        }
        assert!(offer(&conn, &profile, "9", NOW).unwrap().is_some());
    }

    #[test]
    fn a_post_with_the_usual_views_and_much_more_engagement_gets_an_offer() {
        let (conn, profile) = account();
        for (id, likes, hours) in [("1", 10, 200), ("2", 11, 150), ("3", 9, 100), ("4", 60, 30)] {
            own(&conn, &profile, id, Some(1_000), likes, hours);
        }
        assert!(offer(&conn, &profile, "4", NOW).unwrap().is_some());
    }

    #[test]
    fn two_views_instead_of_one_are_not_a_success() {
        let (conn, profile) = account();
        for (id, views, hours) in [("1", 10, 200), ("2", 12, 150), ("3", 9, 100), ("4", 90, 5)] {
            own(&conn, &profile, id, Some(views), 0, hours);
        }
        assert_eq!(offer(&conn, &profile, "4", NOW).unwrap(), None);
    }

    #[test]
    fn one_like_on_a_post_that_nobody_saw_is_not_a_success() {
        let (conn, profile) = account();
        for (id, views, likes, hours) in [("1", 1_000, 10, 200), ("2", 1_100, 11, 150), ("3", 900, 9, 100), ("4", 30, 1, 30), ("5", 250, 9, 30)] {
            own(&conn, &profile, id, Some(views), likes, hours);
        }
        for id in ["4", "5"] {
            assert_eq!(offer(&conn, &profile, id, NOW).unwrap(), None, "post {id} did worse than usual");
        }
    }
}
