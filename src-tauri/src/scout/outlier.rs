//! Outlier & breakout virality scoring for Scout and Creators.
//!
//! Combines X recommendation mechanics (heavy bookmark/repost/reply weighting, early-wave reply
//! headroom, small-account over-performance relative to follower count) with feed-visible signals
//! (engagement per 1k views, save ratio, share ratio) when follower counts are unavailable.

use super::model::Metrics;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone)]
pub struct OutlierSignals<'a> {
    pub metrics: &'a Metrics,
    pub age_minutes: i64,
    pub author_followers: Option<i64>,
    pub author_verified: bool,
    pub is_repost: bool,
    pub has_media: bool,
    pub text: &'a str,
    pub has_context: bool,
    pub is_reply: bool,
    /// Handles of the replies read on the post's status page, in page order; empty when it was not opened.
    pub reply_authors: &'a [String],
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct OutlierReport {
    /// 0..=100 score representing how strongly this post over-performs & invites high-leverage replies.
    pub outlier_score: f64,
    /// Machine-readable tags: `breakout`, `small_account`, `early_wave`, `high_saves`,
    /// `high_shares`, `high_view_efficiency`, `conversation_starter`.
    pub breakout_flags: Vec<String>,
    pub engagement: f64,
    pub reach_multiple: Option<f64>,
    pub views_multiple: Option<f64>,
    pub engagement_per_1k_views: Option<f64>,
    pub bookmark_ratio: f64,
    pub share_ratio: f64,
    /// 0..=1 estimate of whether an early reply can still earn visibility near the top.
    pub reply_headroom: f64,
    /// Short, factual explanation grounded strictly in observed metrics.
    pub why: String,
    /// The text asks for engagement ("reply with", "like if", "drop your", ...).
    #[serde(default)]
    pub bait: bool,
    /// Three or more hashtags — stuffing proxy shared with Research/Compose.
    #[serde(default)]
    pub hashtag_stuffing: bool,
    /// Format trait only: link posts earn fewer replies, but links are never penalized.
    #[serde(default)]
    pub has_url: bool,
}

/// Research §3.1 deterministic deltas, applied on top of the metric score.
pub const BAIT_PENALTY: f64 = 15.0;
pub const HASHTAG_STUFFING_PENALTY: f64 = 5.0;
pub const HASHTAG_STUFFING_MIN: usize = 3;
pub const SMALL_ORIGINAL_BONUS: f64 = 5.0;
pub const SMALL_ORIGINAL_MAX_FOLLOWERS: i64 = 10_000;
pub const REPLY_CONCENTRATION_PENALTY: f64 = 5.0;

/// Same engagement-ask phrases as Research (`research/mod.rs` `BAIT`) and Compose (`composeQuality.ts`).
const BAIT: &[&str] = &[
    "reply yes",
    "reply with",
    "comment yes",
    "comment below",
    "drop your",
    "rt if",
    "retweet if",
    "like if",
    "like this if",
    "follow me",
    "follow for",
    "tag a friend",
    "tag someone",
    "for the link",
    "and i'll send",
    "and i'll dm",
];

/// Engagement-ask patterns; replying under bait threads helps nobody.
pub fn is_engagement_bait(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    BAIT.iter().any(|p| lower.contains(p))
}

/// Count of `#tag` tokens (same rule as Research/Compose).
pub fn hashtag_count(text: &str) -> usize {
    text.split_whitespace().filter(|w| w.starts_with('#') && w.len() > 1).count()
}

pub fn is_hashtag_stuffing(text: &str) -> bool {
    hashtag_count(text) >= HASHTAG_STUFFING_MIN
}

pub fn has_url(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.contains("http://") || lower.contains("https://") || lower.split_whitespace().any(|w| w.contains('.') && ["t.co/", ".com/", ".io/", ".dev/"].iter().any(|d| w.contains(d)))
}

