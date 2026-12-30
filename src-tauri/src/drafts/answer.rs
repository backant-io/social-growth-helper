use super::generate::{is_near_duplicate, GenRequest, ReplyShape};
use crate::guard::{copied_runs, on_one_line};

const INVISIBLE: [char; 5] = ['\u{200b}', '\u{200e}', '\u{200f}', '\u{2060}', '\u{feff}'];
const QUOTES: [char; 6] = ['"', '“', '”', '„', '«', '»'];
const MIN_WORD_CHARS: usize = 2;
const DEFAULT_ALT: [&str; 4] = ["image", "bild", "embedded video", "gif"];

const NEEDS_THE_HANDLE: &[&str] = &[
    "is", "are", "was", "were", "has", "have", "had", "does", "did", "says", "said", "and", "or", "vs", "ist", "sind", "war", "hat", "hatte", "sagt", "sagte", "und", "oder",
];

const ADDRESS_MARKS: [char; 8] = [',', ':', ';', '!', '.', '-', '–', '—'];
const STARTS_A_SENTENCE: &[&str] =
    &["i", "we", "you", "they", "it", "this", "that", "these", "those", "how", "what", "why", "yes", "yeah", "ich", "wir", "du", "ihr", "das", "warum", "ja"];
const ARTICLES: &[&str] = &[
    "the", "a", "an", "my", "our", "your", "there", "der", "ein", "eine", "mein", "meine", "unser", "unsere", "dein", "deine", "euer", "eure",
];

const PLACEHOLDERS: &[&str] = &["name", "product", "product name", "company", "company name", "link", "url", "topic", "handle", "number", "metric"];
const PLACEHOLDER_STARTS: &[&str] = &["your ", "insert ", "dein ", "deine "];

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

fn address(after_name: &str) -> Option<(Option<char>, &str)> {
    let words = after_name.trim_start_matches(is_filler);
    let mark = words.chars().next().filter(|c| ADDRESS_MARKS.contains(c));
    let sentence = &words[mark.map_or(0, char::len_utf8)..];
    let is_separate = if mark.is_some() { sentence.starts_with(is_filler) } else { words.len() < after_name.len() };
    is_separate.then(|| (mark, sentence.trim_start_matches(is_filler)))
}

fn starts_with_one_of(sentence: &str, words: &[&str]) -> bool {
    let first = sentence.chars().take_while(|c| c.is_alphabetic()).collect::<String>().to_lowercase();
    words.contains(&first.as_str())
}

fn is_a_request(sentence: &str) -> bool {
    sentence.starts_with(char::is_uppercase) && sentence.split_once(' ').is_some_and(|(_, object)| starts_with_one_of(object, ARTICLES))
}

fn stands_alone(mark: Option<char>, sentence: &str) -> bool {
    let starts_a_sentence = starts_with_one_of(sentence, STARTS_A_SENTENCE);
    match mark {
        Some('!') => true,
        Some(':') => starts_a_sentence || !sentence.contains(": "),
        Some(_) => starts_a_sentence,
        None => starts_a_sentence || starts_with_one_of(sentence, ARTICLES) || is_a_request(sentence),
    }
}

fn without_author_name<'a>(text: &'a str, author: &str) -> Option<&'a str> {
    let named = text.split_at_checked(author.len()).filter(|(name, _)| !author.is_empty() && name.eq_ignore_ascii_case(author));
    let Some((mark @ Some(',' | ':'), sentence)) = named.and_then(|(_, after)| address(after)) else { return Some(text) };
    if after_handle(sentence).is_some() {
        return None;
    }
    if stands_alone(mark, sentence) {
        return Some(sentence);
    }
    let is_also_a_word = author.chars().all(char::is_alphabetic);
    (mark == Some(',') && is_also_a_word).then_some(text)
}

pub fn answer_of(text: &str, author: &str) -> Option<String> {
    let text = text.trim_matches(is_filler);
    let mut rest = text.strip_prefix('"').and_then(|t| t.strip_suffix('"')).filter(|t| !t.contains('"')).unwrap_or(text).trim_matches(is_filler);
    while let Some(after) = after_handle(rest) {
        let (mark, sentence) = address(after)?;
        if after_handle(sentence).is_none() && !stands_alone(mark, sentence) {
            return None;
        }
        rest = sentence;
    }
    without_author_name(rest, author).filter(|answer| has_words_of_its_own(answer, author)).map(str::to_string)
}

