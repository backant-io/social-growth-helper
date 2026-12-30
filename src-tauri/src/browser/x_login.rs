//! Detect whether the managed `x-default` profile has an X login system Chrome can use.
//!
//! Profiles live under the app data directory (`browser-profiles/x-default`, etc.) and are launched
//! with the system Google Chrome binary (not Chrome for Testing). Cookie encryption therefore matches
//! Google Chrome's Safe Storage key on this machine.

use super::service::BrowserService;
use crate::error::{AppError, AppResult};
use serde_json::Value;
use std::path::{Path, PathBuf};

/// Calm status when Scout / View on X needs the user to sign in once in the managed window.
pub const NEED_X_LOGIN: &str = "Sign in to X in the X window, then try again.";

/// X's login flow; open this when the managed profile has no usable session.
pub const X_LOGIN_URL: &str = "https://x.com/i/flow/login";

pub async fn open_login_page(browser: &BrowserService) -> AppResult<()> {
    browser.navigate(X_LOGIN_URL).await.map_err(|e| {
        log::warn!("the login page of X did not open: {e}");
        AppError::Validation("The login page of X did not open. Open the X window again.".into())
    })?;
    browser.bring_to_front().await?;
    Ok(())
}

/// Cookie database the system Chrome binary can decrypt for this profile on this OS.
///
/// Prefers `Default/Network/Cookies` when present, otherwise `Default/Cookies`.
pub fn usable_cookie_db(profile: &Path) -> Option<PathBuf> {
    let network = profile.join("Default").join("Network").join("Cookies");
    if network.is_file() {
        return Some(network);
    }
    let legacy = profile.join("Default").join("Cookies");
    legacy.is_file().then_some(legacy)
}

fn host_is_x(host: &str) -> bool {
    let h = host.trim_start_matches('.');
    h == "x.com" || h.ends_with(".x.com") || h == "twitter.com" || h.ends_with(".twitter.com")
}

/// Whether live CDP cookies include a non-empty `auth_token` for X.
pub fn cookies_have_x_auth_token(cookies: &[Value]) -> bool {
    cookies.iter().any(|c| {
        c.get("name").and_then(Value::as_str) == Some("auth_token")
            && c.get("value").and_then(Value::as_str).is_some_and(|v| !v.is_empty())
            && c.get("domain").and_then(Value::as_str).is_some_and(host_is_x)
    })
}

/// Whether the cookies SQLite file lists an `auth_token` row for X (value may be encrypted).
pub fn cookie_db_has_x_auth_token(db_path: &Path) -> bool {
    // Chrome may hold a write lock; copy aside before opening.
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!("sgh-x-cookies-{}-{stamp}", std::process::id()));
    if std::fs::create_dir_all(&dir).is_err() {
        return false;
    }
    let copy = dir.join("Cookies");
    let ok = (|| {
        std::fs::copy(db_path, &copy).ok()?;
        let journal = db_path.with_file_name("Cookies-journal");
        if journal.is_file() {
            let _ = std::fs::copy(&journal, dir.join("Cookies-journal"));
        }
        let conn = rusqlite::Connection::open(&copy).ok()?;
        let has_table: bool = conn
            .query_row(
                "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'cookies' LIMIT 1",
                [],
                |_| Ok(true),
            )
            .unwrap_or(false);
        if !has_table {
            return Some(false);
        }
        Some(
            conn.query_row(
                "SELECT 1 FROM cookies WHERE name = 'auth_token' AND (
                    host_key = 'x.com' OR host_key = '.x.com' OR host_key LIKE '%.x.com'
                    OR host_key = 'twitter.com' OR host_key = '.twitter.com' OR host_key LIKE '%.twitter.com'
                ) LIMIT 1",
                [],
                |_| Ok(true),
            )
            .unwrap_or(false),
        )
    })()
    .unwrap_or(false);
    let _ = std::fs::remove_dir_all(&dir);
    ok
}

