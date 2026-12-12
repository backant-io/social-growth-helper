//! Best time to tweet: suggest local hours from our own analytics.
//!
//! Suggest only — never schedules or posts. X's ranker has no time-of-day term;
//! hours come from when *our* audience replies or visits the profile.

use crate::analytics::schedule::parse_rfc3339_unix;
use crate::error::AppResult;
use rusqlite::{params, Connection};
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
    /// Weighted engagement attributed to this hour.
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

#[derive(Debug, Clone, Copy)]
pub struct EngagementSample {
    pub unix: i64,
    pub weight: i64,
}

/// Convert a UTC unix instant to local hour using the same convention as
/// `Date.getTimezoneOffset()` (minutes to add to local to get UTC).
pub fn local_hour(unix: i64, tz_offset_minutes: i32) -> u8 {
    let local = unix - (tz_offset_minutes as i64) * 60;
    let rem = local.rem_euclid(86_400);
    (rem / 3600) as u8
}

/// Pure bucketing: requires ≥ 2 weeks span and enough samples; otherwise insufficient.
pub fn suggest_from_samples(samples: &[EngagementSample], tz_offset_minutes: i32) -> BestTimeSuggestion {
    let usable: Vec<&EngagementSample> = samples.iter().filter(|s| s.weight > 0).collect();
    let sample_count: i64 = usable.iter().map(|s| s.weight).sum();
    if usable.is_empty() {
        return insufficient(0, 0.0);
    }
    let min_unix = usable.iter().map(|s| s.unix).min().unwrap();
    let max_unix = usable.iter().map(|s| s.unix).max().unwrap();
    let span = (max_unix - min_unix).max(0);
    let span_days = span as f64 / 86_400.0;

    if sample_count < MIN_SAMPLES || span < MIN_SPAN_SECS {
        return insufficient(sample_count, span_days);
    }

    let mut buckets = [0_i64; 24];
    for s in &usable {
        let h = local_hour(s.unix, tz_offset_minutes) as usize;
        buckets[h] += s.weight;
    }

    let mut ranked: Vec<HourBucket> = buckets
        .iter()
        .enumerate()
        .filter(|(_, w)| **w > 0)
        .map(|(h, w)| HourBucket { hour: h as u8, weight: *w })
        .collect();
    ranked.sort_by(|a, b| b.weight.cmp(&a.weight).then(a.hour.cmp(&b.hour)));
    ranked.truncate(TOP_HOURS);

    BestTimeSuggestion {
        status: BestTimeStatus::Ready,
        message: format_ready_message(&ranked),
        hours: ranked,
        sample_count,
        span_days,
    }
}

