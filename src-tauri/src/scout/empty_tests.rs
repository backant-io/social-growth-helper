use super::super::session::SessionSummary;
use super::*;

fn session(reason: &str, scanned: i64, scored: i64, filtered: FilterCounts) -> SessionSummary {
    SessionSummary { reason: reason.into(), scanned, scored, queued: 0, filtered, model: "m".into(), heuristic_scored: 0, format_candidates: 0, keywords: vec![], why: None }
}

fn scoring(best: f64) -> Scoring<'static> {
    Scoring { limit: 72.0, best, has_model: true, problem: None }
}

fn why(s: &SessionSummary, scoring: &Scoring) -> EmptyReason {
    explain(s, scoring).expect("a session without posts has a reason")
}

#[test]
fn each_end_of_an_empty_session_has_one_sentence() {
    let ends = ["killed", "stopped", "duration", "post_cap", "feed_exhausted", "keywords_checked", "browser_error", "logged_out", "challenge", "suspended", "locked"];
    let states = [(0, 0, FilterCounts::default()), (9, 0, FilterCounts { stale: 9, ..Default::default() }), (9, 0, FilterCounts::default()), (9, 9, FilterCounts::default())];
    for end in ends {
        for (scanned, scored, filtered) in &states {
            let message = why(&session(end, *scanned, *scored, filtered.clone()), &scoring(60.0)).message;
            assert!(message.ends_with('.') && !message.contains(". "), "{end}: {message}");
        }
    }
}

#[test]
fn a_session_that_found_posts_has_no_reason() {
    let mut s = session("duration", 9, 9, FilterCounts::default());
    s.queued = 1;
    assert_eq!(explain(&s, &scoring(90.0)), None);
}

#[test]
fn a_stop_by_x_comes_before_all_other_reasons() {
    let s = session("logged_out", 9, 9, FilterCounts { stale: 9, ..Default::default() });
    assert_eq!(why(&s, &scoring(60.0)), EmptyReason::new("Scout stopped because you are logged out of X.", NextStep::OpenX));
}

#[test]
fn the_most_frequent_filter_is_the_reason() {
    let s = session("post_cap", 40, 0, FilterCounts { promoted: 3, language: 30, seen: 7, ..Default::default() });
    assert_eq!(why(&s, &scoring(0.0)), EmptyReason::new("Scout skipped 30 of 40 posts because they are not in your languages.", NextStep::OpenPreferences));
    let known = session("feed_exhausted", 12, 0, FilterCounts { seen: 12, ..Default::default() });
    assert_eq!(why(&known, &scoring(0.0)).message, "Scout skipped 12 of 12 posts because you already know them.");
}

#[test]
fn a_stop_before_the_first_score_is_not_explained_by_the_filter() {
    let waiting = session("stopped", 8, 0, FilterCounts { promoted: 1, ..Default::default() });
    assert_eq!(why(&waiting, &scoring(0.0)).message, "Scout stopped before it could score a post.");
}

#[test]
fn a_near_miss_offers_a_limit_that_shows_the_best_post() {
    let s = session("duration", 40, 25, FilterCounts::default());
    let near = why(&s, &scoring(71.6));
    assert_eq!(near, EmptyReason::new("Scout found no good post, because the best of 25 has a score of 71 and your limit is 72.", NextStep::LowerLimit { limit: 70.0 }));
    assert_eq!(why(&s, &scoring(41.0)).next, NextStep::StartAgain, "a low limit would fill the queue with bad posts");
}

#[test]
fn a_missing_or_broken_model_is_named_before_the_limit() {
    let s = session("duration", 40, 25, FilterCounts::default());
    let broken = Scoring { problem: Some("Claude needs a new sign-in or API key."), ..scoring(60.0) };
    assert_eq!(why(&s, &broken), EmptyReason::new("Scout could not use the AI: Claude needs a new sign-in or API key.", NextStep::OpenModels));
    let none = Scoring { has_model: false, ..scoring(60.0) };
    assert_eq!(why(&s, &none).next, NextStep::OpenModels);
}
