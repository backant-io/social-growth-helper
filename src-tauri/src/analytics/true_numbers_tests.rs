use super::builder::reprompt_widget_sync;
use super::commands::{compute_activity_summary, load_period_overview};
use super::dashboard::{ensure_active_layout, evaluate_layout, list_widgets};
use super::ingest::ingest_profile_page;
use super::sandbox::{execute_widget, WidgetQueryResult};
use super::schedule::now_unix_secs;
use super::spec::{parse_untrusted_spec_json, WidgetSpec};
use crate::drafts::repo::testutil::{db, post};
use crate::growth::what_worked;
use crate::storage::{self, MIGRATIONS};
use crate::util::format_unix;
use rusqlite::{params, Connection};
use serde_json::{json, Value};

pub(super) const HOUR: i64 = 3_600;
pub(super) const DAY: i64 = 86_400;

pub(super) fn sent(conn: &Connection, profile: &str, id: &str, kind: &str, age_secs: i64) {
    let at = format_unix(now_unix_secs() - age_secs);
    if kind == "ogc" {
        conn.execute(
            "INSERT INTO ogc_drafts (id, profile_id, topic_seed, initial_text, edited_text, model_used, status, published_at, published_post_id, created_at)
             VALUES ('d' || ?1, ?2, '', 't', 'Post ' || ?1, 'claude-sonnet', 'published', ?3, ?1, ?3)",
            params![id, profile, at],
        )
        .unwrap();
        return;
    }
    let observed = post(conn, profile, &format!("above{id}"), "alice", "a post");
    conn.execute(
        "INSERT INTO reply_drafts (id, profile_id, observed_post_id, initial_text, edited_text, model_used, style_guide_version, draft_kind, status, published_at, published_post_id, created_at)
         VALUES ('d' || ?1, ?2, ?3, 't', 'Answer ' || ?1, 'claude-sonnet', 1, ?4, 'published', ?5, ?1, ?5)",
        params![id, profile, observed, kind, at],
    )
    .unwrap();
}

pub(super) struct Reading {
    pub age_hours: i64,
    pub views: Option<i64>,
    pub counters: Option<i64>,
}

pub(super) fn read(conn: &Connection, profile: &str, id: &str, kind: &str, reading: &Reading, read_secs_ago: i64) {
    let rate = reading.views.zip(reading.counters).map(|(views, each)| (each * 40_000 / views) as f64 / 100.0);
    conn.execute(
        "INSERT INTO analytics_snapshots (id, profile_id, scope, platform_post_id, draft_kind, draft_id, captured_at, age_hours, impressions, likes, replies, reposts, bookmarks, engagement_rate, raw_json)
         VALUES (?1, ?2, 'post', ?3, ?4, 'd' || ?3, ?5, ?6, ?7, ?8, ?8, ?8, ?8, ?9, '{}')",
        params![format!("s{id}-{read_secs_ago}"), profile, id, kind, format_unix(now_unix_secs() - read_secs_ago), reading.age_hours as f64, reading.views, reading.counters, rate],
    )
    .unwrap();
}

pub(super) fn sent_and_read(conn: &Connection, profile: &str, id: &str, kind: &str, age_secs: i64, views: i64) {
    sent(conn, profile, id, kind, age_secs);
    read(conn, profile, id, kind, &Reading { age_hours: age_secs / HOUR, views: Some(views), counters: Some(1) }, 60);
}

pub(super) fn starter(conn: &Connection, profile: &str, title: &str, days: u32) -> WidgetQueryResult {
    let layout = ensure_active_layout(conn, profile).unwrap();
    let shown = evaluate_layout(conn, profile, &layout.id, Some(days)).unwrap();
    shown.into_iter().find(|w| w.widget.title == title).and_then(|w| w.data).unwrap_or_else(|| panic!("no data for {title}"))
}

fn number(conn: &Connection, profile: &str, title: &str, days: u32) -> Value {
    let data = starter(conn, profile, title, days);
    data.rows[0][&data.columns[0]].clone()
}

