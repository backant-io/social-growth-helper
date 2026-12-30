use super::*;
use crate::formats::llm::testing::ScriptedLlm;
use crate::formats::repo::{list_formats, FormatSort};
use crate::storage::repo::ensure_default_profile;
use crate::util::format_unix;

const START: i64 = 1_800_000_000;

fn db() -> (Connection, String) {
    let conn = crate::storage::open_in_memory().unwrap();
    let profile = ensure_default_profile(&conn, "/tmp/p").unwrap();
    (conn, profile)
}

fn capture(conn: &Connection, profile: &str, id: usize, text: &str) {
    conn.execute(
        "INSERT INTO observed_posts (id, profile_id, platform_post_id, author_handle, text, has_media, feed_source, first_seen_at, metrics_at_capture_json)
         VALUES (?1, ?2, ?1, 'sara_demo', ?3, 1, 'for_you', ?4, '{\"replies\":4,\"likes\":20,\"views\":900}')",
        params![id.to_string(), profile, text, format_unix(START + id as i64)],
    )
    .unwrap();
}

fn find_in_library(conn: &Connection, profile: &str, id: usize, text: &str) {
    conn.execute(
        "INSERT INTO format_candidates (id, profile_id, platform_post_id, author_handle, text, metrics_json, source, virality_score, created_at)
         VALUES (?1, ?2, ?1, 'marc_demo', ?3, '{\"likes\":90}', 'manual', 60, ?4)",
        params![id.to_string(), profile, text, format_unix(START + id as i64)],
    )
    .unwrap();
}

#[test]
fn posts_on_the_topic_count_when_a_thousand_newer_posts_are_about_something_else() {
    let (conn, profile) = db();
    for id in 0..20 {
        capture(&conn, &profile, id, &format!("Rust taught our small team to ship without fear, part {id}"));
    }
    for id in 20..24 {
        find_in_library(&conn, &profile, id, "Our Rust build is boring now, and that is the best news");
    }
    for id in 24..1_024 {
        capture(&conn, &profile, id, "Water the tomatoes in the morning and never at noon");
    }
    let found = gather(&conn, &profile, &["rust".into()]).unwrap();
    assert_eq!(found.len(), 24);
    assert_eq!(found[0].platform_post_id, "23", "newest first");
    assert_eq!(gather(&conn, &profile, &[]).unwrap().len(), MAX_SAMPLES, "without a topic the newest posts are enough");
}

#[test]
fn a_post_that_scout_and_the_library_saw_counts_one_time_with_its_picture() {
    let (conn, profile) = db();
    capture(&conn, &profile, 1, "Rust taught our small team to ship without fear");
    find_in_library(&conn, &profile, 1, "Rust taught our small team to ship without fear");
    let found = gather(&conn, &profile, &["rust".into()]).unwrap();
    assert_eq!((found.len(), found[0].has_media, found[0].views), (1, true, Some(900)));
}

#[test]
fn a_word_that_only_contains_the_topic_is_not_the_topic() {
    let (conn, profile) = db();
    for (id, text) in ["I trust my team more than any process", "Crusty bread is the best breakfast there is", "It is frustrating to wait for a review", "He said it again in the long meeting"].iter().enumerate() {
        capture(&conn, &profile, id, text);
    }
    assert_eq!(gather(&conn, &profile, &["rust".into(), "ai".into()]).unwrap(), vec![]);
}

fn store_run(conn: &Connection, profile: &str, structure: &str) -> String {
    let format = ResearchFormat { name: "Number-led lesson".into(), structure: structure.into(), why: String::new() };
    let run = ResearchRun {
        id: new_id(),
        created_at: now_rfc3339(),
        terms: vec!["rust".into()],
        sample_size: 9,
        top_size: 3,
        buckets: vec![],
        formats: vec![format],
        comment_metas: vec![],
        avoid: vec![],
        added: vec![],
        learned_from: Default::default(),
    };
    save(conn, profile, &run).unwrap();
    run.id
}

#[test]
fn a_format_that_research_found_becomes_one_template() {
    let (conn, profile) = db();
    let run = store_run(&conn, &profile, "Open with a specific [count] of [time spent], then one lesson for each [time spent].");
    let made = template::from_format(&conn, &profile, &run, 0).unwrap();
    assert_eq!(made.skeleton, "Open with a specific {count} of {time_spent}, then one lesson for each {time_spent}.");
    assert_eq!(made.slots.iter().map(|s| s.label.as_str()).collect::<Vec<_>>(), ["count", "time spent"]);
    assert_eq!(template::from_format(&conn, &profile, &run, 0).unwrap().id, made.id, "the second click uses the same template");
    assert_eq!(list_formats(&conn, &profile, true, FormatSort::Working).unwrap().len(), 1);
    assert!(template::from_format(&conn, &profile, &run, 7).is_err());

    let odd = store_run(&conn, &profile, "State [one {bold} claim, then the reason without a closing bracket");
    assert_eq!(template::from_format(&conn, &profile, &odd, 0).unwrap().skeleton, "{point}");
}

#[tokio::test]
async fn too_few_posts_is_an_answer_and_asks_no_model() {
    let (conn, profile) = db();
    capture(&conn, &profile, 1, "Rust taught our small team to ship without fear");
    let llm = ScriptedLlm::default();
    let outcome = run(&Mutex::new(conn), &profile, &llm, "rust").await.unwrap();
    assert_eq!(serde_json::to_value(outcome).unwrap(), serde_json::json!({ "kind": "too_few_posts", "found": 1 }));
    assert!(llm.requests.lock().unwrap().is_empty());
}
