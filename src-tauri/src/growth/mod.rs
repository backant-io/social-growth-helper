//! Creator > Growth hacking: First hour (answer replies under our fresh posts), Profiles (accounts in our niches
//! to follow and learn from), Library (keyword/@handle search, exclude chips, save, picked-for-you), and What worked.
//! Viral posts lives in `formats`. Every public action stays one human click; reads are paced and use the
//! invisible publish browser.

pub mod commands;
mod depth;
pub mod first_hour;
pub mod follow_up;
pub mod library;
pub mod library_agent;
pub mod library_picks;
pub mod library_read;
pub mod library_recover;
pub mod profiles;
#[cfg(test)]
mod suggestion_tests;
pub mod topics;
pub mod what_worked;
pub mod worker;

use crate::error::{AppError, AppResult};
use crate::storage::repo::{get_setting, set_setting};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};

const SETTINGS_KEY: &str = "growth_settings";

/// Limits for Growth hacking. Defaults follow the locked design (section 7): Follow off, 10 follows a day with a
/// 90 s gap, 25 watched profiles, background profile lookups on, First hour notifications off.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GrowthSettings {
    pub follow_enabled: bool,
    pub follow_daily_cap: u32,
    pub follow_gap_secs: u32,
    pub watchlist_cap: u32,
    pub background_lookups: bool,
    pub first_hour_notifications: bool,
}

impl Default for GrowthSettings {
    fn default() -> Self {
        Self { follow_enabled: false, follow_daily_cap: 10, follow_gap_secs: 90, watchlist_cap: 25, background_lookups: true, first_hour_notifications: false }
    }
}

pub const MAX_FOLLOWS_PER_DAY: u32 = 40;
pub const MAX_WATCHLIST: u32 = 50;

impl GrowthSettings {
    pub fn validate(&self) -> AppResult<()> {
        if !(1..=MAX_FOLLOWS_PER_DAY).contains(&self.follow_daily_cap) {
            return Err(AppError::Validation(format!("follows per day must be between 1 and {MAX_FOLLOWS_PER_DAY}")));
        }
        if !(30..=3600).contains(&self.follow_gap_secs) {
            return Err(AppError::Validation("the gap between follows must be between 30 seconds and an hour".into()));
        }
        if !(5..=MAX_WATCHLIST).contains(&self.watchlist_cap) {
            return Err(AppError::Validation(format!("the watchlist size must be between 5 and {MAX_WATCHLIST}")));
        }
        Ok(())
    }
}

pub fn get_settings(conn: &Connection) -> GrowthSettings {
    get_setting(conn, SETTINGS_KEY)
        .ok()
        .flatten()
        .and_then(|v| serde_json::from_str::<GrowthSettings>(&v).ok())
        .filter(|s| s.validate().is_ok())
        .unwrap_or_default()
}

pub fn save_settings(conn: &Connection, s: &GrowthSettings) -> AppResult<GrowthSettings> {
    s.validate()?;
    set_setting(conn, SETTINGS_KEY, &serde_json::to_string(s).map_err(|e| AppError::Other(e.to_string()))?)?;
    Ok(get_settings(conn))
}

pub(crate) fn now_unix() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_the_locked_design_and_bad_values_are_refused() {
        let (conn, _) = crate::drafts::repo::testutil::db();
        let s = get_settings(&conn);
        assert!(!s.follow_enabled, "Follow is off by default");
        assert_eq!((s.follow_daily_cap, s.follow_gap_secs, s.watchlist_cap), (10, 90, 25));
        assert!(s.background_lookups && !s.first_hour_notifications);
        assert!(save_settings(&conn, &GrowthSettings { follow_daily_cap: 41, ..s.clone() }).is_err(), "pacing cap is the ceiling");
        assert!(save_settings(&conn, &GrowthSettings { watchlist_cap: 51, ..s.clone() }).is_err());
        let on = save_settings(&conn, &GrowthSettings { follow_enabled: true, ..s }).unwrap();
        assert!(on.follow_enabled && get_settings(&conn).follow_enabled);
    }
}
