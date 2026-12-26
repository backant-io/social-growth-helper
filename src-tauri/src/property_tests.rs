use crate::analytics::csv::to_csv;
use crate::analytics::sandbox::WidgetQueryResult;
use crate::creator::compose::parse_variants;
use crate::creator::queue::{spaced_thread_schedules, thread_wait_remaining};
use crate::drafts::bundle::ActionKind;
use crate::drafts::edit::text_problems;
use crate::drafts::repo::testutil::db;
use crate::learning::outcomes::parse_ts;
use crate::learning::textdiff::{tokens, word_diff};
use crate::publish::pacing::{self, PacingConfig};
use crate::scout::model::{Metrics, ScrapedPost};
use crate::scout::outlier::{evaluate_outlier, OutlierSignals};
use crate::scout::score::{apply_outlier_and_preferences, heuristic_score, Candidate};
use crate::storage::repo::Preferences;
use crate::style::bench::check_text_constraints;
use crate::style::{EmojiPolicy, HashtagPolicy};
use crate::util::{format_unix, new_id};
use proptest::collection::vec;
use proptest::prelude::*;

const NOW: i64 = 1_800_000_000;
const DAY: i64 = 86_400;

fn read_csv(text: &str) -> Vec<Vec<String>> {
    let mut rows = vec![vec![String::new()]];
    let mut chars = text.chars().peekable();
    let mut quoted = false;
    while let Some(c) = chars.next() {
        let row = rows.last_mut().unwrap();
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                chars.next();
                row.last_mut().unwrap().push('"');
            }
            '"' => quoted = !quoted,
            ',' if !quoted => row.push(String::new()),
            '\r' if !quoted && chars.peek() == Some(&'\n') => {
                chars.next();
                rows.push(vec![String::new()]);
            }
            other => row.last_mut().unwrap().push(other),
        }
    }
    rows
}

fn is_formula(cell: &str) -> bool {
    let is_number = cell.parse::<f64>().is_ok();
    cell.starts_with(['=', '+', '@', '\t', '\r']) || (cell.starts_with('-') && cell.len() > 1 && !is_number)
}

fn cell() -> impl Strategy<Value = serde_json::Value> {
    let text = prop_oneof!["[-=+@\t\r][A-Z0-9(),\"]{0,8}", "[a-z0-9 ,\"\r\n-]{0,12}", any::<String>()];
    prop_oneof![
        text.prop_map(Into::into),
        any::<i64>().prop_map(Into::into),
        (-1.0f64..1.0, -300i32..300).prop_map(|(digits, exponent)| (digits * 10f64.powi(exponent)).into()),
    ]
}

fn post_text() -> impl Strategy<Value = String> {
    vec((phrase(), prop_oneof![Just(" "), Just("\n"), Just("  ")]), 1..8).prop_map(|parts| parts.into_iter().flat_map(|(phrase, gap)| [phrase, gap.to_string()]).collect())
}

fn words() -> impl Strategy<Value = String> {
    vec(prop_oneof!["[a-c]", Just("#tag".to_string()), Just("B,".to_string())], 0..12).prop_map(|words| words.join(" "))
}

fn phrase() -> impl Strategy<Value = String> {
    "[a-cA-C]{1,3}( [a-cA-C]{1,3}){0,2}"
}

fn metrics() -> impl Strategy<Value = Metrics> {
    let count = || prop_oneof![0u64..60, 0u64..5_000_000];
    (count(), count(), count(), count(), count())
        .prop_map(|(replies, reposts, likes, bookmarks, views)| Metrics { replies, reposts, likes, bookmarks, views })
}

fn candidate(metrics: Metrics, age_minutes: i64, author_followers: Option<i64>, text: &str) -> Candidate {
    let outlier = evaluate_outlier(&OutlierSignals {
        metrics: &metrics,
        age_minutes,
        author_followers,
        author_verified: false,
        is_repost: false,
        has_media: false,
        text,
        has_context: false,
        is_reply: false,
        reply_authors: &[],
    });
    let post = ScrapedPost { id: Some("1".into()), handle: Some("ada".into()), text: text.into(), ..Default::default() };
    let velocity = metrics.likes as f64 / age_minutes.max(1) as f64;
    Candidate { post, metrics, age_minutes, velocity, author_followers, outlier, image: None }
}

