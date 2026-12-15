//! Virality detection (OGC-01): flags posts that over-perform for the size of their author or that
//! readers save at an unusual rate. Pure arithmetic, so it runs on every scout and watchlist scan for free.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PostMetrics {
    pub likes: u64,
    pub reposts: u64,
    pub replies: u64,
    pub bookmarks: u64,
    pub views: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PostSignals {
    pub author_followers: Option<u64>,
    pub metrics: PostMetrics,
}

/// User-tunable thresholds. The defaults are a starting point that needs tuning against real feeds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ViralThresholds {
    /// Weighted engagement below this is never flagged, whatever the ratios say.
    pub min_engagement: f64,
    /// Weighted engagement divided by follower count must reach this to count as over-performing.
    pub reach_multiple: f64,
    /// Bookmarks divided by likes must reach this to count as unusually saved.
    pub bookmark_ratio: f64,
    /// Bookmarks needed before the ratio is trusted.
    pub min_bookmarks: u64,
    /// Follower count assumed when the feed does not show one.
    pub assumed_followers: u64,
}

impl Default for ViralThresholds {
    fn default() -> Self {
        Self { min_engagement: 150.0, reach_multiple: 0.25, bookmark_ratio: 0.15, min_bookmarks: 15, assumed_followers: 5_000 }
    }
}

