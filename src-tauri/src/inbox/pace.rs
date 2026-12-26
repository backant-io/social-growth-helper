use crate::analytics::pacing::{can_spend_unreserved, record_units, UnitKind, DOM_UNITS};
use crate::error::AppResult;
use crate::storage::repo::{get_setting, set_setting};
use rusqlite::Connection;

const LOG_KEY: &str = "inbox_read_log";
const DONE_KEY: &str = "inbox_checked_at";
const HOUR: i64 = 3_600;
const DAY: i64 = 86_400;
const USER_GAP_SECS: i64 = 60;
const BACKGROUND_GAP_SECS: i64 = 45 * 60;
const READS_PER_HOUR: usize = 4;
const BACKGROUND_READS_PER_DAY: usize = 12;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reader {
    User,
    Background,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Turn {
    Read,
    StillFresh,
    OutOfBudget,
}

fn read_log(conn: &Connection) -> AppResult<Vec<i64>> {
    Ok(get_setting(conn, LOG_KEY)?.map(|log| log.split(',').filter_map(|at| at.parse().ok()).collect()).unwrap_or_default())
}

pub fn turn(conn: &Connection, profile_id: &str, now: i64, reader: Reader) -> AppResult<Turn> {
    let is_within = |at: i64, secs: i64| (now - at).abs() < secs;
    let log = read_log(conn)?;
    let reads_in = |secs| log.iter().filter(|at| is_within(**at, secs)).count();
    let done_at = get_setting(conn, DONE_KEY)?.and_then(|at| at.parse::<i64>().ok());
    let is_known_for = |secs| done_at.is_some_and(|at| is_within(at, secs));
    let may_spend = can_spend_unreserved(conn, profile_id, now, DOM_UNITS)?;
    Ok(match reader {
        Reader::User if is_known_for(USER_GAP_SECS) => Turn::StillFresh,
        Reader::User if may_spend && reads_in(HOUR) < READS_PER_HOUR => Turn::Read,
        Reader::User if is_known_for(HOUR) => Turn::StillFresh,
        Reader::Background if reads_in(BACKGROUND_GAP_SECS) > 0 => Turn::StillFresh,
        Reader::Background if may_spend && reads_in(DAY) < BACKGROUND_READS_PER_DAY => Turn::Read,
        Reader::User | Reader::Background => Turn::OutOfBudget,
    })
}

pub fn record_read(conn: &Connection, profile_id: &str, now: i64) -> AppResult<()> {
    let mut log: Vec<i64> = read_log(conn)?.into_iter().filter(|at| now - at < DAY).collect();
    log.push(now);
    set_setting(conn, LOG_KEY, &log.iter().map(i64::to_string).collect::<Vec<_>>().join(","))?;
    record_units(conn, profile_id, now, DOM_UNITS, UnitKind::Dom)
}

pub fn record_done(conn: &Connection, now: i64) -> AppResult<()> {
    set_setting(conn, DONE_KEY, &now.to_string())
}