fn spec(value: Value) -> WidgetSpec {
    parse_untrusted_spec_json(&value.to_string()).unwrap()
}

fn page_with_strangers(at: &str) -> Value {
    let article = |id: &str, handle: &str, text: &str, views: &str| json!({ "id": id, "handle": handle, "text": text, "postedAt": at, "views": views, "likes": "1 Likes", "replies": "0 Replies", "reposts": "0 reposts" });
    json!({
        "handle": "Me_Demo",
        "posts": [
            article("501", "famous_demo", "A post of a stranger above my answer", "2.4M Views"),
            article("502", "me_demo", "My answer below it", "120 Views"),
            article("503", "ME_DEMO", "A post of my own", "90 Views"),
            { "id": "504", "text": "An article without an author", "postedAt": at, "views": "7K Views" }
        ]
    })
}

#[test]
fn only_posts_of_the_own_account_are_stored() {
    let (conn, profile) = db();
    conn.execute("UPDATE profiles SET handle = 'me_demo'", []).unwrap();
    let now = now_unix_secs();
    assert_eq!(ingest_profile_page(&conn, &profile, &page_with_strangers(&format_unix(now - 30 * HOUR)), now, 30).unwrap(), 2);
    let shown = starter(&conn, &profile, "Results by Post Type", 7);
    assert_eq!((&shown.rows[0]["avg_impressions"], &shown.rows[0]["posts"]), (&json!(105.0), &json!(2)));
    assert_eq!(what_worked::view(&conn, &profile).unwrap().total_posts, 2);
}

#[test]
fn an_unknown_own_account_stores_no_post() {
    let (conn, profile) = db();
    conn.execute("UPDATE profiles SET handle = ''", []).unwrap();
    let now = now_unix_secs();
    let mut page = page_with_strangers(&format_unix(now - HOUR));
    page["handle"] = Value::Null;
    assert_eq!(ingest_profile_page(&conn, &profile, &page, now, 30).unwrap(), 0);
}

