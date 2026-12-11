//! Reads who replied under Scout's strongest candidates, for the research §3.1 reply-concentration check.
//! The status page opens in a background tab of the Scout browser, so the feed keeps its scroll position.

use super::outlier::OutlierReport;
use crate::browser::service::BrowserService;
use crate::browser::AnalyticsPageRequest;
use crate::replyvoice::fetch::{RawReply, READ_REPLIES_JS};
use std::time::Duration;

/// Status pages Scout reads per session; each read is one background tab.
pub const REPLY_READS_PER_SESSION: u32 = 6;
/// Only candidates the metrics already rate this highly are worth a status-page read.
pub const REPLY_READ_MIN_OUTLIER: f64 = 55.0;
/// The concentration check needs at least this many replies, so smaller threads are not read.
pub const REPLY_READ_MIN_REPLIES: u64 = 10;
const READ_TIMEOUT: Duration = Duration::from_secs(20);
const SETTLE_MS: u64 = 2_500;

/// Whether a candidate earns a status-page read.
pub fn worth_reading(outlier: &OutlierReport, replies: u64, is_repost: bool) -> bool {
    !is_repost && replies >= REPLY_READ_MIN_REPLIES && outlier.outlier_score >= REPLY_READ_MIN_OUTLIER
}

/// Reply handles in page order: the post itself, the author's own replies and ads are left out.
pub fn reply_authors(raw: &[RawReply], post_id: &str, author: &str) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    raw.iter()
        .filter(|r| r.id != post_id && !r.promoted && !r.handle.eq_ignore_ascii_case(author) && seen.insert(r.id.clone()))
        .map(|r| r.handle.to_ascii_lowercase())
        .collect()
}

/// Reads the reply handles under `handle/status/id`. Any failure is returned as text for the log only.
pub async fn read_reply_authors(browser: &BrowserService, handle: &str, id: &str) -> Result<Vec<String>, String> {
    let req = AnalyticsPageRequest {
        url: format!("https://x.com/{handle}/status/{id}"),
        network_url_filters: vec![],
        dom_script: READ_REPLIES_JS.to_string(),
        settle_ms: SETTLE_MS,
        pre_click_locator_js: None,
        post_click_settle_ms: 0,
    };
    let capture = tokio::time::timeout(READ_TIMEOUT, async {
        let d = browser.lock().await;
        if !d.is_running() {
            return Err("the Scout browser is not open".to_string());
        }
        d.capture_analytics_page(req).await.map_err(|e| e.to_string())
    })
    .await
    .map_err(|_| "reading the replies timed out".to_string())??;
    let raw: Vec<RawReply> = serde_json::from_value(capture.dom_result).map_err(|e| format!("unexpected reply payload: {e}"))?;
    Ok(reply_authors(&raw, id, handle))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(id: &str, handle: &str, promoted: bool) -> RawReply {
        RawReply { id: id.into(), handle: handle.into(), text: String::new(), promoted, metrics: String::new() }
    }

    #[test]
    fn the_post_its_author_ads_and_duplicates_are_not_counted() {
        let rows = vec![raw("1", "Author", false), raw("2", "Pod_A", false), raw("3", "author", false), raw("4", "ad", true), raw("2", "pod_a", false), raw("5", "b", false)];
        assert_eq!(reply_authors(&rows, "1", "author"), vec!["pod_a", "b"]);
    }

    #[test]
    fn only_strong_original_threads_with_enough_replies_are_read() {
        let strong = OutlierReport { outlier_score: 60.0, ..Default::default() };
        let weak = OutlierReport { outlier_score: 40.0, ..Default::default() };
        assert!(worth_reading(&strong, 10, false));
        assert!(!worth_reading(&strong, 9, false));
        assert!(!worth_reading(&strong, 50, true));
        assert!(!worth_reading(&weak, 50, false));
    }
}