/// A pod proxy: the top 3 handles wrote more than half of 10 or more replies.
pub fn replies_are_concentrated(authors: &[String]) -> bool {
    if authors.len() < 10 {
        return false;
    }
    let mut counts: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for a in authors {
        *counts.entry(a.to_ascii_lowercase()).or_default() += 1;
    }
    let mut top: Vec<usize> = counts.into_values().collect();
    top.sort_unstable_by(|a, b| b.cmp(a));
    top.iter().take(3).sum::<usize>() * 2 > authors.len()
}

/// Reply weight in `weighted_engagement`.
///
/// Research / What worked use `5.0 * replies`. Scout outlier stepped `1.5 → 3.0` with velocity;
/// this finishes the Research match (`3.0 → 5.0`) so conversation outranks like/repost farms in
/// outlier ranking without retuning likes, `REPOST_WEIGHT`, or `BOOKMARK_WEIGHT`.
pub const REPLY_WEIGHT: f64 = 5.0;

/// Bookmark / save weight in `weighted_engagement`.
///
/// Research / What worked use `3.5 * bookmarks`. Scout kept `2.5`, which undervalued save intent
/// relative to likes. This step (`2.5 → 3.5`) matches Research saves without retuning likes,
/// `REPOST_WEIGHT`, or the reply coeff.
pub const BOOKMARK_WEIGHT: f64 = 3.5;

/// Like weight in `weighted_engagement`.
///
/// Research / What worked / X / Scout velocity treat likes as weak (`0.7` / `~0.708`). Outlier
/// kept `1.0`, which overvalued like-farms versus save/reply depth. This demotion (`1.0 → 0.7`)
/// matches Research without retuning `REPOST_WEIGHT`, `REPLY_WEIGHT`, or `BOOKMARK_WEIGHT`.
pub const LIKE_WEIGHT: f64 = 0.7;

/// Repost weight in `weighted_engagement`.
///
/// Research / What worked / X treat reposts at `1.0` (same unit as Research `Sample.weighted`).
/// Outlier kept `2.0`, which over-weighted repost farms vs conversation and saves. This demotion
/// (`2.0 → 1.0`) finishes Research coeff parity on outlier without retuning likes, replies, or
/// bookmarks.
pub const REPOST_WEIGHT: f64 = 1.0;

/// Weighted engagement: replies and saves beat likes; reposts still count at Research parity.
pub fn weighted_engagement(m: &Metrics) -> f64 {
    LIKE_WEIGHT * m.likes as f64
        + REPOST_WEIGHT * m.reposts as f64
        + REPLY_WEIGHT * m.replies as f64
        + BOOKMARK_WEIGHT * m.bookmarks as f64
}

pub fn has_open_loop_cue(text: &str) -> bool {
    let lower = text.to_lowercase();
    text.contains('?')
        || lower.contains("how do you")
        || lower.contains("what's your")
        || lower.contains("whats your")
        || lower.contains("unpopular opinion")
        || lower.contains("hot take")
        || lower.contains("change my mind")
        || lower.contains("lesson")
        || lower.contains("framework")
}

fn looks_like_ratio_or_giveaway(m: &Metrics, text: &str) -> bool {
    let lower = text.to_lowercase();
    let giveaway = lower.contains("drop a") && (lower.contains("comment") || lower.contains("dm") || lower.contains("send you"))
        || lower.contains("like and rt")
        || lower.contains("giveaway");
    let ratioed = m.replies >= 25 && m.replies > m.likes.saturating_mul(2) && m.bookmarks <= m.likes / 20;
    giveaway || ratioed
}