impl ViralThresholds {
    pub fn validate(&self) -> Result<(), String> {
        if !(self.min_engagement >= 1.0 && self.min_engagement <= 1_000_000.0) {
            return Err("minimum engagement must be between 1 and 1,000,000".into());
        }
        if !(self.reach_multiple > 0.0 && self.reach_multiple <= 100.0) {
            return Err("reach multiple must be above 0 and at most 100".into());
        }
        if !(self.bookmark_ratio > 0.0 && self.bookmark_ratio <= 5.0) {
            return Err("bookmark ratio must be above 0 and at most 5".into());
        }
        if self.assumed_followers == 0 {
            return Err("assumed followers must be at least 1".into());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ViralVerdict {
    pub flagged: bool,
    /// 0..=100, how strongly the post over-performs.
    pub score: f64,
    pub engagement: f64,
    pub reach_multiple: f64,
    pub bookmark_ratio: f64,
    pub reasons: Vec<String>,
}

/// Reply weight in [`weighted_engagement`].
///
/// Research / What worked use `5.0 * replies`. Creators detect stepped `1.0 → 3.0` with Scout
/// outlier/velocity; this finishes the Research match (`3.0 → 5.0`) so conversation outranks
/// like/repost farms at the Scout/watchlist → viral-library gate without retuning likes,
/// `REPOST_WEIGHT`, or `BOOKMARK_WEIGHT` (or the `min_engagement` / reach floors beyond the reply term).
pub const REPLY_WEIGHT: f64 = 5.0;

/// Bookmark / save weight in [`weighted_engagement`].
///
/// Research / What worked use `3.5 * bookmarks`. Creators detect kept `2.0`, which undervalued
/// save intent at the Scout/watchlist → viral-library gate. This step (`2.0 → 3.5`) matches
/// Research / Scout velocity saves without retuning likes, `REPOST_WEIGHT`, or `REPLY_WEIGHT`.
pub const BOOKMARK_WEIGHT: f64 = 3.5;

/// Like weight in [`weighted_engagement`].
///
/// Research / What worked / X treat likes as weak (`0.7 * likes` / `~0.708`). Creators detect
/// kept `1.0`, which overvalued like-farms at the Scout/watchlist → viral-library gate. This
/// demotion (`1.0 → 0.7`) matches Research without retuning `REPOST_WEIGHT`, `REPLY_WEIGHT`, or
/// `BOOKMARK_WEIGHT` (or the `min_engagement` / reach floors beyond the like term itself).
pub const LIKE_WEIGHT: f64 = 0.7;

/// Repost weight in [`weighted_engagement`].
///
/// Research / What worked / X treat reposts at `1.0` (same unit as Research `Sample.weighted`).
/// Creators detect kept `2.0`, which over-weighted repost farms vs conversation and saves. This
/// demotion (`2.0 → 1.0`) finishes Research coeff parity on detect without retuning likes, replies,
/// or bookmarks.
pub const REPOST_WEIGHT: f64 = 1.0;

/// Weighted engagement: replies and saves beat likes; reposts still count at Research parity.
pub fn weighted_engagement(m: &PostMetrics) -> f64 {
    LIKE_WEIGHT * m.likes as f64
        + REPOST_WEIGHT * m.reposts as f64
        + REPLY_WEIGHT * m.replies as f64
        + BOOKMARK_WEIGHT * m.bookmarks as f64
}

pub fn evaluate(signals: &PostSignals, t: &ViralThresholds) -> ViralVerdict {
    let m = &signals.metrics;
    let engagement = weighted_engagement(m);
    let (followers, assumed) = match signals.author_followers {
        Some(f) if f > 0 => (f, false),
        _ => (t.assumed_followers, true),
    };
    // A floor keeps brand-new accounts from flagging on a handful of likes.
    let reach_multiple = engagement / followers.max(200) as f64;
    let bookmark_ratio = if m.likes > 0 { m.bookmarks as f64 / m.likes as f64 } else { 0.0 };

    let mut reasons = Vec::new();
    let enough = engagement >= t.min_engagement;
    let overperforms = enough && reach_multiple >= t.reach_multiple;
    if overperforms {
        let basis = if assumed { format!("an assumed {followers} followers") } else { format!("{followers} followers") };
        reasons.push(format!("Engagement is {:.0}% of the author's reach ({basis}).", reach_multiple * 100.0));
    }
    let saved = enough && m.bookmarks >= t.min_bookmarks && bookmark_ratio >= t.bookmark_ratio;
    if saved {
        reasons.push(format!("{:.0}% as many bookmarks as likes, so people are saving it.", bookmark_ratio * 100.0));
    }

    let epk = m.views.filter(|&v| v >= 1_000).map(|v| engagement / (v as f64 / 1_000.0));
    let view_efficient = engagement >= 60.0 && epk.is_some_and(|r| r >= 25.0);
    if view_efficient && !overperforms && signals.author_followers.is_none() {
        reasons.push(format!("{:.1} weighted engagement per 1K views.", epk.unwrap_or(0.0)));
    }

    let reach_pts = 60.0 * (reach_multiple / (t.reach_multiple * 4.0)).min(1.0);
    let save_pts = 40.0 * (bookmark_ratio / (t.bookmark_ratio * 2.0)).min(1.0);
    let view_pts = epk.map(|r| 35.0 * (r / 45.0).min(1.0)).unwrap_or(0.0);
    let score = if enough {
        (reach_pts + save_pts).max(view_pts + save_pts * 0.6).clamp(0.0, 100.0)
    } else if view_efficient {
        (view_pts + save_pts * 0.5).clamp(0.0, 100.0)
    } else {
        0.0
    };

    ViralVerdict {
        flagged: overperforms || saved || (signals.author_followers.is_none() && view_efficient),
        score: (score * 10.0).round() / 10.0,
        engagement,
        reach_multiple,
        bookmark_ratio,
        reasons,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sig(followers: Option<u64>, likes: u64, reposts: u64, replies: u64, bookmarks: u64) -> PostSignals {
        PostSignals { author_followers: followers, metrics: PostMetrics { likes, reposts, replies, bookmarks, views: None } }
    }

    #[test]
    fn small_author_with_big_engagement_is_flagged() {
        let v = evaluate(&sig(Some(2_000), 900, 120, 60, 80), &ViralThresholds::default());
        assert!(v.flagged);
        assert!(v.score > 40.0);
        assert!(v.reasons[0].contains("reach"));
    }

    #[test]
    fn large_author_with_ordinary_engagement_is_not() {
        let v = evaluate(&sig(Some(1_000_000), 800, 100, 50, 40), &ViralThresholds::default());
        assert!(!v.flagged);
        assert!(v.reasons.is_empty());
    }

    #[test]
    fn heavily_bookmarked_post_is_flagged_even_for_a_big_author() {
        let v = evaluate(&sig(Some(500_000), 300, 10, 10, 120), &ViralThresholds::default());
        assert!(v.flagged);
        assert!(v.reasons.iter().any(|r| r.contains("saving")));
    }

    #[test]
    fn engagement_floor_blocks_tiny_numbers() {
        let v = evaluate(&sig(Some(10), 12, 3, 2, 2), &ViralThresholds::default());
        assert!(!v.flagged);
        assert_eq!(v.score, 0.0);
    }

    #[test]
    fn unknown_followers_use_the_assumed_size_and_say_so() {
        let v = evaluate(&sig(None, 2_000, 200, 100, 150), &ViralThresholds::default());
        assert!(v.flagged);
        assert!(v.reasons[0].contains("assumed 5000 followers"));
    }

    #[test]
    fn loosening_a_threshold_flags_more() {
        let s = sig(Some(10_000), 700, 40, 30, 20);
        assert!(!evaluate(&s, &ViralThresholds::default()).flagged);
        let loose = ViralThresholds { reach_multiple: 0.05, ..Default::default() };
        assert!(evaluate(&s, &loose).flagged);
    }

    #[test]
    fn thresholds_reject_nonsense() {
        assert!(ViralThresholds { reach_multiple: 0.0, ..Default::default() }.validate().is_err());
        assert!(ViralThresholds::default().validate().is_ok());
    }

    #[test]
    fn reply_weight_matches_research() {
        assert!((REPLY_WEIGHT - 5.0).abs() < 1e-9);
        // likes=10, replies=10 → replies contribute 50; likes at 0.7 → 7; total 57.
        let m = PostMetrics { likes: 10, reposts: 0, replies: 10, bookmarks: 0, views: None };
        assert!((weighted_engagement(&m) - 57.0).abs() < 1e-9);
        // Prior halfway step used reply 3.0 → likes 7 + replies 30 = 37.
        let halfway = LIKE_WEIGHT * m.likes as f64 + 3.0 * m.replies as f64;
        assert!(weighted_engagement(&m) > halfway + 15.0);
    }

    #[test]
    fn reply_heavy_posts_outrank_like_heavy_more_than_before() {
        let reply_heavy = PostMetrics { likes: 10, reposts: 2, replies: 20, bookmarks: 4, views: None };
        let like_heavy = PostMetrics { likes: 40, reposts: 2, replies: 4, bookmarks: 4, views: None };
        let reply_eng = weighted_engagement(&reply_heavy);
        let like_eng = weighted_engagement(&like_heavy);
        // At like 0.7 + repost 1.0 + reply 5.0 + bookmark 3.5:
        // reply_heavy = 7 + 2 + 100 + 14 = 123; like_heavy = 28 + 2 + 20 + 14 = 64.
        assert!(reply_eng > like_eng + 40.0, "reply={reply_eng} like={like_eng}");
        // Old 1.0 like / 1.0 reply / 2.0 bookmark: reply=10+4+20+8=42 vs like=40+4+4+8=56 (like wins).
        let old_reply = reply_heavy.likes as f64
            + 2.0 * reply_heavy.reposts as f64
            + 1.0 * reply_heavy.replies as f64
            + 2.0 * reply_heavy.bookmarks as f64;
        let old_like = like_heavy.likes as f64
            + 2.0 * like_heavy.reposts as f64
            + 1.0 * like_heavy.replies as f64
            + 2.0 * like_heavy.bookmarks as f64;
        assert!(old_like > old_reply, "fixture assumes old formula preferred likes");
        assert!(reply_eng > like_eng, "new formula prefers replies");
    }

    #[test]
    fn bookmark_weight_matches_research_saves() {
        assert!((BOOKMARK_WEIGHT - 3.5).abs() < 1e-9);
        // likes=10, bookmarks=10 → saves contribute 35; likes at 0.7 → 7; total 42.
        let m = PostMetrics { likes: 10, reposts: 0, replies: 0, bookmarks: 10, views: None };
        assert!((weighted_engagement(&m) - 42.0).abs() < 1e-9);
        let old_style = m.likes as f64 + 2.0 * m.bookmarks as f64;
        assert!(weighted_engagement(&m) > old_style + 5.0);
    }

    #[test]
    fn save_heavy_posts_outrank_like_heavy_more_than_before() {
        let save_heavy = PostMetrics { likes: 10, reposts: 0, replies: 0, bookmarks: 12, views: None };
        let like_heavy = PostMetrics { likes: 40, reposts: 0, replies: 0, bookmarks: 2, views: None };
        let save_eng = weighted_engagement(&save_heavy);
        let like_eng = weighted_engagement(&like_heavy);
        // At like 0.7 + bookmark 3.5: save = 7 + 42 = 49; like = 28 + 7 = 35.
        assert!(save_eng > like_eng, "save={save_eng} like={like_eng}");
        // Old 1.0 like / 2.0 bookmark: save=10+24=34 vs like=40+4=44 (like wins).
        let old_save = save_heavy.likes as f64 + 2.0 * save_heavy.bookmarks as f64;
        let old_like = like_heavy.likes as f64 + 2.0 * like_heavy.bookmarks as f64;
        assert!(old_like > old_save, "fixture assumes old formula preferred likes");
        assert!(save_eng > like_eng, "new formula prefers saves");
    }

    #[test]
    fn like_weight_matches_research_weak_likes() {
        assert!((LIKE_WEIGHT - 0.7).abs() < 1e-9);
        // likes=10 alone → 7.0 (was 10.0 at 1.0).
        let m = PostMetrics { likes: 10, reposts: 0, replies: 0, bookmarks: 0, views: None };
        assert!((weighted_engagement(&m) - 7.0).abs() < 1e-9);
        assert!(weighted_engagement(&m) < m.likes as f64);
    }

    #[test]
    fn demoted_likes_widen_save_and_reply_advantage() {
        let like_only = PostMetrics { likes: 100, reposts: 0, replies: 0, bookmarks: 0, views: None };
        let save_lean = PostMetrics { likes: 20, reposts: 0, replies: 0, bookmarks: 20, views: None };
        let reply_lean = PostMetrics { likes: 20, reposts: 0, replies: 20, bookmarks: 0, views: None };
        let like_eng = weighted_engagement(&like_only);
        let save_eng = weighted_engagement(&save_lean);
        let reply_eng = weighted_engagement(&reply_lean);
        // like_only = 70; save_lean = 14 + 70 = 84; reply_lean = 14 + 100 = 114.
        assert!((like_eng - 70.0).abs() < 1e-9);
        assert!(save_eng > like_eng, "save={save_eng} like={like_eng}");
        assert!(reply_eng > like_eng, "reply={reply_eng} like={like_eng}");
        // Old 1.0 likes at halfway reply 3.0: like_only=100 beat save=20+70=90 and reply=20+60=80.
        let before = |m: &PostMetrics| weighted_engagement(m) + (1.0 - LIKE_WEIGHT) * m.likes as f64 - (REPLY_WEIGHT - 3.0) * m.replies as f64;
        assert!(before(&like_only) > before(&save_lean), "full-weight likes must outrank saves");
        assert!(before(&like_only) > before(&reply_lean), "full-weight likes must outrank replies");
    }

    #[test]
    fn repost_weight_matches_research() {
        assert!((REPOST_WEIGHT - 1.0).abs() < 1e-9);
        // likes=10, reposts=10 → likes 7 + reposts 10 = 17 (was 27 at repost 2.0).
        let m = PostMetrics { likes: 10, reposts: 10, replies: 0, bookmarks: 0, views: None };
        assert!((weighted_engagement(&m) - 17.0).abs() < 1e-9);
        let old_style = LIKE_WEIGHT * m.likes as f64 + 2.0 * m.reposts as f64;
        assert!(old_style - weighted_engagement(&m) > 9.0);
    }

    #[test]
    fn reply_heavy_posts_outrank_repost_heavy_more_than_before() {
        let reply_heavy = PostMetrics { likes: 10, reposts: 2, replies: 20, bookmarks: 4, views: None };
        let repost_heavy = PostMetrics { likes: 10, reposts: 40, replies: 2, bookmarks: 4, views: None };
        let reply_eng = weighted_engagement(&reply_heavy);
        let repost_eng = weighted_engagement(&repost_heavy);
        // reply = 7+2+100+14 = 123; repost = 7+40+10+14 = 71.
        assert!(reply_eng > repost_eng + 40.0, "reply={reply_eng} repost={repost_eng}");
        let old_reply = reply_heavy.likes as f64
            + 2.0 * reply_heavy.reposts as f64
            + 1.0 * reply_heavy.replies as f64
            + 2.0 * reply_heavy.bookmarks as f64;
        let old_repost = repost_heavy.likes as f64
            + 2.0 * repost_heavy.reposts as f64
            + 1.0 * repost_heavy.replies as f64
            + 2.0 * repost_heavy.bookmarks as f64;
        assert!(old_repost > old_reply, "fixture assumes old formula preferred repost farms");
        assert!(reply_eng > repost_eng, "new formula prefers replies over repost farms");
    }
}