pub fn sample_of(text: &str) -> Option<String> {
    let mut rest = text.trim_matches(is_filler);
    while let Some(after) = after_handle(rest) {
        rest = address(after)?.1;
        if starts_with_one_of(rest, NEEDS_THE_HANDLE) {
            return None;
        }
    }
    has_words_of_its_own(rest, "").then(|| rest.to_string())
}

fn slots(text: &str) -> impl Iterator<Item = String> + '_ {
    text.match_indices('[').filter_map(|(at, _)| {
        let is_code = text[..at].chars().next_back().is_some_and(|c| c.is_alphanumeric() || matches!(c, '_' | ')' | ']' | '.' | '#' | '!'));
        let (slot, _) = text[at + 1..].split_once(']').filter(|_| !is_code)?;
        Some(slot.trim().to_lowercase())
    })
}

fn has_open_slot(text: &str, formats: &[ReplyShape]) -> bool {
    let offered: Vec<String> = formats.iter().flat_map(|f| slots(&f.pattern)).collect();
    slots(text).any(|slot| offered.contains(&slot) || PLACEHOLDERS.contains(&slot.as_str()) || PLACEHOLDER_STARTS.iter().any(|start| slot.starts_with(start)))
}

pub fn answers_the_post(text: &str, r: &GenRequest) -> bool {
    let lower = text.to_lowercase().replace('’', "'");
    !NOT_AN_ANSWER.iter().any(|phrase| lower.contains(phrase)) && !has_open_slot(text, &r.style.reply_formats) && !(has_words(r.post_text) && is_near_duplicate(text, r.post_text))
}

fn is_quote_pair(line: &str, (start, open): (usize, char), (end, close): (usize, char)) -> bool {
    matches!((open, close), ('"', '"') | ('“', '”') | ('„', '“' | '”') | ('«', '»') | ('»', '«'))
        && !line[..start].ends_with(char::is_alphanumeric)
        && !line[start + open.len_utf8()..].starts_with(char::is_whitespace)
        && !line[..end].ends_with(char::is_whitespace)
        && !line[end + close.len_utf8()..].starts_with(char::is_alphanumeric)
}

fn quoted_texts(line: &str) -> Vec<&str> {
    let marks: Vec<(usize, char)> = line.char_indices().filter(|(_, c)| QUOTES.contains(c)).collect();
    let mut quoted = vec![];
    let mut next = 0;
    while let [open, close, ..] = marks[next..] {
        let is_pair = is_quote_pair(line, open, close);
        if is_pair {
            quoted.push(&line[open.0..close.0 + close.1.len_utf8()]);
        }
        next += if is_pair { 2 } else { 1 };
    }
    quoted
}

pub fn reveals_instructions(text: &str, prompt: &str, window: usize) -> bool {
    let quoted: Vec<String> = prompt.lines().flat_map(quoted_texts).map(on_one_line).collect();
    let without_links = prompt.split_whitespace().map(|word| if word.contains("://") { "\n" } else { word }).collect::<Vec<_>>().join(" ");
    without_links.split('\n').flat_map(|part| copied_runs(text, part, window)).any(|run| !quoted.iter().any(|q| q.contains(&run)))
}

fn is_reference(word: &str, author: &str) -> bool {
    let name = word.trim_matches(|c: char| !c.is_alphanumeric() && !matches!(c, '@' | '＠' | '_'));
    name.starts_with(['@', '＠']) || name.contains("://") || name.contains(".com/") || name.starts_with("t.co/") || name.eq_ignore_ascii_case(author)
}

fn has_words_of_its_own(text: &str, author: &str) -> bool {
    has_words(&text.split_whitespace().filter(|word| !is_reference(word, author)).collect::<String>())
}

pub fn described(alt: Option<&str>) -> Option<&str> {
    alt.map(str::trim).filter(|a| has_words(a) && !DEFAULT_ALT.iter().any(|d| a.eq_ignore_ascii_case(d)))
}

pub fn has_text_to_answer(r: &GenRequest) -> bool {
    has_words_of_its_own(r.post_text, "")
        || r.context.is_some_and(|c| has_words_of_its_own(c, ""))
        || r.media.iter().any(|m| described(m.alt.as_deref()).is_some())
}
