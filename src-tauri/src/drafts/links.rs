pub fn post_url(handle: &str, id: &str) -> String {
    let handle = handle.trim().trim_start_matches('@');
    let id = id.trim();
    if !handle.is_empty() && handle.len() <= 15 && handle.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        format!("https://x.com/{handle}/status/{id}")
    } else {
        format!("https://x.com/i/status/{id}")
    }
}

#[cfg(test)]
mod tests {
    use super::post_url;

    #[test]
    fn builds_a_permalink_and_never_a_broken_one() {
        assert_eq!(post_url("naval", "111"), "https://x.com/naval/status/111");
        assert_eq!(post_url("@naval", " 111 "), "https://x.com/naval/status/111");
        assert_eq!(post_url("", "111"), "https://x.com/i/status/111");
        assert_eq!(post_url("not a handle", "111"), "https://x.com/i/status/111");
    }
}
