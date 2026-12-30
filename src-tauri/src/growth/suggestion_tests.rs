use super::profiles::*;
use super::GrowthSettings;
use crate::drafts::repo::testutil::db;
use crate::learning::outcomes::parse_ts;
use crate::storage::repo::{save_preferences, Preferences};
use crate::util::format_unix;
use rusqlite::{params, Connection};

const NOW: &str = "2026-12-11T10:00:00Z";

fn now() -> i64 {
    parse_ts(NOW).unwrap()
}

fn post(id: &str, text: &str, days_ago: i64, likes: u64) -> SeenPost {
    SeenPost { id: id.into(), text: text.into(), posted_at: Some(format_unix(now() - days_ago * 86_400)), likes, ..Default::default() }
}

fn read(conn: &Connection, profile: &str, handle: &str, posts: Vec<SeenPost>) {
    store_insight(conn, profile, &Insight { handle: handle.into(), followers: Some(4_000), posts, replies: vec![], read_at: NOW.into() }).unwrap();
}

fn observe(conn: &Connection, profile: &str, id: &str, handle: &str, text: &str) {
    conn.execute(
        "INSERT INTO observed_posts (id, profile_id, platform_post_id, author_handle, author_followers, text, feed_source, posted_at, first_seen_at, metrics_at_capture_json)
         VALUES (?1, ?2, ?1, ?3, 3000, ?4, 'for_you', ?5, ?5, '{\"likes\":40}')",
        params![id, profile, handle, text, NOW],
    )
    .unwrap();
}

#[test]
fn real_profiles_with_few_topic_posts_are_suggested_and_the_best_come_first() {
    let (conn, profile) = db();
    let prefs = Preferences { niche_topics: vec!["AI coding tools".into(), "indie hacking".into()], ..Default::default() };
    save_preferences(&conn, &profile, prefs).unwrap();
    let mixed = |handle: &str, on: &[&str]| -> Vec<SeenPost> {
        (0..15).map(|i| post(&format!("{handle}{i}"), on.get(i as usize).copied().unwrap_or("Coffee, then a long walk by the sea."), i / 3, 30)).collect()
    };
    read(&conn, &profile, "tools", mixed("tools", &["My AI tool for coding reviews", "Coding with an AI tool all day", "AI tools changed how I do coding"]));
    read(&conn, &profile, "indie", mixed("indie", &["Indie hacking is slow", "Year two of #indiehacking"]));
    read(&conn, &profile, "travel", mixed("travel", &[]));
    read(&conn, &profile, "once", mixed("once", &["Indie hacking is slow"]));
    for i in 0..40 {
        observe(&conn, &profile, &format!("9{i}"), &format!("author{i}"), "One post about cats");
    }
    let got: Vec<String> = view(&conn, &profile, &GrowthSettings::default(), now()).unwrap().suggestions.into_iter().map(|s| s.handle).collect();
    assert_eq!(got, ["tools", "indie"]);
}

#[test]
fn authors_that_scout_queued_or_we_answered_are_suggested_without_a_topic_word() {
    let (conn, profile) = db();
    save_preferences(&conn, &profile, Preferences { niche_topics: vec!["quantum sensors".into()], ..Default::default() }).unwrap();
    for (handle, score) in [("scouted", 85.0), ("noise", 30.0)] {
        for i in 0..3 {
            let id = format!("{}{i}", if handle == "scouted" { 7 } else { 8 });
            observe(&conn, &profile, &id, handle, "How do you price a new product?");
            crate::scout::repo::insert_evaluation(&conn, &id, "s", 1, "m", score, "a", "r").unwrap();
        }
    }
    for i in 0..3 {
        observe(&conn, &profile, &format!("6{i}"), "answered", "Nobody reads docs");
        let d = crate::drafts::repo::create(&conn, &profile, &format!("6{i}"), None).unwrap();
        crate::publish::repo::mark_published(&conn, &d, None, None).unwrap();
    }
    let got = view(&conn, &profile, &GrowthSettings::default(), now()).unwrap().suggestions;
    let mut names: Vec<&str> = got.iter().map(|s| s.handle.as_str()).collect();
    names.sort();
    assert_eq!(names, ["answered", "scouted"]);
    assert!(got.iter().all(|s| s.niches.is_empty()), "no topic is claimed");
}

#[test]
fn a_profile_that_only_uses_a_similar_word_is_not_suggested() {
    let (conn, profile) = db();
    save_preferences(&conn, &profile, Preferences { niche_topics: vec!["startups".into()], ..Default::default() }).unwrap();
    let daily = |handle: &str, text: &str| (0..12).map(|i| post(&format!("{handle}{i}"), text, i / 3, 30)).collect();
    read(&conn, &profile, "lifestyle", daily("lifestyle", "Start your day with a cold shower"));
    read(&conn, &profile, "founder", daily("founder", "Our startup has ten customers"));
    let got = view(&conn, &profile, &GrowthSettings::default(), now()).unwrap().suggestions;
    assert_eq!(got.iter().map(|s| s.handle.as_str()).collect::<Vec<_>>(), ["founder"]);
}
