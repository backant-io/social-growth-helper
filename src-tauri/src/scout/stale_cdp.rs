pub(crate) fn is_transient_stale_cdp_session(err: &str) -> bool {
    let lower = err.to_ascii_lowercase();
    lower.contains("session with given id") || lower.contains("cdp error -32001")
}

#[cfg(test)]
mod tests {
    use super::is_transient_stale_cdp_session;

    #[test]
    fn stale_cdp_session_wording_is_transient() {
        for e in [
            "cdp error -32001: Session with given id not found",
            "CDP ERROR -32001: SESSION WITH GIVEN ID NOT FOUND",
            "Session with given id not found",
        ] {
            assert!(is_transient_stale_cdp_session(e), "{e}");
        }
        for e in [
            "cdp error -32000: Target window is not focused",
            "session closed",
            "browser not connected",
            "mock wheel failure",
        ] {
            assert!(!is_transient_stale_cdp_session(e), "{e}");
        }
    }
}
