use super::pacing;
use super::worker::tests::{empty_page, env, page, set_handle, silence_sweeps_and_periods, snapshots, status_url, url, world, Fake, World};
use super::worker::{run_tick, TickOutcome};
use crate::control::CollectSink;
use serde_json::{json, Value};

fn gone() -> Value {
    json!({ "state": "ok", "found": false, "gone": true, "bodySnippet": "Hmm...this page doesn't exist. Try searching for something else." })
}

fn quiet_world(posts: &[(&str, i64)]) -> (World, i64) {
    let w = world(posts);
    set_handle(&w, "pavel");
    let now = super::schedule::now_unix_secs();
    silence_sweeps_and_periods(&w, now);
    (w, now)
}

fn state(w: &World, post: &str) -> pacing::PostState {
    pacing::load_state(&w.db.lock().unwrap(), &w.pid, post).unwrap().unwrap()
}

#[tokio::test]
async fn a_post_that_is_on_x_stays_tracked_when_its_analytics_page_does_not_exist() {
    let (w, mut now) = quiet_world(&[("111", 2)]);
    let f = Fake::new();
    for _ in 0..4 {
        f.on(&url("111"), Ok(gone()));
        f.on(&status_url("111"), Ok(page("9", "450")));
    }
    let sink = CollectSink::default();
    for _ in 0..4 {
        assert_eq!(run_tick(&env(&w, &f, None, &sink), now).await, TickOutcome::Synced);
        now = state(&w, "111").next_due_at;
        silence_sweeps_and_periods(&w, now);
    }
    assert_eq!(snapshots(&w), 4);
    assert!(!state(&w, "111").retired);
}

#[tokio::test]
async fn each_page_load_counts_and_the_hourly_limit_holds() {
    let posts = ["11", "12", "13", "14", "15", "16"];
    let (w, now) = quiet_world(&posts.map(|p| (p, 2)));
    let f = Fake::new();
    for post in posts {
        f.on(&url(post), Ok(gone()));
        f.on(&status_url(post), Ok(page("9", "450")));
    }
    let units = || -> i64 { w.db.lock().unwrap().query_row("SELECT COALESCE(SUM(units), 0) FROM analytics_budget_log", [], |r| r.get(0)).unwrap() };
    pacing::record_units(&w.db.lock().unwrap(), &w.pid, now, 1, pacing::UnitKind::Dom).unwrap();
    let sink = CollectSink::default();
    let mut loads = 0;
    while run_tick(&env(&w, &f, None, &sink), now + loads).await == TickOutcome::Synced {
        loads = f.calls().len() as i64;
        assert_eq!(units(), 1 + loads);
    }
    assert_eq!(loads, 6);
    assert!(units() <= pacing::HOURLY_UNIT_CAP);
}

#[tokio::test]
async fn failed_reads_of_the_post_page_never_end_the_tracking() {
    let (w, mut now) = quiet_world(&[("111", 2)]);
    let f = Fake::new();
    for _ in 0..4 {
        f.on(&url("111"), Ok(gone()));
        f.on(&status_url("111"), Err("net::ERR_INVALID_RESPONSE".into()));
    }
    let sink = CollectSink::default();
    for _ in 0..4 {
        pacing::set_pause(&w.db.lock().unwrap(), 0).unwrap();
        assert_eq!(run_tick(&env(&w, &f, None, &sink), now).await, TickOutcome::Failed);
        now += 26 * 3600;
        silence_sweeps_and_periods(&w, now);
    }
    let s = state(&w, "111");
    assert!(!s.retired);
    assert_eq!((s.fail_count, s.missing_count), (4, 0));
}

#[tokio::test]
async fn an_empty_page_never_ends_the_tracking() {
    let (w, mut now) = quiet_world(&[("111", 2)]);
    let f = Fake::new();
    for _ in 0..4 {
        f.on(&url("111"), Ok(empty_page()));
        f.on(&status_url("111"), Ok(empty_page()));
    }
    let sink = CollectSink::default();
    for _ in 0..4 {
        pacing::set_pause(&w.db.lock().unwrap(), 0).unwrap();
        assert_eq!(run_tick(&env(&w, &f, None, &sink), now).await, TickOutcome::Failed);
        now += 26 * 3600;
        silence_sweeps_and_periods(&w, now);
    }
    assert!(!state(&w, "111").retired);
}

#[tokio::test]
async fn the_first_reading_after_a_day_goes_before_new_posts() {
    let (w, now) = quiet_world(&[("new", 2), ("day", 30), ("older", 60)]);
    let f = Fake::new();
    for post in ["new", "day", "older"] {
        f.on(&url(post), Ok(page("5", "500")));
    }
    let sink = CollectSink::default();
    for i in 0..3 {
        assert_eq!(run_tick(&env(&w, &f, None, &sink), now + i * 120).await, TickOutcome::Synced);
    }
    assert_eq!(f.calls(), vec![url("day"), url("older"), url("new")]);
}
