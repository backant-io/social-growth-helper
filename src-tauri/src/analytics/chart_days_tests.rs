use super::builder::{reprompt_widget_sync, reprompt_widget_with_completer, BuilderCompleter, RepromptResult};
use super::dashboard::{ensure_active_layout, list_widgets};
use super::sandbox::{execute_widget, WidgetQueryResult};
use super::spec::{WidgetSpec, MAX_WIDGET_ROWS};
use super::true_numbers_tests::{period, sent_and_read, starter, DAY, HOUR};
use crate::drafts::repo::testutil::db;
use crate::error::AppResult;
use crate::storage::{self, MIGRATIONS};
use rusqlite::Connection;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Mutex;

fn starter_spec(conn: &Connection, profile: &str, title: &str) -> WidgetSpec {
    let layout = ensure_active_layout(conn, profile).unwrap();
    list_widgets(conn, &layout.id).unwrap().into_iter().find(|w| w.title == title).unwrap().spec
}

fn column(data: &WidgetQueryResult, name: &str) -> Vec<Value> {
    data.rows.iter().map(|row| row[name].clone()).collect()
}

fn views_of(data: &WidgetQueryResult, tier: &str) -> Vec<i64> {
    data.rows.iter().filter(|row| row["tier"] == tier).map(|row| row["impressions"].as_i64().unwrap()).collect()
}

#[test]
fn the_gallery_shows_the_best_and_the_weakest_posts_of_an_active_user() {
    for (posts, all_ranked) in [(100_i64, 20), (120, 24), (210, 42)] {
        let (conn, profile) = db();
        for i in 1..=posts {
            sent_and_read(&conn, &profile, &format!("{}", 1000 + i), "reply", 2 * DAY + i, 100 + i);
        }
        let gallery = starter(&conn, &profile, "Winners & Flops Gallery", 30);
        assert_eq!(views_of(&gallery, "winner"), (0..10).map(|i| 100 + posts - i).collect::<Vec<_>>(), "{posts} replies");
        assert_eq!(views_of(&gallery, "flop"), (101..=110).rev().collect::<Vec<_>>(), "{posts} replies");
        assert_eq!((gallery.row_count, gallery.total_rows), (20, all_ranked));
    }
}

fn two_models_each_day(conn: &Connection, profile: &str, days: i64) {
    for day in 0..days {
        sent_and_read(conn, profile, &format!("1{day:03}"), "reply", day * DAY + HOUR, 100);
        sent_and_read(conn, profile, &format!("2{day:03}"), "ogc", day * DAY + HOUR, 200);
    }
    conn.execute("UPDATE ogc_drafts SET model_used = 'grok-4'", []).unwrap();
}

#[test]
fn a_trend_of_many_days_shows_the_newest_days() {
    let (conn, profile) = db();
    two_models_each_day(&conn, &profile, 88);
    let trend = starter_spec(&conn, &profile, "Impressions Trend by Model");
    let changed = reprompt_widget_sync(&conn, &profile, "last 90 days", Some(&trend), Some(30)).unwrap().preview;
    let new = reprompt_widget_sync(&conn, &profile, "daily impressions trend by model for the last 90 days", None, Some(30)).unwrap().preview;
    for all in [&changed, &new] {
        assert_eq!((all.row_count, all.total_rows, all.window_days), (176, 176, 90));
    }
    let days = column(&changed, "day");
    assert!(days.is_sorted_by_key(|day| day.as_str().unwrap().to_string()));

    for sort in [trend.sort.clone(), None] {
        let short = execute_widget(&conn, &profile, &WidgetSpec { limit: 20, sort, ..trend.clone() }, Some(30)).unwrap();
        assert_eq!((short.row_count, short.total_rows), (20, 60));
        assert_eq!(column(&short, "day"), days[days.len() - 20..], "a chart that is cut keeps the newest days, from old to new");
    }
}

#[test]
fn stored_trends_can_show_all_their_days_after_the_update() {
    let mut conn = Connection::open_in_memory().unwrap();
    let before = MIGRATIONS.iter().position(|m| m.name == "analytics_own_numbers").unwrap();
    storage::migrate(&mut conn, &MIGRATIONS[..before], None).unwrap();
    conn.execute_batch(
        "INSERT INTO profiles (id, platform, handle, browser_profile_dir, created_at) VALUES ('p', 'x', 'me_demo', '/tmp/p', 't');
         INSERT INTO dashboard_layouts (id, profile_id, name, version, is_active, is_starter, created_at) VALUES ('l', 'p', 'Mine', 1, 1, 1, 't');",
    )
    .unwrap();
    for (id, group, limit) in [("trend", "day", 120), ("weeks", "week", 120), ("own limit", "day", 14), ("models", "model_family", 120)] {
        let spec = json!({ "title": id, "view": "v_analytics_time_series", "chart_type": "line", "limit": limit, "group_by": [group], "metrics": [{ "column": "impressions", "agg": "sum", "alias": "n" }] });
        conn.execute(
            "INSERT INTO dashboard_widgets (id, layout_id, title, spec_json, position_json, created_at) VALUES (?1, 'l', ?1, ?2, '{}', 't')",
            [id.to_string(), spec.to_string()],
        )
        .unwrap();
    }
    storage::migrate(&mut conn, MIGRATIONS, None).unwrap();
    let limits: HashMap<String, u32> = list_widgets(&conn, "l").unwrap().into_iter().map(|w| (w.id, w.spec.limit)).collect();
    let expected = [("trend", MAX_WIDGET_ROWS), ("weeks", MAX_WIDGET_ROWS), ("own limit", 14), ("models", 120)];
    assert_eq!(limits, expected.map(|(id, limit)| (id.to_string(), limit)).into());
}

