//! Best time to tweet: suggest local hours from our own analytics.

use crate::analytics::schedule::parse_rfc3339_unix;
use crate::error::AppResult;
use rusqlite::Connection;
use serde::Serialize;

/// Need at least two weeks between the earliest and latest engagement sample.
pub const MIN_SPAN_SECS: i64 = 14 * 24 * 3600;
/// Too few samples → calm empty state, never a generic "post at 9am" table.
pub const MIN_SAMPLES: i64 = 10;
/// How many peak hours to surface when data is enough.
pub const TOP_HOURS: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BestTimeStatus {
    Ready,
    Insufficient,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HourBucket {
    /// Local hour 0–23 (viewer offset applied).
    pub hour: u8,
    pub weight: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BestTimeSuggestion {
    pub status: BestTimeStatus,
    pub hours: Vec<HourBucket>,
    pub sample_count: i64,
    pub span_days: f64,
    /// Calm copy for the UI (empty-state or one-line tip). Never invents generic peak hours.
    pub message: String,
}

/// Convert a UTC unix instant to local hour using the same convention as
/// `Date.getTimezoneOffset()` (minutes to add to local to get UTC).
pub fn local_hour(unix: i64, tz_offset_minutes: i32) -> u8 {
    let local = unix - (tz_offset_minutes as i64) * 60;
    let rem = local.rem_euclid(86_400);
    (rem / 3600) as u8
}

pub fn suggest_from_replies(written_at: &[i64], tz_offset_minutes: i32) -> BestTimeSuggestion {
    let sample_count = written_at.len() as i64;
    let (Some(first), Some(last)) = (written_at.iter().min(), written_at.iter().max()) else {
        return insufficient(0, 0.0);
    };
    let span = last - first;
    let span_days = span as f64 / 86_400.0;
    if sample_count < MIN_SAMPLES || span < MIN_SPAN_SECS {
        return insufficient(sample_count, span_days);
    }

    let mut hours: Vec<HourBucket> = (0..24).map(|hour| HourBucket { hour, weight: written_at.iter().filter(|at| local_hour(**at, tz_offset_minutes) == hour).count() as i64 }).filter(|h| h.weight > 0).collect();
    hours.sort_by(|a, b| b.weight.cmp(&a.weight).then(a.hour.cmp(&b.hour)));
    hours.truncate(TOP_HOURS);

    BestTimeSuggestion { status: BestTimeStatus::Ready, message: format_ready_message(&hours), hours, sample_count, span_days }
}

fn insufficient(sample_count: i64, span_days: f64) -> BestTimeSuggestion {
    BestTimeSuggestion {
        status: BestTimeStatus::Insufficient,
        hours: Vec::new(),
        sample_count,
        span_days,
        message: "Best times need replies to you from about 2 weeks.".into(),
    }
}

fn format_ready_message(hours: &[HourBucket]) -> String {
    if hours.is_empty() {
        return "Not enough of a pattern yet.".into();
    }
    let labels: Vec<String> = hours.iter().map(|h| hour_label(h.hour)).collect();
    let when = match labels.as_slice() {
        [a] => a.clone(),
        [a, b] => format!("{a} and {b}"),
        [a, b, c] => format!("{a}, {b}, and {c}"),
        rest => rest.join(", "),
    };
    format!("People answer you most around {when}.")
}

fn hour_label(h: u8) -> String {
    let v = h % 24;
    match v {
        0 => "midnight".into(),
        12 => "noon".into(),
        1..=11 => format!("{v} am"),
        _ => format!("{} pm", v - 12),
    }
}

fn replies_to_us(conn: &Connection, profile_id: &str) -> AppResult<Vec<i64>> {
    let mut stmt = conn.prepare(
        "SELECT posted_at FROM observed_posts WHERE profile_id = ?1 AND posted_at IS NOT NULL AND id IN (
             SELECT observed_post_id FROM first_hour_replies WHERE profile_id = ?1
             UNION SELECT observed_post_id FROM inbox_items WHERE profile_id = ?1)",
    )?;
    let written = stmt.query_map([profile_id], |r| r.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?;
    Ok(written.iter().filter_map(|at| parse_rfc3339_unix(at)).collect())
}

pub fn suggest(conn: &Connection, profile_id: &str, tz_offset_minutes: i32) -> AppResult<BestTimeSuggestion> {
    Ok(suggest_from_replies(&replies_to_us(conn, profile_id)?, tz_offset_minutes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::formats::repo::testing::db;
    use crate::util::new_id;
    use rusqlite::params;

    #[test]
    fn local_hour_matches_js_timezone_offset_convention() {
        // 2026-06-15 12:00:00Z
        let noon_utc = parse_rfc3339_unix("2026-06-15T12:00:00Z").unwrap();
        assert_eq!(local_hour(noon_utc, 0), 12);
        // Berlin summer UTC+2 → getTimezoneOffset() = -120 → local 14:00
        assert_eq!(local_hour(noon_utc, -120), 14);
        // US Pacific UTC-7 → getTimezoneOffset() = 420 → local 05:00
        assert_eq!(local_hour(noon_utc, 420), 5);
    }

    const DAY: i64 = 86_400;

    #[test]
    fn insufficient_when_empty_or_short_span_or_few_replies() {
        let start = 1_700_000_000;
        let short: Vec<i64> = (0..10).map(|i| start + i * DAY / 4).collect();
        let few = [start, start + 15 * DAY, start + 16 * DAY];
        for (written, count) in [(&[][..], 0), (&short, 10), (&few, 3)] {
            let out = suggest_from_replies(written, 0);
            assert_eq!((out.status, out.hours.len(), out.sample_count), (BestTimeStatus::Insufficient, 0, count));
            assert!(out.message.contains("2 weeks"));
        }
    }

    #[test]
    fn the_hours_with_the_most_replies_come_first_in_local_time() {
        let nine = parse_rfc3339_unix("2026-01-01T09:00:00Z").unwrap();
        let written: Vec<i64> = (0..16).flat_map(|day| [nine + day * DAY, nine + day * DAY + 60, nine + day * DAY + 3 * 3600]).collect();
        let out = suggest_from_replies(&written, -60);
        assert_eq!(out.status, BestTimeStatus::Ready);
        assert_eq!(out.hours, [HourBucket { hour: 10, weight: 32 }, HourBucket { hour: 13, weight: 16 }]);
        assert_eq!(out.message, "People answer you most around 10 am and 1 pm.");
    }

    fn store_reply(conn: &Connection, pid: &str, written_at: Option<&str>, read_at: &str, is_in_inbox: bool) {
        let (watched, observed) = (new_id(), new_id());
        conn.execute(
            "INSERT INTO observed_posts (id, profile_id, platform_post_id, author_handle, text, feed_source, posted_at, first_seen_at, metrics_at_capture_json)
             VALUES (?1, ?2, ?3, 'alice', 'nice', 'own_thread', ?4, ?5, '{}')",
            params![observed, pid, new_id(), written_at, read_at],
        )
        .unwrap();
        if is_in_inbox {
            conn.execute("INSERT INTO inbox_items (profile_id, observed_post_id, first_seen_at) VALUES (?1, ?2, ?3)", [pid, &observed, read_at]).unwrap();
            return;
        }
        conn.execute(
            "INSERT INTO own_watched_posts (id, profile_id, platform_post_id, handle, text, published_at, source, created_at) VALUES (?1, ?2, ?3, 'me', 'hi', ?4, 'manual', ?4)",
            params![watched, pid, new_id(), read_at],
        )
        .unwrap();
        conn.execute("INSERT INTO first_hour_replies (id, profile_id, watched_post_id, observed_post_id, first_seen_at) VALUES (?1, ?2, ?3, ?4, ?5)", params![new_id(), pid, watched, observed, read_at]).unwrap();
    }

    #[test]
    fn the_hour_is_when_people_wrote_and_not_when_the_app_read_x() {
        let (conn, pid, _d) = db();
        assert_eq!(suggest(&conn, &pid, 0).unwrap().status, BestTimeStatus::Insufficient);
        for day in 1..=16 {
            let read_at = format!("2026-02-{:02}T09:00:00Z", day + 1);
            store_reply(&conn, &pid, Some(&format!("2026-02-{day:02}T20:10:00.000Z")), &read_at, false);
            store_reply(&conn, &pid, Some(&format!("2026-02-{day:02}T21:10:00.000Z")), &read_at, true);
            store_reply(&conn, &pid, Some(&format!("2026-02-{day:02}T21:20:00.000Z")), &read_at, true);
            store_reply(&conn, &pid, None, &read_at, true);
            conn.execute(
                "INSERT INTO analytics_snapshots (id, profile_id, scope, platform_post_id, captured_at, replies, profile_visits) VALUES (?1, ?2, 'post', '111', ?3, ?4, ?5)",
                params![new_id(), pid, read_at, day * 5, day * 40],
            )
            .unwrap();
        }
        let out = suggest(&conn, &pid, 0).unwrap();
        assert_eq!(out.hours, [HourBucket { hour: 21, weight: 32 }, HourBucket { hour: 20, weight: 16 }]);
        assert_eq!(out.sample_count, 48);
    }
}
