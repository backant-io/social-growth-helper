use super::pacing::{self, TRACKED_PERIODS};
use crate::error::AppResult;
use crate::storage::repo;
use rusqlite::Connection;

const RETRY_KEY: &str = "analytics_period_capture_fix_retry";

fn retryable(error: &str) -> bool {
    error.starts_with("page_open:") || error.starts_with("range_click:")
}

pub fn arm_once(conn: &Connection, now: i64) -> AppResult<()> {
    if repo::get_setting(conn, RETRY_KEY)?.as_deref() == Some("1") {
        return Ok(());
    }
    for days in TRACKED_PERIODS {
        let Some(error) = pacing::period_last_error(conn, days) else { continue };
        if !retryable(&error) {
            continue;
        }
        if pacing::period_next_due_at(conn, days) > now {
            let key = format!("analytics_period_{days}d_next_due_at");
            repo::set_setting(conn, &key, &now.to_string())?;
        }
    }
    repo::set_setting(conn, RETRY_KEY, "1")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analytics::worker::{self, Plan, Task};
    use crate::storage::{open, repo};
    use tempfile::tempdir;

    fn db() -> (tempfile::TempDir, Connection, String) {
        let dir = tempdir().unwrap();
        let (conn, _) = open(&dir.path().join("a.db"), &dir.path().join("b")).unwrap();
        let pid = repo::ensure_default_profile(&conn, "/tmp/p").unwrap();
        (dir, conn, pid)
    }

    const NOW: i64 = 1_800_000_000;

    fn stale_mac_state(conn: &Connection, pid: &str) {
        repo::set_setting(conn, "analytics_period_30d_fails", "14").unwrap();
        repo::set_setting(conn, "analytics_period_7d_fails", "14").unwrap();
        repo::set_setting(conn, "analytics_period_30d_last_error", "page_open: timed out: CDP Page.navigate").unwrap();
        repo::set_setting(conn, "analytics_period_7d_last_error", "page_open: timed out: CDP Page.navigate").unwrap();
        repo::set_setting(conn, "analytics_period_30d_next_due_at", &(NOW + 86_400).to_string()).unwrap();
        repo::set_setting(conn, "analytics_period_7d_next_due_at", &(NOW + 86_400).to_string()).unwrap();
        for (id, days, label) in [("p7", 7, "7D"), ("p30", 30, "4W")] {
            conn.execute(
                "INSERT INTO analytics_period_snapshots
                 (id, profile_id, period_days, period_label, captured_at, impressions, engagements, engagement_rate, profile_visits, followers_total, follower_delta, likes, source)
                 VALUES (?1, ?2, ?3, ?4, '2026-11-28T17:12:12Z', 49600, 524, 1.0, 184, 1, 0, 1, 'dom_fallback')",
                rusqlite::params![id, pid, days, label],
            )
            .unwrap();
        }
    }

    #[test]
    fn launch_retries_a_page_open_timeout_before_the_day_long_backoff() {
        let (_d, conn, pid) = db();
        stale_mac_state(&conn, &pid);
        assert_eq!(worker::plan(&conn, &pid, NOW).unwrap(), Plan::Idle);
        arm_once(&conn, NOW).unwrap();
        assert_eq!(pacing::period_next_due_at(&conn, 30), NOW);
        assert_eq!(pacing::period_next_due_at(&conn, 7), NOW);
        assert_eq!(
            worker::plan(&conn, &pid, NOW).unwrap(),
            Plan::Work(Task::AccountPeriod(30))
        );
    }

    #[test]
    fn a_later_launch_keeps_the_backoff_from_a_new_failure() {
        let (_d, conn, pid) = db();
        stale_mac_state(&conn, &pid);
        arm_once(&conn, NOW).unwrap();
        repo::set_setting(&conn, "analytics_period_30d_next_due_at", &(NOW + 86_400).to_string()).unwrap();
        arm_once(&conn, NOW + 60).unwrap();
        assert_eq!(pacing::period_next_due_at(&conn, 30), NOW + 86_400);
    }

    #[test]
    fn premium_upsell_cooldown_is_not_pulled_forward() {
        let (_d, conn, _pid) = db();
        repo::set_setting(&conn, "analytics_period_30d_last_error", "dom_read: premium_upsell").unwrap();
        repo::set_setting(&conn, "analytics_period_30d_next_due_at", &(NOW + 86_400).to_string()).unwrap();
        arm_once(&conn, NOW).unwrap();
        assert_eq!(pacing::period_next_due_at(&conn, 30), NOW + 86_400);
    }
}