fn insufficient(sample_count: i64, span_days: f64) -> BestTimeSuggestion {
    BestTimeSuggestion {
        status: BestTimeStatus::Insufficient,
        hours: Vec::new(),
        sample_count,
        span_days,
        message: "Need about 2 weeks of replies or profile visits before we can suggest hours.".into(),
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
    format!("Your audience tends to engage around {when}. Suggestion only — nothing auto-schedules.")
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

/// Load reply + profile-visit engagement samples for a profile.
///
/// - Inbound replies: `first_hour_replies.first_seen_at` (one sample each).
/// - When no inbound replies yet: positive `replies` deltas between consecutive post snapshots.
/// - Profile visits: positive `profile_visits` deltas between consecutive snapshots (post or account).
pub fn load_samples(conn: &Connection, profile_id: &str) -> AppResult<Vec<EngagementSample>> {
    let mut out = Vec::new();
    out.extend(load_reply_events(conn, profile_id)?);
    if out.is_empty() {
        out.extend(load_metric_deltas(conn, profile_id, "replies", "post")?);
    }
    out.extend(load_metric_deltas(conn, profile_id, "profile_visits", "post")?);
    out.extend(load_metric_deltas(conn, profile_id, "profile_visits", "account")?);
    Ok(out)
}

fn load_reply_events(conn: &Connection, profile_id: &str) -> AppResult<Vec<EngagementSample>> {
    let mut stmt = conn.prepare(
        "SELECT first_seen_at FROM first_hour_replies WHERE profile_id = ?1 AND first_seen_at IS NOT NULL",
    )?;
    let rows = stmt.query_map(params![profile_id], |r| r.get::<_, String>(0))?;
    let mut out = Vec::new();
    for row in rows {
        let ts = row?;
        if let Some(unix) = parse_rfc3339_unix(&ts) {
            out.push(EngagementSample { unix, weight: 1 });
        }
    }
    Ok(out)
}

fn load_metric_deltas(
    conn: &Connection,
    profile_id: &str,
    column: &str,
    scope: &str,
) -> AppResult<Vec<EngagementSample>> {
    // column is a fixed allowlist only — never user input.
    let sql = match (scope, column) {
        ("post", "replies") => {
            "SELECT platform_post_id, captured_at, replies FROM analytics_snapshots \
             WHERE profile_id = ?1 AND scope = 'post' AND platform_post_id IS NOT NULL \
             AND replies IS NOT NULL ORDER BY platform_post_id, captured_at, id"
        }
        ("post", "profile_visits") => {
            "SELECT platform_post_id, captured_at, profile_visits FROM analytics_snapshots \
             WHERE profile_id = ?1 AND scope = 'post' AND platform_post_id IS NOT NULL \
             AND profile_visits IS NOT NULL ORDER BY platform_post_id, captured_at, id"
        }
        ("account", "profile_visits") => {
            "SELECT 'account', captured_at, profile_visits FROM analytics_snapshots \
             WHERE profile_id = ?1 AND scope = 'account' AND profile_visits IS NOT NULL \
             ORDER BY captured_at, id"
        }
        _ => return Ok(Vec::new()),
    };
    let mut stmt = conn.prepare(sql)?;
    let rows = stmt.query_map(params![profile_id], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?))
    })?;

    let mut out = Vec::new();
    let mut prev_key: Option<String> = None;
    let mut prev_val: Option<i64> = None;
    for row in rows {
        let (key, captured_at, value) = row?;
        if prev_key.as_deref() == Some(key.as_str()) {
            if let Some(prev) = prev_val {
                let delta = value - prev;
                if delta > 0 {
                    if let Some(unix) = parse_rfc3339_unix(&captured_at) {
                        out.push(EngagementSample { unix, weight: delta });
                    }
                }
            }
        }
        prev_key = Some(key);
        prev_val = Some(value);
    }
    Ok(out)
}