proptest! {
    #[test]
    fn an_exported_table_opens_with_the_same_cells_and_no_formula(rows in vec(vec(cell(), 3), 1..4)) {
        let columns = vec!["a".to_string(), "b".to_string(), "c".to_string()];
        let result = WidgetQueryResult {
            rows: rows.iter().map(|row| columns.iter().cloned().zip(row.iter().cloned()).collect()).collect(),
            row_count: rows.len(),
            columns,
            truncated: false,
            window_days: 7,
            covers: None,
            executed_view: String::new(),
        };
        let opened = read_csv(&to_csv(&result));
        prop_assert_eq!(opened.len(), rows.len() + 1);
        for (shown, original) in opened[1..].iter().flatten().zip(rows.iter().flatten()) {
            if let Some(original) = original.as_str() {
                prop_assert!(!is_formula(shown), "{:?} runs as a formula", shown);
                prop_assert!(shown == original || shown.strip_prefix('\'') == Some(original), "{:?} became {:?}", original, shown);
            } else {
                prop_assert_eq!(shown.parse::<f64>().ok(), original.as_f64());
            }
        }
    }

    #[test]
    fn the_word_changes_turn_the_original_into_the_edit(original in words(), edited in words()) {
        let diff = word_diff(&original, &edited);
        let sorted = |mut words: Vec<String>| { words.sort(); words };
        let before = sorted([tokens(&original), diff.added.concat()].concat());
        let after = sorted([tokens(&edited), diff.removed.concat()].concat());
        prop_assert_eq!(before, after);
        if tokens(&original) == tokens(&edited) {
            prop_assert!(diff.added.is_empty() && diff.removed.is_empty());
        }
    }

    #[test]
    fn a_suggested_post_always_passes_the_check_before_publishing(
        texts in vec(post_text(), 1..6),
        banned in vec(phrase(), 0..3),
        max_chars in 1usize..60,
    ) {
        let variants: Vec<_> = texts.iter().map(|text| serde_json::json!({ "text": text })).collect();
        let reply = serde_json::json!({ "variants": variants }).to_string();
        for post in parse_variants(&reply, max_chars, &banned).unwrap_or_default() {
            prop_assert_eq!(text_problems(&post, max_chars, &banned, &[]), Vec::<String>::new());
        }
    }

    #[test]
    fn a_suggested_reply_has_no_phrase_that_the_check_before_publishing_refuses(text in post_text(), banned in vec(phrase(), 0..3)) {
        let check = check_text_constraints(&text, &banned, 280, EmojiPolicy::Minimal, HashtagPolicy::None);
        prop_assert_eq!(check.passed, text_problems(&text, 280, &banned, &[]).is_empty());
    }

    #[test]
    fn a_thread_part_is_ready_exactly_at_its_scheduled_time(start in 0i64..4_000_000_000, count in 1usize..10, delay in 1u32..86_400) {
        let slots = spaced_thread_schedules(start, count, delay);
        prop_assert_eq!(slots.len(), count);
        prop_assert_eq!(&slots[0], &None);
        let mut previous = format_unix(start);
        for slot in slots.into_iter().skip(1) {
            let slot = slot.unwrap();
            let due = parse_ts(&slot).unwrap();
            prop_assert_eq!(thread_wait_remaining(Some(&previous), due, delay), 0);
            prop_assert_eq!(thread_wait_remaining(Some(&previous), due - 1, delay), 1);
            previous = slot;
        }
    }

    #[test]
    fn scores_stay_between_0_and_100_and_a_preferred_author_never_loses(
        metrics in metrics(),
        age in 0i64..3_000,
        followers in proptest::option::of(0i64..10_000_000),
        text in "(giveaway|reply with|how do you)? ?[a-z ]{0,20}[?]?( #a #b #c)?",
    ) {
        let post = candidate(metrics, age, followers, &text);
        let neutral = Preferences::default();
        let preferred = Preferences { prefer_accounts: vec!["ADA".into()], ..Default::default() };
        let base = heuristic_score(&post, &neutral);
        let plain = apply_outlier_and_preferences(base.clone(), &post, &neutral).score;
        let liked = apply_outlier_and_preferences(base.clone(), &post, &preferred).score;
        for score in [post.outlier.outlier_score, base.score, plain, liked] {
            prop_assert!((0.0..=100.0).contains(&score), "score {}", score);
        }
        prop_assert!(liked > plain || plain == 100.0);
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    #[test]
    fn pacing_never_allows_more_than_the_limit_in_any_24_hours(
        cap in 1u32..5,
        min_gap_sec in 0u32..3_600,
        waits in vec(prop_oneof![0i64..7_200, 0i64..DAY], 1..30),
    ) {
        let (conn, profile) = db();
        pacing::set(&conn, &PacingConfig { enabled: true, reply: cap, min_gap_sec, ..Default::default() }).unwrap();
        let mut now = NOW;
        let mut sent: Vec<i64> = vec![];
        for wait in waits {
            now += wait;
            let recent = sent.iter().filter(|at| now - **at <= DAY).count();
            let is_too_soon = min_gap_sec > 0 && sent.last().is_some_and(|last| now - last <= i64::from(min_gap_sec));
            let is_allowed = pacing::check(&conn, &profile, ActionKind::Reply, now).unwrap().is_ok();
            prop_assert_eq!(is_allowed, recent < cap as usize && !is_too_soon);
            if is_allowed {
                sent.push(now);
                conn.execute(
                    "INSERT INTO action_events (id, profile_id, platform_post_id, action, source, ok, created_at) VALUES (?1, ?2, 'p', 'reply', 'publish', 1, ?3)",
                    rusqlite::params![new_id(), profile, format_unix(now)],
                )
                .unwrap();
            }
        }
    }
}
