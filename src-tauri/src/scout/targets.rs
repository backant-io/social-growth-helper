use crate::browser::service::{X_FOLLOWING_URL, X_HOME_URL};

pub fn targets(feed_source: &str, watchlist: &[String]) -> Vec<String> {
    let mut t = vec![];
    if matches!(feed_source, "for_you" | "both" | "all") {
        t.push(X_HOME_URL.to_string());
    }
    if matches!(feed_source, "following" | "all") {
        t.push(X_FOLLOWING_URL.to_string());
    }
    if matches!(feed_source, "watchlist" | "both" | "all") {
        t.extend(watchlist.iter().map(|h| format!("https://x.com/{h}")));
    }
    t
}

pub fn fallback_targets(feed_source: &str, watchlist: &[String]) -> Vec<String> {
    let mut t = if feed_source == "following" { vec![X_FOLLOWING_URL.to_string(), X_HOME_URL.to_string()] } else { vec![X_HOME_URL.to_string(), X_FOLLOWING_URL.to_string()] };
    if matches!(feed_source, "watchlist" | "both" | "all") {
        t.extend(watchlist.iter().map(|h| format!("https://x.com/{h}")));
    }
    t
}