/// File-based check: managed profile has a cookie DB that contains X `auth_token`.
pub fn profile_has_usable_x_login(profile: &Path) -> bool {
    usable_cookie_db(profile).is_some_and(|p| cookie_db_has_x_auth_token(&p))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use tempfile::tempdir;

    fn write_cookie_db(path: &Path, rows: &[(&str, &str)]) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        let conn = rusqlite::Connection::open(path).unwrap();
        conn.execute_batch(
            "CREATE TABLE cookies (
                host_key TEXT NOT NULL,
                name TEXT NOT NULL,
                value TEXT NOT NULL,
                encrypted_value BLOB NOT NULL
            );",
        )
        .unwrap();
        for (host, name) in rows {
            conn.execute(
                "INSERT INTO cookies (host_key, name, value, encrypted_value) VALUES (?1, ?2, '', X'01')",
                [*host, *name],
            )
            .unwrap();
        }
    }

    #[tokio::test]
    async fn a_login_page_that_does_not_open_gives_plain_words() {
        let closed = BrowserService::new(Box::new(crate::browser::mock::MockDriver::new()));
        let error = open_login_page(&closed).await.unwrap_err().to_string();
        assert_eq!(error, "The login page of X did not open. Open the X window again.");
    }

    #[test]
    fn network_cookies_with_auth_token_count_as_usable() {
        let dir = tempdir().unwrap();
        let profile = dir.path().join("x-default");
        let db = profile.join("Default").join("Network").join("Cookies");
        write_cookie_db(&db, &[(".x.com", "auth_token"), (".x.com", "ct0")]);
        assert!(usable_cookie_db(&profile).as_deref() == Some(db.as_path()));
        assert!(profile_has_usable_x_login(&profile));
    }

    #[test]
    fn empty_or_missing_cookie_db_is_not_usable() {
        let dir = tempdir().unwrap();
        let profile = dir.path().join("x-default");
        assert!(!profile_has_usable_x_login(&profile));

        let db = profile.join("Default").join("Network").join("Cookies");
        write_cookie_db(&db, &[(".x.com", "guest_id")]);
        assert!(!profile_has_usable_x_login(&profile));
    }

    #[test]
    fn legacy_default_cookies_alone_are_usable_with_system_chrome() {
        let dir = tempdir().unwrap();
        let profile = dir.path().join("x-default");
        let legacy = profile.join("Default").join("Cookies");
        write_cookie_db(&legacy, &[(".x.com", "auth_token")]);

        assert_eq!(usable_cookie_db(&profile).as_deref(), Some(legacy.as_path()));
        assert!(profile_has_usable_x_login(&profile));
    }

    #[test]
    fn network_cookies_win_over_legacy_default_cookies() {
        let dir = tempdir().unwrap();
        let profile = dir.path().join("x-default");
        write_cookie_db(profile.join("Default").join("Cookies").as_path(), &[(".x.com", "auth_token")]);
        let network = profile.join("Default").join("Network").join("Cookies");
        write_cookie_db(&network, &[(".x.com", "guest_id")]);
        assert_eq!(usable_cookie_db(&profile).as_deref(), Some(network.as_path()));
        assert!(!profile_has_usable_x_login(&profile), "Network/Cookies without auth_token is not a login");
    }

    #[test]
    fn live_cdp_cookies_need_a_non_empty_auth_token_on_x() {
        assert!(!cookies_have_x_auth_token(&[]));
        assert!(!cookies_have_x_auth_token(&[json!({ "name": "auth_token", "value": "", "domain": ".x.com" })]));
        assert!(!cookies_have_x_auth_token(&[json!({ "name": "auth_token", "value": "abc", "domain": ".evil.com" })]));
        assert!(cookies_have_x_auth_token(&[json!({ "name": "auth_token", "value": "abc", "domain": ".x.com" })]));
        assert!(cookies_have_x_auth_token(&[json!({ "name": "auth_token", "value": "abc", "domain": "twitter.com" })]));
    }
}