pub fn evaluate_outlier(sig: &OutlierSignals<'_>) -> OutlierReport {
    let m = sig.metrics;
    let engagement = weighted_engagement(m);
    let age = sig.age_minutes.max(1);

    let followers = sig.author_followers.filter(|&f| f > 0);
    let reach_multiple = followers.map(|f| engagement / (f.max(200) as f64));
    let views_multiple = followers.and_then(|f| (m.views > 0).then(|| m.views as f64 / (f.max(200) as f64)));
    let engagement_per_1k_views = (m.views >= 100).then(|| engagement / (m.views as f64 / 1_000.0));

    let bookmark_ratio = if m.likes >= 5 { m.bookmarks as f64 / m.likes as f64 } else { 0.0 };
    let share_ratio = if m.likes >= 5 { m.reposts as f64 / m.likes as f64 } else { 0.0 };

    // Reply headroom: high when fresh and not buried under hundreds of replies.
    let age_factor: f64 = if age <= 45 {
        1.0
    } else if age <= 120 {
        0.8
    } else if age <= 240 {
        0.5
    } else {
        0.25
    };
    let reply_crowding: f64 = if m.replies <= 15 {
        1.0
    } else if m.replies <= 45 {
        0.8
    } else if m.replies <= 120 {
        0.45
    } else {
        0.15
    };
    let reply_headroom = ((age_factor * 0.55 + reply_crowding * 0.45) * 100.0).round() / 100.0;

    // 1. Follower-normalized breakout component (0..42 when followers known).
    let follower_pts = match (followers, reach_multiple, views_multiple) {
        (Some(f), Some(rm), vm) => {
            let reach_score = (rm / 0.35).min(1.0) * 26.0;
            let view_score = vm.map(|v| (v / 2.5).min(1.0) * 10.0).unwrap_or(0.0);
            let small_account_bonus = if f <= 50_000 && rm >= 0.12 { 6.0 } else { 0.0 };
            reach_score + view_score + small_account_bonus
        }
        _ => 0.0,
    };

    // 2. View efficiency + depth signals (saves & shares per 1k views / likes).
    let view_eff_pts = engagement_per_1k_views
        .map(|epk| (epk / 45.0).min(1.0) * 26.0)
        .unwrap_or_else(|| ((engagement + 1.0).log10() * 8.0).min(20.0));
    let save_pts = if m.bookmarks >= 5 { (bookmark_ratio / 0.25).min(1.0) * 18.0 } else { 0.0 };
    let share_pts = if m.reposts >= 5 { (share_ratio / 0.25).min(1.0) * 12.0 } else { 0.0 };

    // 3. Velocity & reply headroom (0..28).
    let vel_per_min = engagement / (age.max(5) as f64);
    let vel_pts = ((vel_per_min + 1.0).log10() * 14.0).min(18.0);
    let headroom_pts = reply_headroom * 12.0;

    // 4. Content cues & context.
    let cue_pts = if has_open_loop_cue(sig.text) { 6.0 } else { 0.0 }
        + if sig.has_media { 3.0 } else { 0.0 }
        + if sig.has_context { 2.0 } else { 0.0 };

    // Combine: when follower count is missing, redistribute weight cleanly across view efficiency & depth
    // so feed-only outlier detection stays well-calibrated in 0..100.
    let mut raw = if followers.is_some() {
        follower_pts + view_eff_pts * 0.7 + save_pts + share_pts + vel_pts * 0.7 + headroom_pts + cue_pts
    } else {
        view_eff_pts * 1.35 + save_pts * 1.15 + share_pts + vel_pts + headroom_pts + cue_pts
    };

    // Dampen noisy signals: reposts in feed, tiny engagement, or ratio/giveaway spam.
    if engagement < 10.0 {
        raw *= 0.45;
    } else if engagement < 25.0 && age > 60 {
        raw *= 0.7;
    }
    if sig.is_repost {
        raw -= 6.0;
    }
    if looks_like_ratio_or_giveaway(m, sig.text) {
        raw -= 28.0;
    }
    let bait = is_engagement_bait(sig.text);
    if bait {
        raw -= BAIT_PENALTY;
    }
    let hashtag_stuffing = is_hashtag_stuffing(sig.text);
    if hashtag_stuffing {
        raw -= HASHTAG_STUFFING_PENALTY;
    }
    if !sig.is_reply && !sig.is_repost && sig.author_followers.is_some_and(|f| f > 0 && f <= SMALL_ORIGINAL_MAX_FOLLOWERS) {
        raw += SMALL_ORIGINAL_BONUS;
    }
    if replies_are_concentrated(sig.reply_authors) {
        raw -= REPLY_CONCENTRATION_PENALTY;
    }

    let outlier_score = (raw.clamp(0.0, 100.0) * 10.0).round() / 10.0;

    let mut flags = Vec::new();
    let is_small_breakout = followers.is_some_and(|f| f <= 50_000) && reach_multiple.is_some_and(|rm| rm >= 0.15) && engagement >= 25.0;
    if is_small_breakout {
        flags.push("small_account".into());
    }
    if outlier_score >= 68.0 {
        flags.push("breakout".into());
    }
    if age <= 90 && m.replies <= 35 && engagement >= 15.0 {
        flags.push("early_wave".into());
    }
    if m.bookmarks >= 8 && bookmark_ratio >= 0.15 {
        flags.push("high_saves".into());
    }
    if m.reposts >= 8 && share_ratio >= 0.15 {
        flags.push("high_shares".into());
    }
    if engagement_per_1k_views.is_some_and(|epk| epk >= 28.0) && m.views >= 200 {
        flags.push("high_view_efficiency".into());
    }
    if has_open_loop_cue(sig.text) && reply_headroom >= 0.6 {
        flags.push("conversation_starter".into());
    }

    let why = build_why(sig, engagement, reach_multiple, views_multiple, engagement_per_1k_views, bookmark_ratio);

    OutlierReport {
        outlier_score,
        breakout_flags: flags,
        engagement: (engagement * 10.0).round() / 10.0,
        reach_multiple,
        views_multiple,
        engagement_per_1k_views,
        bookmark_ratio,
        share_ratio,
        reply_headroom,
        why,
        bait,
        hashtag_stuffing,
        has_url: has_url(sig.text),
    }
}

