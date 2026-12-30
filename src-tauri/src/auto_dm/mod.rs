//! Suggests short DM drafts into a review list. Edit and discard stay local.
//! Nothing talks to X until the user confirms Send, which must pass
//! [`crate::publish::gate::approve_dm`]. Off by default; daily cap; consent copy.

pub mod answer;
pub mod commands;
pub mod drafts;
pub mod send;

use crate::error::{AppError, AppResult};
use crate::storage::repo::{get_setting, set_setting};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};

const SETTINGS_KEY: &str = "auto_dm_settings";

/// Auto DM limits. Defaults: off, 5 confirmed sends a day.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AutoDmSettings {
    pub enabled: bool,
    pub daily_cap: u32,
}

impl Default for AutoDmSettings {
    fn default() -> Self {
        Self { enabled: false, daily_cap: 5 }
    }
}

pub const MAX_DAILY_CAP: u32 = 20;
pub const MIN_DAILY_CAP: u32 = 1;

impl AutoDmSettings {
    pub fn validate(&self) -> AppResult<()> {
        if !(MIN_DAILY_CAP..=MAX_DAILY_CAP).contains(&self.daily_cap) {
            return Err(AppError::Validation(format!(
                "the messages per day must be between {MIN_DAILY_CAP} and {MAX_DAILY_CAP}"
            )));
        }
        Ok(())
    }
}

pub fn get_settings(conn: &Connection) -> AutoDmSettings {
    get_setting(conn, SETTINGS_KEY)
        .ok()
        .flatten()
        .and_then(|v| serde_json::from_str::<AutoDmSettings>(&v).ok())
        .filter(|s| s.validate().is_ok())
        .unwrap_or_default()
}

pub fn save_settings(conn: &Connection, s: &AutoDmSettings) -> AppResult<AutoDmSettings> {
    s.validate()?;
    set_setting(conn, SETTINGS_KEY, &serde_json::to_string(s).map_err(|e| AppError::Other(e.to_string()))?)?;
    Ok(get_settings(conn))
}

/// Quiet one-liner for the queue and settings. Recipient must have asked first.
pub const CONSENT_LINE: &str =
    "Write only to people who wrote to you first, or who answered with a keyword that you gave. A like or a follow is not permission.";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_off_and_bad_caps_are_refused() {
        let (conn, _) = crate::drafts::repo::testutil::db();
        let s = get_settings(&conn);
        assert!(!s.enabled, "Auto DM is off by default");
        assert_eq!(s.daily_cap, 5);
        assert!(save_settings(&conn, &AutoDmSettings { daily_cap: 0, ..s.clone() }).is_err());
        assert!(save_settings(&conn, &AutoDmSettings { daily_cap: 21, ..s.clone() }).is_err());
        let on = save_settings(&conn, &AutoDmSettings { enabled: true, ..s }).unwrap();
        assert!(on.enabled && get_settings(&conn).enabled);
    }
}
