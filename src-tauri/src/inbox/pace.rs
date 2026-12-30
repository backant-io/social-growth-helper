use crate::analytics::pacing::{record_units, units_since, UnitKind, DAILY_UNIT_CAP, DOM_UNITS, HOURLY_UNIT_CAP};
use crate::error::AppResult;
use crate::storage::repo::{get_setting, set_setting};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};

const LOG_KEY: &str = "inbox_read_log";
const DONE_KEY: &str = "inbox_checked_at";
const HOUR: i64 = 3_600;
const DAY: i64 = 24 * HOUR;
const USER_GAP_SECS: i64 = 60;
const BACKGROUND_GAP_SECS: i64 = 2 * HOUR;
const FIRST_RETRY_SECS: i64 = 30 * 60;
const RETRIES_PER_DAY: i64 = 2;
const BACKGROUND_READS_PER_DAY: i64 = DAY / BACKGROUND_GAP_SECS + RETRIES_PER_DAY;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reader {
    User,
    Background,
}

fn read_log(conn: &Connection) -> AppResult<Vec<(i64, Reader)>> {
    Ok(get_setting(conn, LOG_KEY)?.and_then(|log| serde_json::from_str(&log).ok()).unwrap_or_default())
}

fn opened_since(conn: &Connection, since: i64, readers: &[Reader]) -> AppResult<i64> {
    Ok(read_log(conn)?.iter().filter(|(at, reader)| *at >= since && readers.contains(reader)).count() as i64)
}

pub fn has_room_this_hour(conn: &Connection, profile_id: &str, now: i64, units: i64) -> AppResult<bool> {
    let clicks = opened_since(conn, now - HOUR, &[Reader::User])?;
    Ok(units_since(conn, profile_id, now - HOUR)? - clicks + units <= HOURLY_UNIT_CAP)
}

pub fn has_room_today(conn: &Connection, profile_id: &str, now: i64, units: i64) -> AppResult<bool> {
    let by_the_inbox = opened_since(conn, now - DAY, &[Reader::User, Reader::Background])?;
    Ok(units_since(conn, profile_id, now - DAY)? - by_the_inbox + units <= DAILY_UNIT_CAP - BACKGROUND_READS_PER_DAY)
}

pub fn is_due(conn: &Connection, profile_id: &str, now: i64, reader: Reader) -> AppResult<bool> {
    let is_within = |at: i64, secs: i64| (now - at).abs() < secs;
    let done_at = get_setting(conn, DONE_KEY)?.and_then(|at| at.parse::<i64>().ok());
    let is_known_for = |secs| done_at.is_some_and(|at| is_within(at, secs));
    if reader == Reader::User {
        return Ok(!is_known_for(USER_GAP_SECS));
    }
    let opened: Vec<i64> = read_log(conn)?.into_iter().filter(|(at, by)| *by == reader && is_within(*at, DAY)).map(|(at, _)| at).collect();
    let failures = opened.iter().filter(|at| done_at.is_none_or(|done| **at > done)).count();
    let retry_after = (FIRST_RETRY_SECS << failures.saturating_sub(1)).min(BACKGROUND_GAP_SECS);
    let must_wait = is_known_for(BACKGROUND_GAP_SECS) || opened.last().is_some_and(|at| is_within(*at, retry_after));
    Ok(!must_wait && (opened.len() as i64) < BACKGROUND_READS_PER_DAY && has_room_this_hour(conn, profile_id, now, DOM_UNITS)?)
}

pub fn record_read(conn: &Connection, profile_id: &str, now: i64, reader: Reader) -> AppResult<()> {
    let mut log = read_log(conn)?;
    log.retain(|(at, _)| now - at <= DAY);
    log.push((now, reader));
    set_setting(conn, LOG_KEY, &serde_json::json!(log).to_string())?;
    record_units(conn, profile_id, now, DOM_UNITS, UnitKind::Dom)
}

pub fn record_done(conn: &Connection, now: i64) -> AppResult<()> {
    set_setting(conn, DONE_KEY, &now.to_string())
}