fn build_why(
    sig: &OutlierSignals<'_>,
    engagement: f64,
    reach_multiple: Option<f64>,
    views_multiple: Option<f64>,
    epk: Option<f64>,
    bookmark_ratio: f64,
) -> String {
    let m = sig.metrics;
    let mut parts = Vec::new();
    if let (Some(f), Some(rm)) = (sig.author_followers.filter(|&x| x > 0), reach_multiple) {
        if let Some(vm) = views_multiple {
            parts.push(format!("{} views on {} followers ({:.1}x views, {:.0}% engagement reach)", m.views, f, vm, rm * 100.0));
        } else {
            parts.push(format!("{:.0} weighted engagement on {} followers ({:.0}% reach)", engagement, f, rm * 100.0));
        }
    } else if let Some(rate) = epk {
        parts.push(format!("{:.1} weighted eng per 1K views ({} views)", rate, m.views));
    } else {
        parts.push(format!("{:.0} weighted engagement ({} likes, {} replies)", engagement, m.likes, m.replies));
    }

    if m.bookmarks >= 8 && bookmark_ratio >= 0.15 {
        parts.push(format!("{} bookmarks ({:.0}% save-to-like)", m.bookmarks, bookmark_ratio * 100.0));
    }
    if sig.age_minutes <= 90 && m.replies <= 35 {
        parts.push(format!("early wave ({}m old, {} replies)", sig.age_minutes.max(1), m.replies));
    } else if m.replies > 120 {
        parts.push(format!("crowded thread ({} replies)", m.replies));
    }
    parts.join("; ") + "."
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_account_breakout_beats_large_account_routine_post() {
        let small = evaluate_outlier(&OutlierSignals {
            metrics: &Metrics { likes: 110, reposts: 22, replies: 14, bookmarks: 35, views: 3_200 },
            age_minutes: 35,
            author_followers: Some(700),
            author_verified: false,
            is_repost: false,
            has_media: false,
            text: "How do you decide when to split a monolith?",
            has_context: false,
            is_reply: false,
            reply_authors: &[],
        });
        let big = evaluate_outlier(&OutlierSignals {
            metrics: &Metrics { likes: 400, reposts: 20, replies: 190, bookmarks: 15, views: 95_000 },
            age_minutes: 300,
            author_followers: Some(500_000),
            author_verified: true,
            is_repost: false,
            has_media: false,
            text: "Shipped a small update today.",
            has_context: false,
            is_reply: false,
            reply_authors: &[],
        });

        assert!(small.outlier_score > big.outlier_score + 20.0, "small={} big={}", small.outlier_score, big.outlier_score);
        assert!(small.breakout_flags.contains(&"small_account".to_string()));
        assert!(small.breakout_flags.contains(&"breakout".to_string()));
        assert!(small.breakout_flags.contains(&"early_wave".to_string()));
        assert!(small.breakout_flags.contains(&"high_saves".to_string()));
        assert!(small.why.contains("700 followers"));
    }

    #[test]
    fn unknown_followers_relies_on_view_efficiency_and_never_invents_followers() {
        let rep = evaluate_outlier(&OutlierSignals {
            metrics: &Metrics { likes: 80, reposts: 16, replies: 10, bookmarks: 28, views: 3_500 },
            age_minutes: 40,
            author_followers: None,
            author_verified: false,
            is_repost: false,
            has_media: true,
            text: "Why local-first tools feel twice as fast?",
            has_context: false,
            is_reply: false,
            reply_authors: &[],
        });
        assert!(rep.outlier_score >= 68.0, "score={}", rep.outlier_score);
        assert!(rep.breakout_flags.contains(&"high_view_efficiency".to_string()));
        assert!(rep.breakout_flags.contains(&"high_saves".to_string()));
        assert!(rep.reach_multiple.is_none());
        assert!(!rep.why.contains("followers"));
    }

    #[test]
    fn ratioed_or_giveaway_spam_is_penalized() {
        let spam = evaluate_outlier(&OutlierSignals {
            metrics: &Metrics { likes: 12, reposts: 1, replies: 90, bookmarks: 0, views: 5_000 },
            age_minutes: 30,
            author_followers: Some(1_000),
            author_verified: false,
            is_repost: false,
            has_media: false,
            text: "Drop a comment and I'll DM you my checklist!",
            has_context: false,
            is_reply: false,
            reply_authors: &[],
        });
        assert!(spam.outlier_score < 45.0, "spam score={}", spam.outlier_score);
    }

    const MID: Metrics = Metrics { likes: 120, reposts: 12, replies: 10, bookmarks: 10, views: 6_000 };

    fn mid(text: &str, followers: Option<i64>, is_reply: bool, is_repost: bool, reply_authors: &[String]) -> OutlierReport {
        evaluate_outlier(&OutlierSignals {
            metrics: &MID,
            age_minutes: 60,
            author_followers: followers,
            author_verified: false,
            is_repost,
            has_media: false,
            text,
            has_context: false,
            is_reply,
            reply_authors,
        })
    }

    fn delta(a: &OutlierReport, b: &OutlierReport) -> f64 {
        ((a.outlier_score - b.outlier_score) * 10.0).round() / 10.0
    }

    #[test]
    fn engagement_bait_costs_exactly_fifteen_points() {
        let plain = mid("Shipped the new parser today", Some(50_000), false, false, &[]);
        assert!(plain.outlier_score > 20.0 && plain.outlier_score < 80.0, "baseline stays unclamped: {}", plain.outlier_score);
        for bait in [
            "Shipped the new parser today. Reply with your stack",
            "Shipped the new parser today, RT if you agree",
            "Shipped the new parser today. Like if you use Rust",
            "Shipped the new parser today, comment PARSER for the link",
            "Shipped the new parser today. Comment below and I'll send it",
            "Shipped the new parser today. Drop your repo",
            "Shipped the new parser today. Follow me for more",
            "Shipped the new parser today. Reply yes if you want it",
            // Phrases Research/Compose already flag that Scout's old regex missed:
            "Shipped the new parser today. Comment yes",
            "Shipped the new parser today. Comment below",
            "Shipped the new parser today. Retweet if you agree",
            "Shipped the new parser today. Like this if you ship",
            "Shipped the new parser today. Follow for more tips",
            "Shipped the new parser today. Tag a friend who needs this",
            "Shipped the new parser today. Tag someone on your team",
            "Shipped the new parser today and I'll send the gist",
            "Shipped the new parser today and I'll dm the link",
        ] {
            let r = mid(bait, Some(50_000), false, false, &[]);
            assert!(r.bait, "{bait}");
            assert!(!r.hashtag_stuffing, "{bait}");
            assert_eq!(delta(&plain, &r), BAIT_PENALTY, "{bait}");
        }
        for clean in ["Replying to your thread now", "Followed the docs", "Like it or not, tests matter", "Commenting on PRs is a skill"] {
            assert!(!is_engagement_bait(clean), "{clean}");
        }
    }

    #[test]
    fn three_or_more_hashtags_cost_exactly_five_points() {
        let plain = mid("Shipped the new parser today", Some(50_000), false, false, &[]);
        let one = mid("Shipped the new parser today #rust", Some(50_000), false, false, &[]);
        let two = mid("Shipped the new parser today #rust #tauri", Some(50_000), false, false, &[]);
        let three = mid("Shipped the new parser today #rust #tauri #localfirst", Some(50_000), false, false, &[]);
        assert!(!one.hashtag_stuffing && !two.hashtag_stuffing);
        assert_eq!(delta(&plain, &one), 0.0);
        assert_eq!(delta(&plain, &two), 0.0);
        assert!(three.hashtag_stuffing);
        assert!(!three.bait);
        assert_eq!(delta(&plain, &three), HASHTAG_STUFFING_PENALTY);
        assert_eq!(hashtag_count("#a #b #c"), 3);
        assert!(!is_hashtag_stuffing("# alone #x"));
    }

    #[test]
    fn small_account_originals_get_five_points_and_replies_or_reposts_do_not() {
        let text = "Shipped the new parser today";
        let big = mid(text, Some(10_001), false, false, &[]);
        let small = mid(text, Some(10_000), false, false, &[]);
        let small_reply = mid(text, Some(10_000), true, false, &[]);
        let unknown = mid(text, None, false, false, &[]);
        // Follower count changes the reach terms too, so compare against the same follower count without the bonus.
        assert_eq!(delta(&small, &small_reply), SMALL_ORIGINAL_BONUS);
        let small_repost = mid(text, Some(10_000), false, true, &[]);
        let big_repost = mid(text, Some(10_001), false, true, &[]);
        assert_eq!(delta(&small, &small_repost), SMALL_ORIGINAL_BONUS + 6.0, "repost loses the bonus and takes its own -6");
        assert!(delta(&small, &big) >= SMALL_ORIGINAL_BONUS, "small={} big={}", small.outlier_score, big.outlier_score);
        assert!((delta(&small_repost, &big_repost)).abs() < SMALL_ORIGINAL_BONUS);
        assert!(unknown.outlier_score > 0.0);
    }

    #[test]
    fn concentrated_replies_cost_five_points_only_with_ten_or_more() {
        let h = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let pod = h(&["a", "b", "c", "a", "b", "c", "x", "y", "z", "a"]);
        let spread = h(&["a", "b", "c", "d", "e", "f", "g", "h", "i", "a"]);
        let few = h(&["a", "a", "a", "a"]);
        assert!(replies_are_concentrated(&pod));
        assert!(!replies_are_concentrated(&spread));
        assert!(!replies_are_concentrated(&few), "fewer than 10 replies is not evidence");
        let text = "Shipped the new parser today";
        let base = mid(text, Some(50_000), false, false, &[]);
        assert_eq!(delta(&base, &mid(text, Some(50_000), false, false, &pod)), REPLY_CONCENTRATION_PENALTY);
        assert_eq!(delta(&base, &mid(text, Some(50_000), false, false, &spread)), 0.0);
    }

    #[test]
    fn links_are_marked_but_never_penalized() {
        let plain = mid("Shipped the new parser today", Some(50_000), false, false, &[]);
        let link = mid("Shipped the new parser today https://t.co/abc", Some(50_000), false, false, &[]);
        assert!(link.has_url && !plain.has_url);
        assert_eq!(link.outlier_score, plain.outlier_score);
    }

    #[test]
    fn reply_weight_matches_research() {
        assert!((REPLY_WEIGHT - 5.0).abs() < 1e-9);
        // likes=10, replies=10 → replies contribute 50; likes at 0.7 → 7; total 57.
        let m = Metrics { likes: 10, reposts: 0, replies: 10, bookmarks: 0, views: 1_000 };
        assert!((weighted_engagement(&m) - 57.0).abs() < 1e-9);
        // Prior halfway step used reply 3.0 → likes 7 + replies 30 = 37.
        let halfway = LIKE_WEIGHT * m.likes as f64 + 3.0 * m.replies as f64;
        assert!(weighted_engagement(&m) > halfway + 15.0);
    }

    #[test]
    fn reply_heavy_posts_outrank_like_heavy_more_than_before() {
        let reply_heavy = Metrics { likes: 10, reposts: 2, replies: 20, bookmarks: 4, views: 4_000 };
        let like_heavy = Metrics { likes: 40, reposts: 2, replies: 4, bookmarks: 4, views: 4_000 };
        let reply_eng = weighted_engagement(&reply_heavy);
        let like_eng = weighted_engagement(&like_heavy);
        // At like 0.7 + repost 1.0 + reply 5.0 + bookmark 3.5:
        // reply_heavy = 7 + 2 + 100 + 14 = 123; like_heavy = 28 + 2 + 20 + 14 = 64.
        assert!(reply_eng > like_eng + 40.0, "reply={reply_eng} like={like_eng}");
        // Old 1.0 like / 2.0 repost / 1.5 reply / 2.5 bookmark: reply=10+4+30+10=54 vs like=40+4+6+10=60 (like wins).
        let old_reply = reply_heavy.likes as f64
            + 2.0 * reply_heavy.reposts as f64
            + 1.5 * reply_heavy.replies as f64
            + 2.5 * reply_heavy.bookmarks as f64;
        let old_like = like_heavy.likes as f64
            + 2.0 * like_heavy.reposts as f64
            + 1.5 * like_heavy.replies as f64
            + 2.5 * like_heavy.bookmarks as f64;
        assert!(old_like > old_reply, "fixture assumes old formula preferred likes");
        assert!(reply_eng > like_eng, "new formula prefers replies");
    }

    #[test]
    fn bookmark_weight_matches_research_saves() {
        assert!((BOOKMARK_WEIGHT - 3.5).abs() < 1e-9);
        // likes=10, bookmarks=10 → saves contribute 35; likes at 0.7 → 7; total 42.
        let m = Metrics { likes: 10, reposts: 0, replies: 0, bookmarks: 10, views: 1_000 };
        assert!((weighted_engagement(&m) - 42.0).abs() < 1e-9);
        let old_style = m.likes as f64 + 2.5 * m.bookmarks as f64;
        assert!(weighted_engagement(&m) > old_style + 5.0);
    }

    #[test]
    fn save_heavy_posts_outrank_like_heavy_more_than_before() {
        let save_heavy = Metrics { likes: 10, reposts: 0, replies: 0, bookmarks: 12, views: 4_000 };
        let like_heavy = Metrics { likes: 40, reposts: 0, replies: 0, bookmarks: 2, views: 4_000 };
        let save_eng = weighted_engagement(&save_heavy);
        let like_eng = weighted_engagement(&like_heavy);
        // At like 0.7 + bookmark 3.5: save = 7 + 42 = 49; like = 28 + 7 = 35.
        assert!(save_eng > like_eng, "save={save_eng} like={like_eng}");
        // Old 1.0 like / 2.5 bookmark: save=10+30=40 vs like=40+5=45 (like wins).
        let old_save = save_heavy.likes as f64 + 2.5 * save_heavy.bookmarks as f64;
        let old_like = like_heavy.likes as f64 + 2.5 * like_heavy.bookmarks as f64;
        assert!(old_like > old_save, "fixture assumes old formula preferred likes");
        assert!(save_eng > like_eng, "new formula prefers saves");
    }

    #[test]
    fn like_weight_matches_research_weak_likes() {
        assert!((LIKE_WEIGHT - 0.7).abs() < 1e-9);
        // likes=10 alone → 7.0 (was 10.0 at 1.0).
        let m = Metrics { likes: 10, reposts: 0, replies: 0, bookmarks: 0, views: 1_000 };
        assert!((weighted_engagement(&m) - 7.0).abs() < 1e-9);
        assert!(weighted_engagement(&m) < m.likes as f64);
    }

    #[test]
    fn demoted_likes_widen_save_and_reply_advantage() {
        let like_only = Metrics { likes: 100, reposts: 0, replies: 0, bookmarks: 0, views: 4_000 };
        let save_lean = Metrics { likes: 20, reposts: 0, replies: 0, bookmarks: 20, views: 4_000 };
        let reply_lean = Metrics { likes: 20, reposts: 0, replies: 20, bookmarks: 0, views: 4_000 };
        let like_eng = weighted_engagement(&like_only);
        let save_eng = weighted_engagement(&save_lean);
        let reply_eng = weighted_engagement(&reply_lean);
        // like_only = 70; save_lean = 14 + 70 = 84; reply_lean = 14 + 100 = 114.
        assert!((like_eng - 70.0).abs() < 1e-9);
        assert!(save_eng > like_eng, "save={save_eng} like={like_eng}");
        assert!(reply_eng > like_eng, "reply={reply_eng} like={like_eng}");
        // Old 1.0 likes at halfway reply 3.0: like_only=100 beat save=20+70=90 and reply=20+60=80.
        let before = |m: &Metrics| weighted_engagement(m) + (1.0 - LIKE_WEIGHT) * m.likes as f64 - (REPLY_WEIGHT - 3.0) * m.replies as f64;
        assert!(before(&like_only) > before(&save_lean), "full-weight likes must outrank saves");
        assert!(before(&like_only) > before(&reply_lean), "full-weight likes must outrank replies");
    }

    #[test]
    fn repost_weight_matches_research() {
        assert!((REPOST_WEIGHT - 1.0).abs() < 1e-9);
        // likes=10, reposts=10 → likes 7 + reposts 10 = 17 (was 27 at repost 2.0).
        let m = Metrics { likes: 10, reposts: 10, replies: 0, bookmarks: 0, views: 1_000 };
        assert!((weighted_engagement(&m) - 17.0).abs() < 1e-9);
        let old_style = LIKE_WEIGHT * m.likes as f64 + 2.0 * m.reposts as f64;
        assert!(old_style - weighted_engagement(&m) > 9.0);
    }

    #[test]
    fn reply_heavy_posts_outrank_repost_heavy_more_than_before() {
        let reply_heavy = Metrics { likes: 10, reposts: 2, replies: 20, bookmarks: 4, views: 4_000 };
        let repost_heavy = Metrics { likes: 10, reposts: 40, replies: 2, bookmarks: 4, views: 4_000 };
        let reply_eng = weighted_engagement(&reply_heavy);
        let repost_eng = weighted_engagement(&repost_heavy);
        // reply = 7+2+100+14 = 123; repost = 7+40+10+14 = 71.
        assert!(reply_eng > repost_eng + 40.0, "reply={reply_eng} repost={repost_eng}");
        let old_reply = reply_heavy.likes as f64
            + 2.0 * reply_heavy.reposts as f64
            + 1.5 * reply_heavy.replies as f64
            + 2.5 * reply_heavy.bookmarks as f64;
        let old_repost = repost_heavy.likes as f64
            + 2.0 * repost_heavy.reposts as f64
            + 1.5 * repost_heavy.replies as f64
            + 2.5 * repost_heavy.bookmarks as f64;
        assert!(old_repost > old_reply, "fixture assumes old formula preferred repost farms");
        assert!(reply_eng > repost_eng, "new formula prefers replies over repost farms");
    }
}
