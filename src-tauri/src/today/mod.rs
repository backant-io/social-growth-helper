pub mod commands;

use crate::drafts::attempts::LATER_THREAD_PARTS;
use crate::error::{AppError, AppResult};
use crate::learning::outcomes::parse_ts;
use crate::storage::repo::{get_setting, set_setting};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

const GOALS_KEY: &str = "today_goals";
const MAX_REPLY_GOAL: u32 = 100;
const MAX_POST_GOAL: u32 = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
struct Goals {
    replies: u32,
    posts: u32,
}

impl Default for Goals {
    fn default() -> Self {
        Self { replies: 10, posts: 1 }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TodaySummary {
    pub replies_today: usize,
    pub reply_goal: u32,
    pub posts_today: usize,
    pub post_goal: u32,
    pub streak_days: u32,
    pub followers: Option<i64>,
    pub followers_change_7d: Option<i64>,
}

fn goals(conn: &Connection) -> AppResult<Goals> {
    Ok(get_setting(conn, GOALS_KEY)?.and_then(|raw| serde_json::from_str(&raw).ok()).unwrap_or_default())
}

pub fn set_goals(conn: &Connection, replies: u32, posts: u32) -> AppResult<()> {
    if replies > MAX_REPLY_GOAL || posts > MAX_POST_GOAL {
        return Err(AppError::Validation(format!("Set at most {MAX_REPLY_GOAL} replies and {MAX_POST_GOAL} posts a day.")));
    }
    let raw = serde_json::to_string(&Goals { replies, posts }).map_err(|e| AppError::Other(e.to_string()))?;
    set_setting(conn, GOALS_KEY, &raw)
}

fn local_day(unix: i64, tz_offset_minutes: i32) -> i64 {
    (unix - i64::from(tz_offset_minutes) * 60).div_euclid(86_400)
}

fn published_days(conn: &Connection, sql: &str, profile_id: &str, tz: i32) -> AppResult<Vec<i64>> {
    let mut st = conn.prepare(sql)?;
    let times: Vec<String> = st.query_map([profile_id], |r| r.get(0))?.collect::<Result<_, _>>()?;
    Ok(times.iter().filter_map(|t| parse_ts(t)).map(|t| local_day(t, tz)).collect())
}

fn streak(active: &HashSet<i64>, today: i64) -> u32 {
    let last = if active.contains(&today) { today } else { today - 1 };
    (0..).take_while(|back| active.contains(&(last - back))).count() as u32
}

fn followers(conn: &Connection, profile_id: &str) -> AppResult<(Option<i64>, Option<i64>)> {
    let total = conn
        .query_row(
            "SELECT followers_total FROM analytics_snapshots WHERE profile_id = ?1 AND scope = 'account' AND followers_total IS NOT NULL ORDER BY captured_at DESC, id DESC LIMIT 1",
            [profile_id],
            |r| r.get(0),
        )
        .optional()?;
    let change = conn
        .query_row("SELECT follower_delta FROM v_analytics_account_overview WHERE profile_id = ?1 AND period_days = 7", params![profile_id], |r| r.get(0))
        .optional()?
        .flatten();
    Ok((total, change))
}

pub fn summary(conn: &Connection, profile_id: &str, tz_offset_minutes: i32, now: i64) -> AppResult<TodaySummary> {
    let days = |sql: &str| published_days(conn, sql, profile_id, tz_offset_minutes);
    let replies = days("SELECT published_at FROM reply_drafts WHERE profile_id = ?1 AND status = 'published' AND draft_kind = 'reply' AND published_at IS NOT NULL")?;
    let posts = days(&format!(
        "SELECT published_at FROM ogc_drafts WHERE profile_id = ?1 AND status = 'published' AND published_at IS NOT NULL AND id NOT IN ({LATER_THREAD_PARTS})
         UNION ALL
         SELECT published_at FROM reply_drafts WHERE profile_id = ?1 AND status = 'published' AND draft_kind = 'quote' AND published_at IS NOT NULL"
    ))?;
    let today = local_day(now, tz_offset_minutes);
    let on = |days: &[i64]| days.iter().filter(|d| **d == today).count();
    let goals = goals(conn)?;
    let (followers, followers_change_7d) = followers(conn, profile_id)?;
    Ok(TodaySummary {
        replies_today: on(&replies),
        reply_goal: goals.replies,
        posts_today: on(&posts),
        post_goal: goals.posts,
        streak_days: streak(&replies.into_iter().chain(posts).collect(), today),
        followers,
        followers_change_7d,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drafts::repo::testutil::{db, post};
    use crate::util::format_unix;

    const DAY: i64 = 86_400;
    const NOW: i64 = 1_799_969_400;
    const BERLIN: i32 = -60;

    fn reply(conn: &Connection, profile: &str, id: &str, kind: &str, at: i64) {
        let observed = post(conn, profile, id, "alice", "a post");
        let d = crate::drafts::repo::create(conn, profile, &observed, None).unwrap();
        conn.execute("UPDATE reply_drafts SET status = 'published', draft_kind = ?2, published_at = ?3 WHERE id = ?1", params![d, kind, format_unix(at)]).unwrap();
    }

    fn own_post(conn: &Connection, profile: &str, id: &str, at: i64) {
        conn.execute(
            "INSERT INTO ogc_drafts (id, profile_id, topic_seed, initial_text, edited_text, model_used, status, published_at, created_at) VALUES (?1, ?2, '', 't', 't', 'm', 'published', ?3, ?3)",
            params![id, profile, format_unix(at)],
        )
        .unwrap();
    }

    #[test]
    fn a_new_user_sees_the_default_goals_and_no_invented_numbers() {
        let (conn, profile) = db();
        let s = summary(&conn, &profile, BERLIN, NOW).unwrap();
        assert_eq!(s, TodaySummary { replies_today: 0, reply_goal: 10, posts_today: 0, post_goal: 1, streak_days: 0, followers: None, followers_change_7d: None });
    }

    #[test]
    fn the_day_starts_at_local_midnight() {
        assert_eq!(format_unix(NOW), "2027-01-14T23:30:00Z");
        let (conn, profile) = db();
        reply(&conn, &profile, "1", "reply", NOW - 20 * 60);
        reply(&conn, &profile, "2", "reply", NOW - 40 * 60);
        reply(&conn, &profile, "3", "quote", NOW - 60);
        own_post(&conn, &profile, "p", NOW - 120);
        let berlin = summary(&conn, &profile, BERLIN, NOW).unwrap();
        assert_eq!((berlin.replies_today, berlin.posts_today), (1, 2), "a quote is a post on the profile");
        let utc = summary(&conn, &profile, 0, NOW).unwrap();
        assert_eq!((utc.replies_today, utc.posts_today), (2, 2));
    }

    #[test]
    fn a_streak_survives_until_the_day_ends_and_stops_at_a_gap() {
        let (conn, profile) = db();
        reply(&conn, &profile, "1", "reply", NOW - DAY);
        own_post(&conn, &profile, "p", NOW - 2 * DAY);
        reply(&conn, &profile, "4", "reply", NOW - 4 * DAY);
        assert_eq!(summary(&conn, &profile, 0, NOW).unwrap().streak_days, 2, "nothing today yet");
        reply(&conn, &profile, "5", "reply", NOW);
        assert_eq!(summary(&conn, &profile, 0, NOW).unwrap().streak_days, 3);
        assert_eq!(summary(&conn, &profile, 0, NOW + 2 * DAY).unwrap().streak_days, 0);
    }

    #[test]
    fn a_thread_is_one_post_also_when_it_ends_after_midnight() {
        let (conn, profile) = db();
        for (index, at) in [NOW - 120, NOW - 60, NOW + DAY].into_iter().enumerate() {
            let id = format!("part-{index}");
            own_post(&conn, &profile, &id, at);
            answers(&conn, &profile, &id, if index == 0 { "" } else { "900" });
        }
        own_post(&conn, &profile, "alone", NOW - 30);
        assert_eq!(summary(&conn, &profile, 0, NOW).unwrap().posts_today, 2);
        let next_day = summary(&conn, &profile, 0, NOW + DAY).unwrap();
        assert_eq!((next_day.posts_today, next_day.streak_days), (0, 1));
    }

    fn answers(conn: &Connection, profile: &str, draft_id: &str, target_post_id: &str) {
        conn.execute(
            "INSERT INTO publish_attempts (id, profile_id, draft_id, kind, target_post_id, body, clicked_at, outcome) VALUES ('try-' || ?1, ?2, ?1, 'post', ?3, 't', '2027-01-14T23:00:00Z', 'on_x')",
            params![draft_id, profile, target_post_id],
        )
        .unwrap();
    }

    #[test]
    fn goals_are_stored_and_nonsense_is_refused() {
        let (conn, profile) = db();
        set_goals(&conn, 25, 0).unwrap();
        let s = summary(&conn, &profile, 0, NOW).unwrap();
        assert_eq!((s.reply_goal, s.post_goal), (25, 0));
        assert!(set_goals(&conn, 101, 1).is_err() && set_goals(&conn, 1, 21).is_err());
        assert_eq!(summary(&conn, &profile, 0, NOW).unwrap().reply_goal, 25);
    }

    #[test]
    fn followers_come_from_the_profile_page_and_the_change_from_analytics() {
        let (conn, profile) = db();
        for (id, total, at) in [("a", 1_100, NOW - 7 * DAY), ("b", 1_157, NOW)] {
            conn.execute(
                "INSERT INTO analytics_snapshots (id, profile_id, scope, captured_at, followers_total) VALUES (?1, ?2, 'account', ?3, ?4)",
                params![id, profile, format_unix(at), total],
            )
            .unwrap();
        }
        conn.execute(
            "INSERT INTO analytics_period_snapshots (id, profile_id, period_days, captured_at, followers_total, follower_delta) VALUES ('p', ?1, 7, ?2, NULL, 57)",
            params![profile, format_unix(NOW)],
        )
        .unwrap();
        let s = summary(&conn, &profile, 0, NOW).unwrap();
        assert_eq!((s.followers, s.followers_change_7d), (Some(1_157), Some(57)));
    }
}