#[test]
fn an_update_removes_the_stored_posts_of_strangers_and_keeps_all_others() {
    let mut conn = Connection::open_in_memory().unwrap();
    let before = MIGRATIONS.iter().position(|m| m.name == "analytics_own_numbers").unwrap();
    storage::migrate(&mut conn, &MIGRATIONS[..before], None).unwrap();
    conn.execute("INSERT INTO profiles (id, platform, handle, browser_profile_dir, created_at) VALUES ('p', 'x', '@me_demo', '/tmp/p', 't')", []).unwrap();
    for (id, kind, draft, raw) in [
        ("stranger", "external", None, r#"{"handle":"famous_demo"}"#),
        ("mine", "external", None, r#"{"handle":"Me_Demo"}"#),
        ("no-author", "external", None, r#"{"text":"old"}"#),
        ("no-json", "external", None, "{broken"),
        ("draft", "reply", Some("d1"), r#"{"handle":"old_name"}"#),
    ] {
        conn.execute(
            "INSERT INTO analytics_snapshots (id, profile_id, scope, platform_post_id, draft_kind, draft_id, captured_at, raw_json) VALUES (?1, 'p', 'post', ?1, ?2, ?3, 't', ?4)",
            params![id, kind, draft, raw],
        )
        .unwrap();
    }
    storage::migrate(&mut conn, MIGRATIONS, None).unwrap();
    let mut left = conn.prepare("SELECT id FROM analytics_snapshots ORDER BY id").unwrap();
    let left: Vec<String> = left.query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
    assert_eq!(left, ["draft", "mine", "no-author", "no-json"]);
}

struct OldRate {
    id: &'static str,
    views: i64,
    likes: Option<i64>,
    replies: Option<i64>,
    stored: f64,
    after: Option<f64>,
}

struct OldChange {
    id: &'static str,
    new_follows: Option<i64>,
    unfollows: Option<i64>,
    stored: i64,
    after: Option<i64>,
}

#[test]
fn an_update_removes_stored_results_that_counted_an_unknown_number_as_zero() {
    let mut conn = Connection::open_in_memory().unwrap();
    let before = MIGRATIONS.iter().position(|m| m.name == "analytics_own_numbers").unwrap();
    storage::migrate(&mut conn, &MIGRATIONS[..before], None).unwrap();
    conn.execute("INSERT INTO profiles (id, platform, handle, browser_profile_dir, created_at) VALUES ('p', 'x', 'me_demo', '/tmp/p', 't')", []).unwrap();
    let posts = [
        OldRate { id: "no counters", views: 500, likes: None, replies: None, stored: 0.0, after: None },
        OldRate { id: "no replies", views: 800, likes: Some(20), replies: None, stored: 2.5, after: None },
        OldRate { id: "total of X", views: 800, likes: Some(20), replies: None, stored: 4.0, after: Some(4.0) },
        OldRate { id: "real zero", views: 500, likes: Some(0), replies: Some(0), stored: 0.0, after: Some(0.0) },
        OldRate { id: "all counters", views: 800, likes: Some(20), replies: Some(4), stored: 3.0, after: Some(3.0) },
        OldRate { id: "no views yet", views: 0, likes: Some(0), replies: Some(0), stored: 0.0, after: None },
    ];
    for p in &posts {
        conn.execute(
            "INSERT INTO analytics_snapshots (id, profile_id, scope, platform_post_id, draft_kind, captured_at, impressions, likes, replies, reposts, engagement_rate) VALUES (?1, 'p', 'post', ?1, 'reply', 't', ?2, ?3, ?4, 0, ?5)",
            params![p.id, p.views, p.likes, p.replies, p.stored],
        )
        .unwrap();
    }
    let totals = [
        OldChange { id: "no unfollows", new_follows: Some(29), unfollows: None, stored: 29, after: None },
        OldChange { id: "both numbers", new_follows: Some(29), unfollows: Some(4), stored: 25, after: Some(25) },
        OldChange { id: "change of X", new_follows: None, unfollows: None, stored: 12, after: Some(12) },
    ];
    for t in &totals {
        conn.execute(
            "INSERT INTO analytics_period_snapshots (id, profile_id, period_days, captured_at, impressions, likes, new_follows, unfollows, follower_delta, engagement_rate) VALUES (?1, 'p', 7, 't', 500, 5, ?2, ?3, ?4, 1.0)",
            params![t.id, t.new_follows, t.unfollows, t.stored],
        )
        .unwrap();
    }
    storage::migrate(&mut conn, MIGRATIONS, None).unwrap();
    for OldRate { id, after, .. } in posts {
        let stored: Option<f64> = conn.query_row("SELECT engagement_rate FROM analytics_snapshots WHERE id = ?1", [id], |r| r.get(0)).unwrap();
        assert_eq!(stored, after, "{id}");
    }
    for OldChange { id, after, .. } in totals {
        let stored: (Option<i64>, Option<f64>) =
            conn.query_row("SELECT follower_delta, engagement_rate FROM analytics_period_snapshots WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!(stored, (after, None), "{id}");
    }
}

#[test]
fn replies_that_were_not_read_yet_have_no_number() {
    let (conn, profile) = db();
    sent(&conn, &profile, "1", "reply", HOUR);
    sent(&conn, &profile, "2", "reply", 2 * HOUR);
    assert_eq!(number(&conn, &profile, "Avg Impressions / Reply", 7), Value::Null);
    assert_eq!(number(&conn, &profile, "Replies Published", 7), json!(2));
    let trend = starter(&conn, &profile, "Impressions Trend by Model", 7);
    assert!(trend.rows.iter().all(|r| r["impressions"].is_null()), "{:?}", trend.rows);
    let by_model = starter(&conn, &profile, "Claude vs Grok Performance", 7);
    assert_eq!((&by_model.rows[0]["avg_engagement"], &by_model.rows[0]["posts"]), (&Value::Null, &json!(2)));
}

#[test]
fn a_later_reading_without_views_keeps_the_last_known_views() {
    let (conn, profile) = db();
    for id in ["1", "2", "3", "4"] {
        sent_and_read(&conn, &profile, id, "reply", 2 * DAY, 1_000);
    }
    read(&conn, &profile, "1", "reply", &Reading { age_hours: 49, views: None, counters: Some(2) }, 0);
    assert_eq!(number(&conn, &profile, "Avg Impressions / Reply", 7), json!(1000.0));
    let (views, likes, rate): (i64, i64, f64) = conn
        .query_row("SELECT impressions, likes, engagement_rate FROM v_analytics_post_performance WHERE platform_post_id = '1'", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap();
    assert_eq!((views, likes, rate), (1_000, 2, 0.4));
}

#[test]
fn what_worked_has_the_same_last_known_counters_as_analytics() {
    let (conn, profile) = db();
    for id in ["1", "2", "3", "4", "5"] {
        sent_and_read(&conn, &profile, id, "ogc", 2 * DAY, 1_000);
    }
    conn.execute("UPDATE analytics_snapshots SET replies = 40 WHERE platform_post_id = '1'", []).unwrap();
    let best = || what_worked::view(&conn, &profile).unwrap().worked;
    assert_eq!(best()[0].score, Some(20.1));

    let later = |views, likes, hours: i64| {
        read(&conn, &profile, "1", "ogc", &Reading { age_hours: 48 + hours, views, counters: likes }, 60 - hours);
        conn.execute("UPDATE analytics_snapshots SET replies = NULL WHERE id = ?1", [format!("s1-{}", 60 - hours)]).unwrap();
        let in_analytics: (Option<i64>, Option<i64>, Option<i64>) = conn
            .query_row("SELECT impressions, replies, likes FROM v_analytics_post_performance WHERE platform_post_id = '1'", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap();
        let shown = &best()[0];
        assert_eq!((shown.impressions, shown.replies, shown.likes), in_analytics);
        assert!(shown.score.is_some());
        in_analytics
    };
    assert_eq!(later(Some(1_001), Some(1), 1), (Some(1_001), Some(40), Some(1)));
    assert_eq!(later(None, Some(6), 2), (Some(1_001), Some(40), Some(6)));
}

#[test]
fn a_reply_that_the_app_first_did_not_know_is_not_an_own_post_in_what_worked() {
    let (conn, profile) = db();
    sent(&conn, &profile, "1", "reply", 2 * DAY);
    read(&conn, &profile, "1", "external", &Reading { age_hours: 25, views: Some(100), counters: Some(1) }, 90);
    read(&conn, &profile, "1", "reply", &Reading { age_hours: 48, views: Some(120), counters: Some(1) }, 60);
    assert_eq!(what_worked::view(&conn, &profile).unwrap().total_posts, 0);
}

#[test]
fn a_counter_that_x_did_not_give_is_empty_and_not_zero() {
    let (conn, profile) = db();
    sent(&conn, &profile, "1", "reply", 2 * HOUR);
    read(&conn, &profile, "1", "reply", &Reading { age_hours: 2, views: Some(500), counters: None }, 0);
    let row: [Option<f64>; 7] = conn
        .query_row("SELECT impressions, likes, bookmarks, profile_visits, link_clicks, engagement_rate, edit_distance FROM v_analytics_post_performance", [], |r| {
            Ok([r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?])
        })
        .unwrap();
    assert_eq!(row, [Some(500.0), None, None, None, None, None, Some(0.0)]);
    let history: (Option<i64>, Option<i64>, Option<f64>) = conn
        .query_row("SELECT impressions, likes, engagement_rate FROM v_analytics_snapshot_history", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap();
    assert_eq!(history, (Some(500), None, None));
}

pub(super) fn period(conn: &Connection, profile: &str, days: i64, label: &str, delta: Option<i64>, age_days: i64) {
    conn.execute(
        "INSERT INTO analytics_period_snapshots (id, profile_id, period_days, period_label, captured_at, impressions, engagements, follower_delta) VALUES (?1, ?2, ?3, ?4, ?5, 31500, 1543, ?6)",
        params![format!("p{days}"), profile, days, label, format_unix(now_unix_secs() - age_days * DAY), delta],
    )
    .unwrap();
}

pub(super) fn followers(conn: &Connection, profile: &str, total: i64, age_days: i64) {
    conn.execute(
        "INSERT INTO analytics_snapshots (id, profile_id, scope, captured_at, followers_total) VALUES (?1, ?2, 'account', ?3, ?4)",
        params![format!("f{age_days}"), profile, format_unix(now_unix_secs() - age_days * DAY), total],
    )
    .unwrap();
}

fn days_ago(at: Option<&str>) -> Option<i64> {
    let at = super::schedule::parse_rfc3339_unix(at?)?;
    Some((now_unix_secs() - at + HOUR) / DAY)
}

fn covered(data: &WidgetQueryResult) -> Option<(Option<i64>, i64)> {
    data.covers.as_ref().map(|c| (days_ago(c.since.as_deref()), days_ago(Some(&c.until)).unwrap()))
}

#[test]
fn each_total_says_which_days_it_covers() {
    let (conn, profile) = db();
    period(&conn, &profile, 7, "7D", Some(12), 40);
    period(&conn, &profile, 30, "4W", None, 1);
    followers(&conn, &profile, 2_100, 3);
    followers(&conn, &profile, 2_157, 0);
    assert_eq!(covered(&starter(&conn, &profile, "Impressions", 7)), Some((Some(47), 40)), "an old total has its own old dates");
    assert_eq!(covered(&starter(&conn, &profile, "Impressions", 30)), Some((Some(29), 1)), "X gives 28 days");
    assert_eq!(covered(&starter(&conn, &profile, "Replies Published", 30)), Some((Some(30), 0)));

    let change = starter(&conn, &profile, "Follower Change", 7);
    assert_eq!((covered(&change), &change.rows[0]["net_followers"]), (Some((Some(3), 0)), &json!(57)), "a new reading wins over an old total of X");
    let overview = load_period_overview(&conn, &profile, 30).unwrap().unwrap();
    assert_eq!((days_ago(overview.since.as_deref()), days_ago(overview.followers_at.as_deref())), (Some(29), Some(0)));
}

#[test]
fn a_total_that_x_never_gave_has_no_dates() {
    let (conn, profile) = db();
    followers(&conn, &profile, 2_157, 0);
    let data = starter(&conn, &profile, "Impressions", 7);
    assert_eq!((&data.rows[0]["total_impressions"], &data.covers), (&Value::Null, &None));
    let overview = load_period_overview(&conn, &profile, 7).unwrap().unwrap();
    assert_eq!((overview.since, days_ago(overview.followers_at.as_deref())), (None, Some(0)));
}

fn tiers(conn: &Connection, profile: &str, days: u32) -> Vec<(String, String)> {
    let gallery = spec(json!({
        "title": "Best", "view": "v_analytics_winners_flops", "chart_type": "table", "select_columns": ["platform_post_id", "tier"],
        "filters": [{ "column": "tier", "op": "neq", "value": "middle" }], "sort": { "column": "impressions", "dir": "desc" }
    }));
    let text = |v: &Value| v.as_str().unwrap().to_string();
    execute_widget(conn, profile, &gallery, Some(days)).unwrap().rows.iter().map(|r| (text(&r["platform_post_id"]), text(&r["tier"]))).collect()
}

#[test]
fn best_and_weakest_posts_come_from_the_selected_days() {
    let (conn, profile) = db();
    for i in 0..30 {
        sent_and_read(&conn, &profile, &format!("1{i:02}"), "reply", 20 * DAY, 1_000 + i);
    }
    for i in 0..10 {
        sent_and_read(&conn, &profile, &format!("2{i:02}"), "reply", 2 * DAY, 130 + i);
    }
    let named = |id: &str, tier: &str| (id.to_string(), tier.to_string());
    assert_eq!(tiers(&conn, &profile, 7), [named("209", "winner"), named("200", "flop")]);
    let month = tiers(&conn, &profile, 30);
    assert_eq!((month.len(), &month[0]), (8, &named("129", "winner")));
}

#[test]
fn a_quote_is_a_post_as_on_today() {
    let (conn, profile) = db();
    sent_and_read(&conn, &profile, "1", "reply", HOUR, 100);
    sent_and_read(&conn, &profile, "2", "quote", HOUR, 900);
    sent_and_read(&conn, &profile, "3", "ogc", HOUR, 500);
    let today = crate::today::summary(&conn, &profile, 0, now_unix_secs() - HOUR).unwrap();
    let shown = |title: &str| number(&conn, &profile, title, 7);
    assert_eq!(shown("Replies Published"), json!(1));
    assert_eq!(shown("Posts Published"), json!(2));
    assert_eq!((today.replies_today, today.posts_today), (1, 2));
    assert_eq!(shown("Avg Impressions / Reply"), json!(100.0));
    let kinds: Vec<Value> = starter(&conn, &profile, "Results by Post Type", 7).rows.iter().map(|r| r["actions_bundle"].clone()).collect();
    assert_eq!(kinds, [json!("quote"), json!("ogc"), json!("like+reply")]);
}

#[test]
fn stored_starter_numbers_count_quotes_as_posts_after_the_update() {
    let mut conn = Connection::open_in_memory().unwrap();
    let before = MIGRATIONS.iter().position(|m| m.name == "analytics_own_numbers").unwrap();
    storage::migrate(&mut conn, &MIGRATIONS[..before], None).unwrap();
    conn.execute("INSERT INTO profiles (id, platform, handle, browser_profile_dir, created_at) VALUES ('p', 'x', 'me_demo', '/tmp/p', 't')", []).unwrap();
    conn.execute("INSERT INTO dashboard_layouts (id, profile_id, name, version, is_active, is_starter, created_at) VALUES ('l', 'p', 'Mine', 1, 1, 1, 't')", []).unwrap();
    let old = [("Replies Published", "in", json!(["reply", "quote"])), ("Posts Published", "eq", json!("ogc")), ("Avg Impressions / Reply", "in", json!(["reply", "quote"])), ("Only quotes", "eq", json!("quote"))];
    for (y, (title, op, value)) in old.iter().enumerate() {
        let spec = json!({
            "title": title, "view": "v_analytics_post_performance", "chart_type": "kpi", "limit": 1, "window_days": 30,
            "metrics": [{ "column": "impressions", "agg": "avg", "alias": "n" }], "filters": [{ "column": "draft_kind", "op": op, "value": value }], "options": { "subtitle": "Tracked replies & quotes" }
        });
        conn.execute(
            "INSERT INTO dashboard_widgets (id, layout_id, title, spec_json, position_json, created_at) VALUES (?1, 'l', ?1, ?2, ?3, 't')",
            params![title, spec.to_string(), json!({ "x": 0, "y": y, "w": 4, "h": 1 }).to_string()],
        )
        .unwrap();
    }
    storage::migrate(&mut conn, MIGRATIONS, None).unwrap();
    let new: Vec<(Value, Option<u32>)> = list_widgets(&conn, "l").unwrap().into_iter().map(|w| (w.spec.filters[0].value.clone(), w.spec.window_days)).collect();
    assert_eq!(new, [(json!("reply"), None), (json!(["ogc", "quote"]), None), (json!("reply"), None), (json!("quote"), None)]);
}

fn part_of_thread(conn: &Connection, profile: &str, id: &str, before: &str) {
    conn.execute(
        "INSERT INTO publish_attempts (id, profile_id, draft_id, kind, target_handle, target_post_id, body, clicked_at, outcome) VALUES ('a' || ?1, ?2, 'd' || ?1, 'post', 'me_demo', ?3, 't', 't', 'on_x')",
        params![id, profile, before],
    )
    .unwrap();
}

#[test]
fn a_thread_counts_as_one_post() {
    let (conn, profile) = db();
    for (id, views) in [("1", 1_000), ("2", 1_100), ("3", 1_200), ("60", 5_000)] {
        sent_and_read(&conn, &profile, id, "ogc", 2 * DAY, views);
    }
    for part in 61..65 {
        sent_and_read(&conn, &profile, &part.to_string(), "ogc", 2 * DAY, 300);
        part_of_thread(&conn, &profile, &part.to_string(), &(part - 1).to_string());
    }
    assert_eq!(number(&conn, &profile, "Posts Published", 7), json!(4));
    let by_model = starter(&conn, &profile, "Claude vs Grok Performance", 7);
    assert_eq!((&by_model.rows[0]["posts"], &by_model.rows[0]["avg_impressions"]), (&json!(4), &json!(2075.0)));
    assert_eq!(tiers(&conn, &profile, 7).last().unwrap().0, "1", "a later part is not the weakest post");

    let worked = what_worked::view(&conn, &profile).unwrap();
    assert_eq!((worked.total_posts, worked.mature_posts), (4, 4));
    assert!(worked.worked.iter().chain(&worked.didnt).all(|p| p.platform_post_id.len() < 2 || p.platform_post_id == "60"));
}

#[test]
fn a_chart_with_its_own_days_keeps_them_on_each_page() {
    let (conn, profile) = db();
    sent_and_read(&conn, &profile, "1", "reply", 2 * DAY, 100);
    sent_and_read(&conn, &profile, "2", "reply", 20 * DAY, 900);
    let layout = ensure_active_layout(&conn, &profile).unwrap();
    let chart = list_widgets(&conn, &layout.id).unwrap().into_iter().find(|w| w.title == "Claude vs Grok Performance").unwrap().spec;
    assert_eq!(chart.window_days, None, "a starter chart follows the page");
    assert_eq!(execute_widget(&conn, &profile, &chart, Some(30)).unwrap().rows[0]["posts"], json!(2));

    for (prompt, days, posts) in [("last 7d", 7, 1), ("only the last 14 days", 14, 1), ("30 days", 30, 2)] {
        let changed = reprompt_widget_sync(&conn, &profile, prompt, Some(&chart), Some(30)).unwrap();
        assert_eq!((changed.spec.window_days, changed.preview.window_days), (Some(days), days), "{prompt}");
        assert_eq!(changed.preview.rows[0]["posts"], json!(posts), "{prompt}");
        assert_eq!(execute_widget(&conn, &profile, &changed.spec, Some(30)).unwrap().window_days, days);
    }
    let new = reprompt_widget_sync(&conn, &profile, "Table of my best templates", None, Some(7)).unwrap();
    assert_eq!((new.spec.window_days, new.preview.window_days), (None, 7));
    assert!(new.summary.contains("7 days"), "{}", new.summary);
}

#[test]
fn your_activity_counts_the_selected_days() {
    let (conn, profile) = db();
    for (id, age) in [("1", 2 * DAY), ("2", 20 * DAY)] {
        sent(&conn, &profile, id, "reply", age);
        conn.execute("UPDATE observed_posts SET first_seen_at = ?1 WHERE platform_post_id = ?2", params![format_unix(now_unix_secs() - age), format!("above{id}")]).unwrap();
        conn.execute(
            "INSERT INTO action_events (id, profile_id, action, source, ok, created_at) VALUES (?1, ?2, 'like', 'publish', 1, ?3)",
            params![id, profile, format_unix(now_unix_secs() - age)],
        )
        .unwrap();
    }
    let counts = |days: u32| {
        let a = compute_activity_summary(&conn, &profile, days).unwrap();
        (a.scouted_posts, a.drafted_replies, a.likes_given, a.published_replies)
    };
    assert_eq!(counts(7), (1, 1, 1, 2), "the page uses the published replies of all time to see if there are results");
    assert_eq!(counts(30), (2, 2, 2, 2));
}
