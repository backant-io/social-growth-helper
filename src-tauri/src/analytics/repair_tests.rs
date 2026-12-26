use super::commands::load_period_overview;
use super::dashboard;
use super::starter::starter_widgets;
use crate::storage::{self, repo, MIGRATIONS};
use rusqlite::{params, Connection};
use serde_json::{json, Value};
use tempfile::{tempdir, TempDir};

fn upgraded(seed: impl Fn(&Connection)) -> (TempDir, Connection) {
    let dir = tempdir().unwrap();
    let path = dir.path().join("a.db");
    let backups = dir.path().join("b");
    let before = MIGRATIONS.iter().position(|m| m.name == "analytics_repair").unwrap();
    {
        let mut old = Connection::open(&path).unwrap();
        storage::apply_pragmas(&old).unwrap();
        storage::migrate(&mut old, &MIGRATIONS[..before], None).unwrap();
        old.execute("INSERT INTO profiles (id, platform, handle, browser_profile_dir, created_at) VALUES ('p', 'x', 'demo', '/tmp/p', '2026-01-01T00:00:00Z')", []).unwrap();
        seed(&old);
    }
    let (conn, _) = storage::open(&path, &backups).unwrap();
    (dir, conn)
}

fn post_row(c: &Connection, id: &str, impressions: Option<i64>, raw: &str) {
    c.execute(
        "INSERT INTO analytics_snapshots (id, profile_id, scope, platform_post_id, draft_kind, captured_at, age_hours, impressions, likes, raw_json)
         VALUES (?1, 'p', 'post', ?1, 'reply', '2026-01-02T00:00:00Z', 25.0, ?2, 3, ?3)",
        params![id, impressions, raw],
    )
    .unwrap();
}

fn grid(metrics: Value) -> String {
    json!({ "data": { "result": { "grid_metrics": metrics } }, "extraction_source": "graphql" }).to_string()
}

type Stored = (Option<i64>, Option<i64>, Option<i64>, Option<f64>);

