use super::filter::FilterCounts;
use super::session::SessionSummary;
use crate::browser::health::BrowserState;
use serde::{Deserialize, Serialize};

const LOWEST_USEFUL_LIMIT: f64 = 50.0;
const LIMIT_STEP: f64 = 5.0;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum NextStep {
    OpenX,
    StartAgain,
    OpenModels,
    OpenPreferences,
    LowerLimit { limit: f64 },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EmptyReason {
    pub message: String,
    pub next: NextStep,
}

impl EmptyReason {
    fn new(message: impl Into<String>, next: NextStep) -> Self {
        Self { message: message.into(), next }
    }

    pub fn interrupted() -> Self {
        Self::new("The app closed before Scout found a post.", NextStep::StartAgain)
    }
}

pub struct Scoring<'a> {
    pub limit: f64,
    pub best: f64,
    pub has_model: bool,
    pub problem: Option<&'a str>,
}

fn stopped_by_x(reason: &str) -> Option<EmptyReason> {
    let message = match BrowserState::parse(reason)? {
        BrowserState::LoggedOut => "Scout stopped because you are logged out of X.",
        BrowserState::Challenge => "Scout stopped because X asks for a human check.",
        BrowserState::Suspended => "Scout stopped because X says that this account is suspended.",
        BrowserState::Locked => "Scout stopped because X says that this account is locked.",
        BrowserState::Closed | BrowserState::Crashed | BrowserState::Ready => return None,
    };
    Some(EmptyReason::new(message, NextStep::OpenX))
}

fn nothing_read(reason: &str) -> EmptyReason {
    match reason {
        "stopped" => EmptyReason::new("You stopped Scout before X showed a post.", NextStep::StartAgain),
        "keywords_checked" => EmptyReason::new("X has no new posts for these keywords.", NextStep::StartAgain),
        _ => EmptyReason::new("X did not show a post to Scout.", NextStep::OpenX),
    }
}

fn all_filtered(read: i64, f: &FilterCounts) -> EmptyReason {
    let causes = [
        (f.seen, "you already know them", NextStep::StartAgain),
        (f.stale, "they are too old for a good reply", NextStep::StartAgain),
        (f.language, "they are not in your languages", NextStep::OpenPreferences),
        (f.avoided, "you avoid their authors", NextStep::OpenPreferences),
        (f.reply_restricted, "their authors limit who can reply", NextStep::StartAgain),
        (f.no_views, "X did not show their view counts", NextStep::StartAgain),
        (f.promoted, "they are ads", NextStep::StartAgain),
        (f.own, "they are your own posts", NextStep::StartAgain),
        (f.sensitive, "X marks them as sensitive", NextStep::StartAgain),
        (f.invalid, "they have no text", NextStep::StartAgain),
    ];
    let is_each_post_filtered = i64::from(f.total()) >= read;
    let first_of_the_largest = causes.iter().rev().max_by_key(|(count, ..)| *count);
    let Some((count, cause, next)) = first_of_the_largest.filter(|_| is_each_post_filtered) else {
        return EmptyReason::new("Scout stopped before it could score a post.", NextStep::StartAgain);
    };
    EmptyReason::new(format!("Scout skipped {count} of {read} posts because {cause}."), *next)
}

fn below_the_limit(scored: i64, s: &Scoring) -> EmptyReason {
    if let Some(problem) = s.problem {
        return EmptyReason::new(format!("Scout could not use the AI: {problem}"), NextStep::OpenModels);
    }
    if !s.has_model {
        return EmptyReason::new("No AI model scores the posts, and the simple score found no good one.", NextStep::OpenModels);
    }
    let lower = (s.best / LIMIT_STEP).floor() * LIMIT_STEP;
    let next = if lower >= LOWEST_USEFUL_LIMIT { NextStep::LowerLimit { limit: lower } } else { NextStep::StartAgain };
    EmptyReason::new(format!("Scout found no good post, because the best of {scored} has a score of {:.0} and your limit is {:.0}.", s.best.floor(), s.limit), next)
}

pub fn explain(session: &SessionSummary, scoring: &Scoring) -> Option<EmptyReason> {
    if session.queued > 0 {
        return None;
    }
    if let Some(reason) = stopped_by_x(&session.reason) {
        return Some(reason);
    }
    Some(match (session.reason.as_str(), session.scanned, session.scored) {
        ("browser_error", ..) => EmptyReason::new("The browser of Scout stopped and did not start again.", NextStep::StartAgain),
        ("killed", ..) => EmptyReason::new("Everything was paused before Scout found a post.", NextStep::StartAgain),
        (reason, 0, _) => nothing_read(reason),
        (_, read, 0) => all_filtered(read, &session.filtered),
        (_, _, scored) => below_the_limit(scored, scoring),
    })
}

#[cfg(test)]
#[path = "empty_tests.rs"]
mod tests;