pub fn suggest(conn: &Connection, profile_id: &str, tz_offset_minutes: i32) -> AppResult<BestTimeSuggestion> {
    let samples = load_samples(conn, profile_id)?;
    Ok(suggest_from_samples(&samples, tz_offset_minutes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::formats::repo::testing::db;
    use crate::util::new_id;

    fn s(unix: i64, weight: i64) -> EngagementSample {
        EngagementSample { unix, weight }
    }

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

    #[test]
    fn insufficient_when_empty_or_short_span() {
        let empty = suggest_from_samples(&[], 0);
        assert_eq!(empty.status, BestTimeStatus::Insufficient);
        assert!(empty.hours.is_empty());
        assert!(empty.message.contains("2 weeks"));

        // 10 samples but only 3 days apart
        let day = 86_400;
        let samples: Vec<_> = (0..10).map(|i| s(1_700_000_000 + i * day / 4, 1)).collect();
        let short = suggest_from_samples(&samples, 0);
        assert_eq!(short.status, BestTimeStatus::Insufficient);
        assert!(short.hours.is_empty());
        assert!(short.sample_count >= MIN_SAMPLES);
        assert!(short.span_days < 14.0);
    }

    #[test]
    fn insufficient_when_too_few_samples_even_over_two_weeks() {
        let samples = vec![
            s(1_700_000_000, 1),
            s(1_700_000_000 + 15 * 86_400, 1),
            s(1_700_000_000 + 16 * 86_400, 1),
        ];
        let out = suggest_from_samples(&samples, 0);
        assert_eq!(out.status, BestTimeStatus::Insufficient);
        assert!(out.hours.is_empty());
        assert_eq!(out.sample_count, 3);
    }

    #[test]
    fn buckets_peak_local_hours_when_enough_history() {
        let start = parse_rfc3339_unix("2026-01-01T09:00:00Z").unwrap();
        let mut samples = Vec::new();
        // 16 days of 09:00 UTC engagement (weight 2) plus lighter noon samples
        for day in 0..16 {
            samples.push(s(start + day * 86_400, 2));
            samples.push(s(start + day * 86_400 + 3 * 3600, 1)); // 12:00 UTC
        }
        // Berlin winter UTC+1 → offset -60 → 09:00Z = 10 am local
        let out = suggest_from_samples(&samples, -60);
        assert_eq!(out.status, BestTimeStatus::Ready);
        assert!(!out.hours.is_empty());
        assert_eq!(out.hours[0].hour, 10);
        assert!(out.hours[0].weight > out.hours.get(1).map(|h| h.weight).unwrap_or(0));
        assert!(out.message.contains("engage"));
        assert!(out.message.contains("Suggestion only"));
        assert!(!out.message.to_lowercase().contains("autopilot"));
    }

    #[test]
    fn never_invents_generic_nine_am_without_data() {
        let out = suggest_from_samples(&[], -60);
        assert!(out.hours.iter().all(|h| h.hour != 9) || out.hours.is_empty());
        assert_eq!(out.hours.len(), 0);
    }

    fn insert_reply(conn: &Connection, pid: &str, seen_at: &str) {
        let wid = new_id();
        let oid = new_id();
        conn.execute(
            "INSERT INTO own_watched_posts (id, profile_id, platform_post_id, handle, text, published_at, source, created_at)
             VALUES (?1, ?2, ?3, 'me', 'hi', ?4, 'manual', ?4)",
            params![wid, pid, new_id(), seen_at],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO observed_posts (id, profile_id, platform_post_id, author_handle, text, feed_source, first_seen_at, metrics_at_capture_json)
             VALUES (?1, ?2, ?3, 'alice', 'nice', 'own_thread', ?4, '{}')",
            params![oid, pid, new_id(), seen_at],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO first_hour_replies (id, profile_id, watched_post_id, observed_post_id, first_seen_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![new_id(), pid, wid, oid, seen_at],
        )
        .unwrap();
    }

    fn insert_post_snap(conn: &Connection, pid: &str, post: &str, at: &str, replies: i64, visits: Option<i64>) {
        conn.execute(
            "INSERT INTO analytics_snapshots
             (id, profile_id, scope, platform_post_id, captured_at, replies, profile_visits)
             VALUES (?1, ?2, 'post', ?3, ?4, ?5, ?6)",
            params![new_id(), pid, post, at, replies, visits],
        )
        .unwrap();
    }

    #[test]
    fn loads_reply_events_and_visit_deltas_from_db() {
        let (conn, pid, _d) = db();
        // 16 reply events spanning > 2 weeks around 15:00Z
        for day in 0..16 {
            let at = format!("2026-02-{:02}T15:00:00Z", day + 1);
            insert_reply(&conn, &pid, &at);
        }
        insert_post_snap(&conn, &pid, "111", "2026-02-01T10:00:00Z", 1, Some(10));
        insert_post_snap(&conn, &pid, "111", "2026-02-10T18:00:00Z", 1, Some(25)); // +15 visits at 18:00

        let samples = load_samples(&conn, &pid).unwrap();
        assert!(samples.len() >= 16);
        let out = suggest_from_samples(&samples, 0);
        assert_eq!(out.status, BestTimeStatus::Ready);
        assert_eq!(out.hours[0].hour, 15);
    }

    #[test]
    fn reply_deltas_used_when_no_first_hour_replies() {
        let (conn, pid, _d) = db();
        for day in 0..16 {
            let a = format!("2026-03-{:02}T08:00:00Z", day + 1);
            let b = format!("2026-03-{:02}T08:30:00Z", day + 1);
            let post = format!("p{day}");
            insert_post_snap(&conn, &pid, &post, &a, 0, None);
            insert_post_snap(&conn, &pid, &post, &b, 2, None); // +2 replies → weight 2 each day
        }
        let samples = load_samples(&conn, &pid).unwrap();
        let total: i64 = samples.iter().map(|s| s.weight).sum();
        assert!(total >= MIN_SAMPLES);
        let out = suggest_from_samples(&samples, 0);
        assert_eq!(out.status, BestTimeStatus::Ready);
        assert_eq!(out.hours[0].hour, 8);
    }

    #[test]
    fn suggest_command_path_stays_insufficient_on_fresh_db() {
        let (conn, pid, _d) = db();
        let out = suggest(&conn, &pid, 0).unwrap();
        assert_eq!(out.status, BestTimeStatus::Insufficient);
        assert!(out.hours.is_empty());
    }
}