fn stored(c: &Connection, id: &str) -> Stored {
    c.query_row("SELECT impressions, profile_visits, link_clicks, engagement_rate FROM analytics_snapshots WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).unwrap()
}

#[test]
fn old_empty_values_are_filled_from_the_stored_grid_metrics() {
    let full = grid(json!([
        { "metric_type": "Impressions", "metric_value": 1640 },
        { "metric_type": "Engagements", "metric_value": 41 },
        { "metric_type": "ProfileVisits", "metric_value": "23" },
        { "metric_type": "LinkClicks", "metric_value": 6 }
    ]));
    let (_d, c) = upgraded(|old| {
        post_row(old, "empty", None, &full);
        post_row(old, "known", Some(99), &full);
        post_row(old, "partial", None, &grid(json!([{ "metric_type": "Impressions", "metric_value": 200 }, { "metric_type": "LinkClicks" }])));
        post_row(old, "no-grid", None, r#"{"text":"metric_type"}"#);
        post_row(old, "broken", None, "{metric_type");
        old.execute(
            "INSERT INTO analytics_snapshots (id, profile_id, scope, platform_post_id, captured_at, impressions) VALUES ('sweep', 'p', 'post', 'empty', '2026-01-03T00:00:00Z', 1700)",
            [],
        )
        .unwrap();
    });
    assert_eq!(stored(&c, "sweep"), (Some(1700), Some(23), Some(6), None));
    assert_eq!(stored(&c, "empty"), (Some(1640), Some(23), Some(6), Some(2.5)));
    assert_eq!(stored(&c, "known").0, Some(99));
    assert_eq!(stored(&c, "partial"), (Some(200), None, None, None), "X gave only the likes");
    assert_eq!(stored(&c, "no-grid"), (None, None, None, None));
    assert_eq!(stored(&c, "broken"), (None, None, None, None));
}

#[test]
fn a_post_that_went_out_of_tracking_after_failed_reads_comes_back() {
    let (_d, c) = upgraded(|old| {
        for (post, missing, retired) in [("lost", 3, 1), ("finished", 0, 1), ("active", 1, 0)] {
            old.execute(
                "INSERT INTO analytics_sync_state (profile_id, platform_post_id, next_due_at, missing_count, retired) VALUES ('p', ?1, 9000, ?2, ?3)",
                params![post, missing, retired],
            )
            .unwrap();
        }
    });
    let state = |post: &str| super::pacing::load_state(&c, "p", post).unwrap().unwrap();
    assert!(!state("lost").retired);
    assert_eq!((state("lost").missing_count, state("lost").next_due_at), (0, 0));
    assert!(state("finished").retired);
    assert_eq!(state("active").missing_count, 1);
}

#[test]
fn stored_dashboards_get_the_new_labels_and_keep_the_chart() {
    let (_d, c) = upgraded(|old| {
        old.execute("INSERT INTO dashboard_layouts (id, profile_id, name, version, is_active, is_starter, created_at) VALUES ('l', 'p', 'Mine', 1, 1, 0, 't')", []).unwrap();
        for (i, title) in ["Follower Delta", "OGC Published", "Reply Timing × Target Tier", "By Action Bundle & Kind", "OGC Performance by Viral Format", "Best OGC of the week", "My chart"].iter().enumerate() {
            let spec = json!({
                "title": title, "view": "v_analytics_by_action", "chart_type": "bar", "group_by": ["actions_bundle"],
                "metrics": [{ "column": "impressions", "agg": "avg", "alias": "avg_impressions" }],
                "options": { "subtitle": "Replies vs OGC, like+reply vs reply-only, external" }
            });
            old.execute(
                "INSERT INTO dashboard_widgets (id, layout_id, title, spec_json, position_json, created_at) VALUES (?1, 'l', ?2, ?3, ?4, 't')",
                params![format!("w{i}"), title, spec.to_string(), json!({ "x": 0, "y": i, "w": 6, "h": 2 }).to_string()],
            )
            .unwrap();
        }
    });
    let widgets = dashboard::list_widgets(&c, "l").unwrap();
    let titles: Vec<&str> = widgets.iter().map(|w| w.title.as_str()).collect();
    assert_eq!(titles, ["Follower Change", "Posts Published", "Reply Time and Author Size", "Results by Post Type", "Posts by Template", "Best Post of the week", "My chart"]);
    for w in &widgets {
        assert_eq!(w.title, w.spec.title);
        assert_eq!(w.spec.group_by, ["actions_bundle"]);
        let shown = format!("{} {}", w.title, w.spec.options.subtitle.clone().unwrap_or_default());
        for jargon in ["OGC", "Delta", "Bundle", "Tier"] {
            assert!(!shown.contains(jargon), "{shown}");
        }
    }
}

fn account(c: &Connection, captured_at: &str, followers: i64) {
    c.execute(
        "INSERT INTO analytics_snapshots (id, profile_id, scope, captured_at, followers_total, raw_json) VALUES (?1, 'p', 'account', ?1, ?2, '{}')",
        params![captured_at, followers],
    )
    .unwrap();
}

fn period(c: &Connection, days: i64, followers: Option<i64>, delta: Option<i64>, raw: &str) {
    c.execute(
        "INSERT INTO analytics_period_snapshots (id, profile_id, period_days, period_label, captured_at, impressions, followers_total, follower_delta, source, raw_json)
         VALUES (?1, 'p', ?1, 'X', '2026-03-31T10:00:00Z', 5000, ?2, ?3, 'dom_fallback', ?4)",
        params![days, followers, delta, raw],
    )
    .unwrap();
}

#[test]
fn each_stored_starter_chart_gets_the_labels_of_the_current_starter() {
    let old_labels = [
        ("Impressions", "Account impressions for selected period"),
        ("Engagement Rate", "Account engagement rate for selected period"),
        ("Follower Delta", "Net followers gained in selected period"),
        ("Replies Published", "Tracked replies & quotes"),
        ("OGC Published", "Original posts tracked"),
        ("Avg Impressions / Reply", "Average reach per published reply"),
        ("Impressions Trend by Model", "Daily impressions split by model family"),
        ("Claude vs Grok Performance", "Avg impressions, engagement & edit distance"),
        ("Reply Timing × Target Tier", "Avg impressions by reply age and author follower bucket"),
        ("By Action Bundle & Kind", "Replies vs OGC, like+reply vs reply-only, external"),
        ("OGC Performance by Viral Format", "Which OGC templates resonate best"),
        ("Winners & Flops Gallery", "Top 10% and bottom 10% posts with text & context"),
    ];
    let starters = starter_widgets();
    let (_d, c) = upgraded(|old| {
        old.execute("INSERT INTO dashboard_layouts (id, profile_id, name, version, is_active, is_starter, created_at) VALUES ('l', 'p', 'Mine', 1, 1, 1, 't')", []).unwrap();
        for (i, ((title, subtitle), starter)) in old_labels.iter().zip(&starters).enumerate() {
            let mut spec = json!(starter.spec);
            spec["title"] = json!(title);
            spec["options"]["subtitle"] = json!(subtitle);
            match *title {
                "Replies Published" | "Avg Impressions / Reply" => spec["filters"][0]["value"] = json!(["reply", "quote"]),
                "OGC Published" => spec["filters"][0]["value"] = json!("ogc"),
                _ => {}
            }
            old.execute(
                "INSERT INTO dashboard_widgets (id, layout_id, title, spec_json, position_json, created_at) VALUES (?1, 'l', ?2, ?3, ?4, 't')",
                params![format!("w{i}"), title, spec.to_string(), json!({ "x": 0, "y": i, "w": 6, "h": 2 }).to_string()],
            )
            .unwrap();
        }
    });
    let labels = |title: &str, subtitle: &Option<String>| (title.to_string(), subtitle.clone());
    let stored: Vec<_> = dashboard::list_widgets(&c, "l").unwrap().iter().map(|w| labels(&w.title, &w.spec.options.subtitle)).collect();
    let current: Vec<_> = starters.iter().map(|s| labels(s.title, &s.spec.options.subtitle)).collect();
    assert_eq!(stored, current);
}

#[test]
fn the_verified_count_of_old_period_rows_is_removed() {
    let (_d, c) = upgraded(|old| {
        period(old, 7, Some(40), None, r#"{"bodySnippet":"Verified followers\n40"}"#);
        period(old, 30, Some(900), None, r#"{"bodySnippet":"Followers\n900"}"#);
    });
    assert_eq!(load_period_overview(&c, "p", 7).unwrap().unwrap().followers_total, None);
    assert_eq!(load_period_overview(&c, "p", 30).unwrap().unwrap().followers_total, Some(900));
}

#[test]
fn a_count_of_all_followers_stays_when_the_page_also_shows_the_verified_followers() {
    let raw = |followers: &str| json!({ "labeledMetrics": { "followers": followers }, "bodySnippet": "Verified followers\n527\nFollowers\n2,157" }).to_string();
    let (_d, c) = upgraded(|old| {
        period(old, 7, Some(2157), None, &raw("2,157"));
        period(old, 30, Some(527), None, &raw(""));
    });
    assert_eq!(load_period_overview(&c, "p", 7).unwrap().unwrap().followers_total, Some(2157));
    assert_eq!(load_period_overview(&c, "p", 30).unwrap().unwrap().followers_total, None);
}

fn fresh() -> (TempDir, Connection) {
    upgraded(|_| {})
}

#[test]
fn followers_and_their_change_come_from_the_account_history_in_both_windows() {
    let (_d, c) = fresh();
    for (at, n) in [("2026-02-20T09:00:00Z", 1900), ("2026-03-01T11:00:00Z", 2000), ("2026-03-24T08:00:00Z", 2110), ("2026-03-28T08:00:00Z", 2130), ("2026-03-31T09:00:00Z", 2157)] {
        account(&c, at, n);
    }
    period(&c, 7, Some(40), Some(0), "{}");
    let week = load_period_overview(&c, "p", 7).unwrap().unwrap();
    let month = load_period_overview(&c, "p", 30).unwrap().unwrap();
    assert_eq!((week.followers_total, week.follower_delta, week.impressions), (Some(2157), Some(47), Some(5000)));
    assert_eq!((month.followers_total, month.follower_delta, month.impressions), (Some(2157), Some(157), None));
    assert_eq!(week.followers_since.as_deref(), Some("2026-03-24T08:00:00Z"));
}

#[test]
fn a_short_history_gives_the_change_since_the_first_reading() {
    let (_d, c) = fresh();
    account(&c, "2026-03-29T09:00:00Z", 500);
    assert_eq!(load_period_overview(&c, "p", 7).unwrap().unwrap().follower_delta, None);
    account(&c, "2026-03-31T09:00:00Z", 488);
    for days in [7, 30] {
        let o = load_period_overview(&c, "p", days).unwrap().unwrap();
        assert_eq!((o.follower_delta, o.followers_since.as_deref()), (Some(-12), Some("2026-03-29T09:00:00Z")));
    }
}

#[test]
fn the_total_of_x_goes_before_a_history_that_is_shorter_than_the_window() {
    let (_d, c) = fresh();
    account(&c, "2026-03-22T09:00:00Z", 1150);
    account(&c, "2026-03-31T04:00:00Z", 2154);
    account(&c, "2026-03-31T09:00:00Z", 2157);
    period(&c, 30, None, Some(127), "{}");
    let month = load_period_overview(&c, "p", 30).unwrap().unwrap();
    assert_eq!((month.followers_total, month.follower_delta, month.followers_since), (Some(2157), Some(127), None));

    c.execute("UPDATE analytics_period_snapshots SET follower_delta = NULL, new_follows = 160, unfollows = 33", []).unwrap();
    assert_eq!(load_period_overview(&c, "p", 30).unwrap().unwrap().follower_delta, Some(127));

    account(&c, "2026-03-01T20:00:00Z", 2000);
    let month = load_period_overview(&c, "p", 30).unwrap().unwrap();
    assert_eq!((month.follower_delta, month.followers_since.as_deref()), (Some(157), Some("2026-03-01T20:00:00Z")));
}

#[test]
fn a_reading_from_before_the_window_is_never_the_start_of_the_change() {
    let (_d, c) = fresh();
    account(&c, "2026-02-01T09:00:00Z", 700);
    account(&c, "2026-03-18T09:00:00Z", 2000);
    account(&c, "2026-03-31T09:00:00Z", 2157);
    let change = |days: u32| {
        let o = load_period_overview(&c, "p", days).unwrap().unwrap();
        (o.follower_delta, o.followers_since)
    };
    assert_eq!(change(7), (None, None));
    assert_eq!(change(30), (Some(157), Some("2026-03-18T09:00:00Z".into())));

    account(&c, "2026-03-29T09:00:00Z", 2140);
    assert_eq!(change(7), (Some(17), Some("2026-03-29T09:00:00Z".into())));
}

#[test]
fn a_reading_from_before_a_long_break_is_not_called_the_change_of_a_week() {
    let (_d, c) = fresh();
    account(&c, "2026-01-10T09:00:00Z", 300);
    account(&c, "2026-03-31T09:00:00Z", 2157);
    assert_eq!(load_period_overview(&c, "p", 7).unwrap().unwrap().follower_delta, None);
    period(&c, 7, None, Some(12), "{}");
    assert_eq!(load_period_overview(&c, "p", 7).unwrap().unwrap().follower_delta, Some(12));
}

#[test]
fn the_follower_change_tile_shows_the_history() {
    let (_d, c) = fresh();
    let pid = repo::ensure_default_profile(&c, "/tmp/p").unwrap();
    assert_eq!(pid, "p");
    account(&c, "2026-03-24T09:00:00Z", 2100);
    account(&c, "2026-03-31T09:00:00Z", 2157);
    let layout = dashboard::ensure_active_layout(&c, &pid).unwrap();
    let tiles = dashboard::evaluate_layout(&c, &pid, &layout.id, Some(7)).unwrap();
    let tile = tiles.iter().find(|w| w.widget.title == "Follower Change").unwrap();
    assert_eq!(tile.data.as_ref().unwrap().rows[0]["net_followers"], json!(57));
}
