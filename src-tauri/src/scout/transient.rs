pub(crate) fn is_transient_input_timeout(err: &str) -> bool {
    let lower = err.to_ascii_lowercase();
    let timed_out = lower.contains("timed out") || lower.contains("timeout");
    let input_like = ["input.", "runtime.evaluate", "scroll", "mouse", "wheel", "page.getframetree", "createisolatedworld"]
        .iter()
        .any(|k| lower.contains(k));
    let focus_like = ["focus", "occlu", "not visible", "hidden", "backgrounded", "throttl", "compositor"]
        .iter()
        .any(|k| lower.contains(k));
    (timed_out && input_like) || focus_like
}

pub(crate) fn is_reconnectable_disconnect(err: &str) -> bool {
    let lower = err.to_ascii_lowercase();
    [
        "browser not connected",
        "the browser window is not open",
        "websocket",
        "disconnected",
        "connection reset",
        "broken pipe",
        "connection closed",
        "target closed",
        "session closed",
        "chrome exited",
        "no page target",
        "chrome's debugging endpoint",
        "chrome did not appear",
    ]
    .iter()
    .any(|k| lower.contains(k))
}

pub(crate) fn is_transient_page_load(err: &str) -> bool {
    err.to_ascii_lowercase().contains("timed out: page load")
}

pub(crate) fn is_transient_navigation(err: &str) -> bool {
    let lower = err.to_ascii_lowercase();
    lower.contains("navigation failed") || lower.contains("net::err_")
}

pub(crate) fn is_transient_isolated_world(err: &str) -> bool {
    let lower = err.to_ascii_lowercase();
    lower.contains("frame tree had no main frame") || lower.contains("no executioncontextid from createisolatedworld")
}

#[cfg(test)]
mod tests {
    use super::is_transient_navigation;

    #[test]
    fn invalid_response_and_net_errs_are_transient_navigation() {
        for e in [
            "navigation failed: net::ERR_INVALID_RESPONSE",
            "navigation failed: net::ERR_ABORTED",
            "navigation failed: net::ERR_FAILED",
            "NAVIGATION FAILED: net::ERR_NAME_NOT_RESOLVED",
            "net::ERR_INVALID_RESPONSE",
            "Page.navigate net::ERR_CONNECTION_RESET",
        ] {
            assert!(is_transient_navigation(e), "{e}");
        }
        for e in [
            "timed out: page load",
            "timed out: CDP Input.dispatchMouseEvent",
            "browser not connected",
            "mock wheel failure",
            "mock evaluation failure",
            "cdp error -32001: Session with given id not found",
        ] {
            assert!(!is_transient_navigation(e), "{e}");
        }
    }
}
