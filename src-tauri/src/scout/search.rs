//! Keyword search lanes for Scout: each keyword is read on X search as `Top` first, then `Latest`, in a fair
//! round-robin. A lane is paused when it had its turn and depleted when it shows no results or runs dry, so a
//! quiet keyword never ends the session while other keywords still have unread posts.

pub const MAX_KEYWORDS: usize = 20;
pub const MAX_KEYWORD_CHARS: usize = 80;
/// A lane gives up its turn after this many posts entered evaluation...
pub const SLICE_EVALUATED: usize = 15;
/// ...or this many were queued...
pub const SLICE_QUEUED: i64 = 3;
/// ...or this many new cards were read (mostly stale or already seen).
pub const SLICE_READ: usize = 40;
/// Scrolls in a row with nothing new before a search lane counts as dry. Search results end; feeds do not.
pub const LANE_EMPTY_SCROLLS: u32 = 4;
/// After every lane is dry, Latest is re-checked this many times (without anything new) before Scout finishes.
pub const DRY_RECHECKS: u32 = 2;
/// Pause before opening another search, so a run of empty keywords does not burst X search.
pub const SWITCH_PAUSE_MS: (u64, u64) = (3_500, 6_500);
/// Wait before a dry re-check of Latest.
pub const RECHECK_PAUSE_MS: (u64, u64) = (45_000, 75_000);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Top,
    Latest,
}

impl Tab {
    pub fn as_str(self) -> &'static str {
        match self {
            Tab::Top => "top",
            Tab::Latest => "latest",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Lane {
    pub keyword: String,
    pub tab: Tab,
    pub url: String,
    pub depleted: bool,
    /// Deepest scroll reached on an earlier turn. A revisit reloads from the top, so scrolls up to this depth
    /// only pass already-read cards and do not count as empty.
    pub depth: u32,
}

/// Trims, drops empties, strips control characters and de-duplicates case-insensitively, keeping order.
pub fn normalize_keywords(raw: &[String]) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for k in raw {
        let clean: String = k.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
        let clean = clean.split_whitespace().collect::<Vec<_>>().join(" ");
        if clean.is_empty() || out.iter().any(|o| o.eq_ignore_ascii_case(&clean)) {
            continue;
        }
        out.push(clean);
    }
    out
}

/// The search query for a keyword. Replies and reposts are excluded unless the user wrote their own filter.
pub fn query(keyword: &str) -> String {
    let lower = keyword.to_ascii_lowercase();
    if lower.contains("filter:") || lower.contains("include:") {
        keyword.to_string()
    } else {
        format!("{keyword} -filter:replies -filter:retweets")
    }
}

fn encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

pub fn url(keyword: &str, tab: Tab) -> String {
    let base = format!("https://x.com/search?q={}&src=typed_query", encode(&query(keyword)));
    match tab {
        Tab::Top => base,
        Tab::Latest => format!("{base}&f=live"),
    }
}

/// Every keyword on Top, then every keyword on Latest.
pub fn lanes(keywords: &[String]) -> Vec<Lane> {
    [Tab::Top, Tab::Latest]
        .into_iter()
        .flat_map(|tab| keywords.iter().map(move |k| Lane { keyword: k.clone(), tab, url: url(k, tab), depleted: false, depth: 0 }))
        .collect()
}

/// The next lane after `from` that is not depleted, wrapping around (it may be `from` itself).
pub fn next_active(lanes: &[Lane], from: usize) -> Option<usize> {
    let n = lanes.len();
    (1..=n).map(|step| (from + step) % n).find(|&i| !lanes[i].depleted)
}

/// Opens Latest again for a dry re-check. Newer posts appear at the top, so depth starts over.
pub fn reopen_latest(lanes: &mut [Lane]) {
    for l in lanes.iter_mut().filter(|l| l.tab == Tab::Latest) {
        l.depleted = false;
        l.depth = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keywords_are_trimmed_deduped_and_single_line() {
        let raw = vec!["  Rust ".into(), "rust".into(), "".into(), "local-first\nsoftware".into(), "   ".into()];
        assert_eq!(normalize_keywords(&raw), vec!["Rust".to_string(), "local-first software".to_string()]);
    }

    #[test]
    fn queries_exclude_replies_and_reposts_unless_the_user_filters() {
        assert_eq!(query("rust"), "rust -filter:replies -filter:retweets");
        assert_eq!(query("rust filter:media"), "rust filter:media");
        assert_eq!(query("rust include:nativeretweets"), "rust include:nativeretweets");
    }

    #[test]
    fn urls_are_encoded_and_latest_uses_the_live_tab() {
        assert_eq!(url("local-first software", Tab::Top), "https://x.com/search?q=local-first%20software%20-filter%3Areplies%20-filter%3Aretweets&src=typed_query");
        assert!(url("c++ & \"tauri\"", Tab::Latest).ends_with("&src=typed_query&f=live"));
        assert!(url("c++ & \"tauri\"", Tab::Latest).starts_with("https://x.com/search?q=c%2B%2B%20%26%20%22tauri%22%20"));
        assert!(url("Zürich", Tab::Top).contains("Z%C3%BCrich"));
    }

    #[test]
    fn lanes_run_top_for_every_keyword_before_latest() {
        let l = lanes(&["a".into(), "b".into()]);
        let order: Vec<(&str, Tab)> = l.iter().map(|x| (x.keyword.as_str(), x.tab)).collect();
        assert_eq!(order, vec![("a", Tab::Top), ("b", Tab::Top), ("a", Tab::Latest), ("b", Tab::Latest)]);
    }

    #[test]
    fn rotation_skips_depleted_lanes_and_wraps() {
        let mut l = lanes(&["a".into(), "b".into()]);
        assert_eq!(next_active(&l, 0), Some(1));
        l[1].depleted = true;
        l[2].depleted = true;
        assert_eq!(next_active(&l, 0), Some(3));
        assert_eq!(next_active(&l, 3), Some(0));
        l[0].depleted = true;
        assert_eq!(next_active(&l, 3), Some(3), "the only active lane keeps its turn");
        l[3].depleted = true;
        assert_eq!(next_active(&l, 3), None);
        reopen_latest(&mut l);
        assert_eq!((l[0].depleted, l[2].depleted, l[3].depleted), (true, false, false));
    }
}
