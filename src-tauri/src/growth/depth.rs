use super::what_worked::OwnPost;

pub(super) fn depth_among(posts: &[OwnPost]) -> impl Fn(&OwnPost) -> Option<f64> {
    let all_have_bookmarks = posts.iter().filter(|p| p.impressions.is_some()).all(|p| p.bookmarks.is_some());
    move |p| {
        let bookmarks = if all_have_bookmarks { p.bookmarks? } else { 0 };
        Some(5.0 * p.replies? as f64 + p.reposts? as f64 + 3.5 * bookmarks as f64 + 0.7 * p.likes? as f64)
    }
}

pub(super) fn depth_per_1k(p: &OwnPost, depth: &impl Fn(&OwnPost) -> Option<f64>) -> Option<f64> {
    let impressions = p.impressions.filter(|&v| v > 0)?;
    Some(depth(p)? * 1000.0 / impressions as f64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn depth_per_1k_matches_research_weighted_spirit() {
        let p = OwnPost {
            platform_post_id: "x".into(),
            text: "x".into(),
            posted_at: None,
            url: String::new(),
            template_id: None,
            template_name: None,
            template_from: None,
            has_media: None,
            answered_first_hour: None,
            impressions: Some(1000),
            likes: Some(10),
            replies: Some(4),
            reposts: Some(2),
            bookmarks: Some(3),
            mature: true,
            score: None,
        };
        let depth = depth_among(std::slice::from_ref(&p));
        assert!((depth(&p).unwrap() - 39.5).abs() < 1e-9);
        assert!((depth_per_1k(&p, &depth).unwrap() - 39.5).abs() < 1e-9);
        assert!(depth_per_1k(&OwnPost { impressions: Some(0), ..p.clone() }, &depth).is_none());

        assert_eq!(depth(&OwnPost { replies: None, ..p.clone() }), None, "an unknown counter is not zero");
        let without_bookmarks = OwnPost { bookmarks: None, ..p.clone() };
        let fair = depth_among(&[p.clone(), without_bookmarks.clone()]);
        assert_eq!((fair(&p), fair(&without_bookmarks)), (Some(29.0), Some(29.0)), "no post gets points for a counter that a different post cannot have");
    }
}
