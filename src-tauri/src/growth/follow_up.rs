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
    pub post_text: String,
    pub draft_id: String,
    pub text: String,
}

fn times_the_usual(post: &OwnPost, others: &[&OwnPost], at_least: f64, value: impl Fn(&OwnPost) -> Option<f64>) -> Option<f64> {
    let mut usual: Vec<f64> = others.iter().filter_map(|p| value(p)).collect();
    if usual.len() < MIN_BASELINE_ITEMS {
        return None;
    }
    let (reached, usual) = value(post).zip(median(&mut usual))?;
    (reached >= at_least && reached >= MUCH_BETTER * usual).then(|| reached / usual.max(1.0))
}

fn strength(post: &OwnPost, posts: &[OwnPost]) -> Option<f64> {
    let others: Vec<&OwnPost> = posts.iter().filter(|p| p.mature && p.platform_post_id != post.platform_post_id).collect();
    let by_views = times_the_usual(post, &others, MIN_VIEWS, |p| p.impressions.filter(|v| *v > 0).map(|v| v as f64));
    let by_depth = times_the_usual(post, &others, MIN_DEPTH, depth_among(posts));
    by_views.into_iter().chain(by_depth).max_by(f64::total_cmp)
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

pub fn offer(conn: &Connection, profile_id: &str, now: i64) -> AppResult<Option<FollowUp>> {
    let Some(handle) = crate::analytics::ingest::profile_handle(conn, profile_id)? else { return Ok(None) };
    let (posts, _) = what_worked::load(conn, profile_id)?;
    let is_fresh = |post: &&OwnPost| post.posted_at.as_deref().and_then(parse_ts).is_some_and(|at| now - at < WINDOW_SECS);
    let mut strong: Vec<(f64, &OwnPost)> = posts.iter().filter(is_fresh).filter_map(|post| Some((strength(post, &posts)?, post))).collect();
    strong.sort_by(|a, b| b.0.total_cmp(&a.0));
    for (_, post) in strong {
        if let Some(follow_up) = open_follow_up(conn, profile_id, &handle, post)? {
            return Ok(Some(follow_up));
        }
    }
    Ok(None)
}

fn open_follow_up(conn: &Connection, profile_id: &str, handle: &str, post: &OwnPost) -> AppResult<Option<FollowUp>> {
    let observed = own_post_row(conn, profile_id, handle, post)?;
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
    Ok(Some(FollowUp { post_id: post.platform_post_id.clone(), post_text: post.text.clone(), draft_id, text }))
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

    fn offered(conn: &Connection, profile: &str) -> Option<String> {
        offer(conn, profile, NOW).unwrap().map(|f| f.post_id)
    }

    fn usual_posts(conn: &Connection, profile: &str) {
        for (id, views, hours) in [("1", 900, 200), ("2", 1_000, 150), ("3", 1_100, 100)] {
            own(conn, profile, id, Some(views), 10, hours);
        }
    }

    #[test]
    fn a_post_far_above_the_usual_gets_one_follow_up_and_no_second_one() {
        let (conn, profile) = account();
        usual_posts(&conn, &profile);
        own(&conn, &profile, "5", Some(1_500), 10, 4);
        assert_eq!(offer(&conn, &profile, NOW).unwrap(), None, "a little better is usual");
        own(&conn, &profile, "4", Some(2_500), 10, 5);
        let first = offer(&conn, &profile, NOW).unwrap().unwrap();
        assert_eq!((first.post_id.as_str(), first.post_text.as_str(), first.text.as_str()), ("4", "Post 4", ""), "without a known link the user writes the text");
        drepo::save_edit(&conn, &first.draft_id, "The full story is in my newsletter.").unwrap();
        let again = offer(&conn, &profile, NOW).unwrap().unwrap();
        assert_eq!((again.draft_id.as_str(), again.text.as_str()), (first.draft_id.as_str(), "The full story is in my newsletter."));

        let view = drepo::get_view(&conn, &first.draft_id).unwrap();
        assert_eq!((view.post.platform_post_id.as_str(), view.post.handle.as_str(), view.actions), ("4", "me", vec!["reply".to_string()]));
        crate::publish::repo::mark_published(&conn, &first.draft_id, Some("44"), None).unwrap();
        assert_eq!(offer(&conn, &profile, NOW).unwrap(), None, "one follow-up for one post");
    }

    #[test]
    fn a_strong_post_is_found_while_it_still_spreads_and_not_only_among_the_best_of_all_time() {
        for (hours, likes) in [(6, 90), (30, 90), (30, 10)] {
            let (conn, profile) = account();
            for (id, days) in [("11", 40), ("12", 41), ("13", 42), ("14", 43), ("15", 44)] {
                own(&conn, &profile, id, Some(1_000), 60, days * 24);
            }
            for (id, days) in [("1", 10), ("2", 11), ("3", 12), ("4", 13), ("5", 14), ("6", 15), ("7", 16)] {
                own(&conn, &profile, id, Some(1_000), 10, days * 24);
            }
            own(&conn, &profile, "90", Some(9_000), likes, hours);
            assert_eq!(offered(&conn, &profile).as_deref(), Some("90"), "{hours} hours old with {likes} likes");
        }
    }

    #[test]
    fn the_strongest_post_comes_first_and_the_next_one_after_a_skip() {
        let (conn, profile) = account();
        usual_posts(&conn, &profile);
        own(&conn, &profile, "4", Some(3_000), 10, 5);
        own(&conn, &profile, "5", Some(9_000), 10, 20);
        let first = offer(&conn, &profile, NOW).unwrap().unwrap();
        assert_eq!(first.post_id, "5");
        drepo::discard(&conn, &first.draft_id, None).unwrap();
        assert_eq!(offered(&conn, &profile).as_deref(), Some("4"), "a skipped follow-up does not come back");
    }

    #[test]
    fn the_last_own_link_is_the_suggestion_and_old_posts_get_no_offer() {
        let (conn, profile) = account();
        usual_posts(&conn, &profile);
        own(&conn, &profile, "4", Some(9_000), 10, 90);
        conn.execute("UPDATE ogc_drafts SET edited_text = 'My guide https://example.com/guide and https://x.com/me/status/1' WHERE id = 'd1'", []).unwrap();
        assert_eq!(offered(&conn, &profile), None, "nobody reads a reply under an old post");
        own(&conn, &profile, "5", Some(9_000), 10, 5);
        assert_eq!(offer(&conn, &profile, NOW).unwrap().unwrap().text, "More on this: https://example.com/guide");
    }

    #[test]
    fn without_views_the_engagement_decides_and_a_new_account_gets_no_offer() {
        let (conn, profile) = account();
        own(&conn, &profile, "9", None, 80, 5);
        assert_eq!(offered(&conn, &profile), None, "nothing to compare with");
        for (id, likes) in [("1", 10), ("2", 12), ("3", 9)] {
            own(&conn, &profile, id, Some(500), likes, 100);
        }
        assert_eq!(offered(&conn, &profile).as_deref(), Some("9"));
    }

    #[test]
    fn a_post_with_the_usual_views_and_much_more_engagement_gets_an_offer() {
        let (conn, profile) = account();
        for (id, likes, hours) in [("1", 10, 200), ("2", 11, 150), ("3", 9, 100), ("4", 60, 30)] {
            own(&conn, &profile, id, Some(1_000), likes, hours);
        }
        assert_eq!(offered(&conn, &profile).as_deref(), Some("4"));
    }

    #[test]
    fn a_few_views_or_one_like_are_not_a_success() {
        for (usual_views, views, likes) in [(10, 90, 0), (1_000, 30, 1), (1_000, 250, 9)] {
            let (conn, profile) = account();
            for (id, hours) in [("1", 200), ("2", 150), ("3", 100)] {
                own(&conn, &profile, id, Some(usual_views), if usual_views == 10 { 0 } else { 10 }, hours);
            }
            own(&conn, &profile, "4", Some(views), likes, 30);
            assert_eq!(offered(&conn, &profile), None, "{views} views and {likes} likes");
        }
    }

    #[test]
    fn a_thread_counts_one_time_in_what_worked() {
        let (conn, profile) = account();
        usual_posts(&conn, &profile);
        for (part, target, views) in [(1, "", 4_000), (2, "51", 300), (3, "52", 200), (4, "53", 100), (5, "54", 90)] {
            let id = format!("5{part}");
            own(&conn, &profile, &id, Some(views), if part == 1 { 80 } else { 1 }, 30);
            conn.execute(
                "INSERT INTO publish_attempts (id, profile_id, draft_id, kind, target_post_id, body, clicked_at, outcome) VALUES ('try' || ?1, ?2, 'd' || ?1, 'post', ?3, 't', '2027-01-01T00:00:00Z', 'on_x')",
                params![id, profile, target],
            )
            .unwrap();
        }
        let seen = what_worked::view(&conn, &profile).unwrap();
        assert_eq!((seen.total_posts, seen.worked[0].platform_post_id.as_str(), seen.didnt.len()), (4, "51", 0));
        assert_eq!(offered(&conn, &profile).as_deref(), Some("51"), "the reply goes under the first part");
    }
}
