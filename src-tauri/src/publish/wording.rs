const CUT_TEXT_MIN_CHARS: usize = 60;
const KEYCAP: char = '\u{20E3}';

fn looks_like_a_link(word: &str) -> bool {
    let chars: Vec<char> = word.chars().collect();
    word.contains("://") || chars.windows(3).any(|w| w[0].is_alphanumeric() && w[1] == '.' && w[2].is_alphanumeric())
}

fn without_number_emoji(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        if c == KEYCAP {
            while out.ends_with('\u{FE0F}') {
                out.pop();
            }
            out.pop();
        } else {
            out.push(c);
        }
    }
    out
}

pub(super) fn words(text: &str) -> Vec<String> {
    without_number_emoji(text)
        .split_whitespace()
        .filter(|w| !looks_like_a_link(w))
        .map(|w| w.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase())
        .filter(|w| !w.is_empty())
        .collect()
}

pub(super) fn same_text(wanted: &[String], shown: &[String]) -> bool {
    let (wanted, shown) = (wanted.join(" "), shown.join(" "));
    !wanted.is_empty() && (wanted == shown || (shown.chars().count() >= CUT_TEXT_MIN_CHARS && wanted.starts_with(&shown)))
}

pub(super) fn similar_text(wanted: &[String], shown: &[String]) -> bool {
    let hits = wanted.iter().filter(|w| shown.contains(w)).count();
    hits > 0 && hits * 10 >= wanted.len() * 6
}

pub(super) fn same_message(a: &str, b: &str) -> bool {
    a.split_whitespace().eq(b.split_whitespace()) || same_text(&words(a), &words(b)) || same_text(&words(b), &words(a))
}