struct Answer(Value);

#[async_trait::async_trait]
impl BuilderCompleter for Answer {
    async fn complete_widget_spec(&self, _system: &str, _user: &str, _current: Option<&WidgetSpec>) -> AppResult<String> {
        Ok(self.0.to_string())
    }
}

async fn ask_model(db: &Mutex<Connection>, profile: &str, request: &str, current: &WidgetSpec, answer: Option<u32>) -> AppResult<RepromptResult> {
    let answer = Answer(json!(WidgetSpec { window_days: answer, ..current.clone() }));
    reprompt_widget_with_completer(db, profile, request, Some(current), Some(30), Some(&answer)).await
}

fn with_model(conn: &Connection) {
    conn.execute_batch(
        "INSERT INTO provider_accounts (id, provider_type, label, billing_lane, status) VALUES ('p1', 'claude_cli', 'Demo', 'subscription', 'connected');
         UPDATE task_model_routes SET provider_account_id = 'p1', model_id = 'sonnet' WHERE task_type = 'dashboard_builder';",
    )
    .unwrap();
}

#[tokio::test]
async fn the_days_that_the_model_reads_in_the_request_are_the_days_of_the_chart() {
    let (conn, profile) = db();
    sent_and_read(&conn, &profile, "1", "reply", 2 * DAY, 100);
    sent_and_read(&conn, &profile, "2", "reply", 20 * DAY, 900);
    with_model(&conn);
    let chart = starter_spec(&conn, &profile, "Claude vs Grok Performance");
    let db = Mutex::new(conn);
    for request in ["last 7 days", "last seven days", "this week", "die letzten 7 Tage"] {
        let changed = ask_model(&db, &profile, request, &chart, Some(7)).await.unwrap();
        assert_eq!(changed.generated_by, "dashboard_builder_llm");
        assert_eq!((changed.spec.window_days, changed.preview.window_days, &changed.preview.rows[0]["posts"]), (Some(7), 7, &json!(1)), "{request}");
        assert_eq!(changed.summary, "Data of the last 7 days. The AI model made this chart.");
    }

    let weekly = WidgetSpec { window_days: Some(7), ..chart };
    let kept = ask_model(&db, &profile, "make it a table", &weekly, Some(7)).await.unwrap();
    assert_eq!(kept.spec.window_days, Some(7));
    let released = ask_model(&db, &profile, "nimm wieder die Tage der Seite", &weekly, None).await.unwrap();
    assert_eq!((released.spec.window_days, released.preview.window_days), (None, 30));
}

#[test]
fn a_chart_with_its_own_days_can_follow_the_page_again() {
    let (conn, profile) = db();
    let weekly = WidgetSpec { window_days: Some(7), ..starter_spec(&conn, &profile, "Claude vs Grok Performance") };
    for request in ["follow the days of the page again", "Use the same days as the page"] {
        let changed = reprompt_widget_sync(&conn, &profile, request, Some(&weekly), Some(30)).unwrap();
        assert_eq!((changed.spec, changed.preview.window_days), (WidgetSpec { window_days: None, ..weekly.clone() }, 30), "{request}");
        assert_eq!(changed.summary, "Data of the last 30 days. Changed: the days of the page.");
    }
}

#[tokio::test]
async fn an_account_total_offers_only_the_days_that_x_gives() {
    let (conn, profile) = db();
    period(&conn, &profile, 7, "7D", None, 0);
    period(&conn, &profile, 30, "4W", None, 0);
    conn.execute("UPDATE analytics_period_snapshots SET impressions = 90000 WHERE period_days = 30", []).unwrap();
    with_model(&conn);
    let tile = starter_spec(&conn, &profile, "Impressions");
    for (request, views, summary) in [("last 7 days", 31_500, "Changed: always 7 days."), ("last 4 weeks", 90_000, "Changed: always 4 weeks."), ("30 days", 90_000, "Changed: always 4 weeks.")] {
        let changed = reprompt_widget_sync(&conn, &profile, request, Some(&tile), Some(30)).unwrap();
        assert_eq!((&changed.preview.rows[0]["total_impressions"], changed.summary.as_str()), (&json!(views), summary), "{request}");
    }
    let refused = "X gives account totals only for 7 days or 4 weeks";
    for request in ["last 3 days", "last 14 days", "last 90 days"] {
        let error = reprompt_widget_sync(&conn, &profile, request, Some(&tile), Some(30)).unwrap_err().to_string();
        assert!(error.contains(refused), "{request}: {error}");
    }
    let db = Mutex::new(conn);
    let error = ask_model(&db, &profile, "the last two weeks", &tile, Some(14)).await.unwrap_err().to_string();
    assert!(error.contains(refused), "{error}");
}
