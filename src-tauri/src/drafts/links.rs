pub fn is_status_id(id: &str) -> bool {
    let id = id.trim();
    !id.is_empty() && id.len() <= 25 && id.bytes().all(|b| b.is_ascii_digit())
}

pub fn status_id_from(raw: &str) -> Option<String> {
    let raw = raw.trim();
    if is_status_id(raw) {
        return Some(raw.to_string());
    }
    let rest = raw.split("/status/").nth(1)?;
    let id: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    is_status_id(&id).then_some(id)
}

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
    use super::{is_status_id, post_url, status_id_from};

    #[test]
    fn builds_a_permalink_and_never_a_broken_one() {
        assert_eq!(post_url("naval", "111"), "https://x.com/naval/status/111");
        assert_eq!(post_url("@naval", " 111 "), "https://x.com/naval/status/111");
        assert_eq!(post_url("", "111"), "https://x.com/i/status/111");
        assert_eq!(post_url("not a handle", "111"), "https://x.com/i/status/111");
    }

    #[test]
    fn status_ids_are_digits_and_can_be_read_from_a_permalink() {
        assert!(is_status_id("2134478339150651860"));
        assert!(is_status_id(" 99 "));
        assert!(!is_status_id("webdevcody-4h"));
        assert!(!is_status_id(""));
        assert!(!is_status_id("12ab"));
        assert_eq!(status_id_from("https://x.com/webdevcody/status/2134478339150651860?s=20").as_deref(), Some("2134478339150651860"));
        assert_eq!(status_id_from("/webdevcody/status/99/photo/1").as_deref(), Some("99"));
        assert_eq!(status_id_from("webdevcody-4h"), None);
    }
}
