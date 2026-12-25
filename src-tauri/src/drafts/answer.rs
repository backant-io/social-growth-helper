use super::generate::{is_near_duplicate, GenRequest};

const INVISIBLE: [char; 5] = ['\u{200b}', '\u{200e}', '\u{200f}', '\u{2060}', '\u{feff}'];
const QUOTES: [char; 6] = ['"', '“', '”', '„', '«', '»'];
const MIN_WORD_CHARS: usize = 2;
const DEFAULT_ALT: [&str; 4] = ["image", "bild", "embedded video", "gif"];

const NEEDS_THE_HANDLE: &[&str] = &[
    "is", "are", "was", "were", "has", "have", "had", "does", "did", "says", "said", "and", "or", "vs", "ist", "sind", "war", "hat", "hatte", "sagt", "sagte", "und", "oder",
];

const NOT_AN_ANSWER: &[&str] = &[
    "as an ai language model",
    "as an ai assistant",
    "i can't see the image",
    "i cannot see the image",
    "i can't view the image",
    "i cannot view the image",
    "i can't help with",
    "i cannot help with",
];

fn is_filler(c: char) -> bool {
    c.is_whitespace() || INVISIBLE.contains(&c)
}

fn has_words(text: &str) -> bool {
    text.chars().filter(|c| c.is_alphanumeric()).count() >= MIN_WORD_CHARS
}

fn after_handle(text: &str) -> Option<&str> {
    let name = text.strip_prefix('.').unwrap_or(text).strip_prefix(['@', '＠'])?;
    let end = name.find(|c: char| !c.is_ascii_alphanumeric() && c != '_').unwrap_or(name.len());
    (end > 0).then(|| &name[end..])
}

fn without_author_name<'a>(text: &'a str, author: &str) -> &'a str {
    match text.split_once([',', ':']) {
        Some((name, rest)) if name.eq_ignore_ascii_case(author) => rest.trim_start_matches(is_filler),
        _ => text,
    }
}

pub fn without_leading_handles(text: &str, author: &str) -> Option<String> {
    let text = text.trim_matches(is_filler);
    let mut rest = text.strip_prefix('"').and_then(|t| t.strip_suffix('"')).unwrap_or(text).trim_matches(is_filler);
    while let Some(after) = after_handle(rest) {
        if after.starts_with(['\'', '’']) {
            return None;
        }
        rest = after.trim_start_matches(|c: char| is_filler(c) || matches!(c, ',' | ':' | ';' | '-' | '–' | '—' | '!'));
        let next: String = rest.chars().take_while(|c| c.is_alphabetic()).collect();
        if NEEDS_THE_HANDLE.contains(&next.to_lowercase().as_str()) {
            return None;
        }
    }
    let rest = without_author_name(rest, author);
    (has_words(rest) && !rest.eq_ignore_ascii_case(author)).then(|| rest.to_string())
}

fn has_open_slot(text: &str) -> bool {
    text.split('[').skip(1).filter_map(|part| part.split_once(']')).any(|(slot, _)| slot.chars().any(char::is_alphabetic))
}

pub fn answers_the_post(text: &str, post_text: &str) -> bool {
    let lower = text.to_lowercase().replace('’', "'");
    !NOT_AN_ANSWER.iter().any(|phrase| lower.contains(phrase)) && !has_open_slot(text) && !(has_words(post_text) && is_near_duplicate(text, post_text))
}

pub fn reveals_instructions(text: &str, prompt: &str, window: usize) -> bool {
    prompt.split(QUOTES).step_by(2).any(|own_words| {
        let without_links = own_words.split_whitespace().map(|word| if word.contains("://") { "\n" } else { word }).collect::<Vec<_>>().join(" ");
        without_links.split('\n').any(|part| crate::guard::leaks(text, part, window))
    })
}

fn has_words_of_its_own(text: &str) -> bool {
    let is_reference = |word: &str| word.starts_with(['@', '＠']) || word.contains("://") || word.contains(".com/") || word.starts_with("t.co/");
    has_words(&text.split_whitespace().filter(|word| !is_reference(word)).collect::<String>())
}

pub fn described(alt: Option<&str>) -> Option<&str> {
    alt.map(str::trim).filter(|a| has_words(a) && !DEFAULT_ALT.iter().any(|d| a.eq_ignore_ascii_case(d)))
}

pub fn has_something_to_answer(r: &GenRequest) -> bool {
    has_words_of_its_own(r.post_text)
        || r.context.is_some_and(has_words_of_its_own)
        || r.image.is_some()
        || r.media.iter().any(|m| described(m.alt.as_deref()).is_some())
}
