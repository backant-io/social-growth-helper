use crate::drafts::attempts::nfc;
use regex::Regex;
use std::sync::LazyLock;

const LINK_LENGTH: usize = 23;
const EMOJI_LENGTH: usize = 2;

struct Patterns {
    link: Regex,
    emoji_with_parts: Regex,
}

static PATTERNS: LazyLock<Patterns> = LazyLock::new(|| {
    let link_character = r"[a-z0-9!*'();:=+,.$/%#\[\]\-_~@&?|\u{c0}-\u{24f}\u{400}-\u{4ff}]";
    let link_end = r"[a-z0-9=_#/+\-&\u{c0}-\u{24f}\u{400}-\u{4ff}]";
    let domain_ends = "com|org|net|edu|gov|info|biz|io|ai|app|dev|co|me|xyz|tech|shop|blog|site|online|store|cloud|news|page|link|tv|gg|fm|ly|to|us|uk|ca|au|de|at|ch|fr|es|it|nl|be|eu|se|no|dk|fi|pl|pt|ie|br|mx|in|jp|kr|cn|ru|ua|tr";
    let emoji_style = r"(?:\p{Emoji_Modifier}|\u{fe0f}|[\u{e0020}-\u{e007f}]+)";
    let joined_emoji = format!(r"\u{{200d}}\p{{Extended_Pictographic}}{emoji_style}?");
    let [link, emoji_with_parts] = [
        format!(r"(?i)(?:https?://{link_character}*{link_end}|(?:[a-z0-9](?:[a-z0-9\-]*[a-z0-9])?\.)+(?:{domain_ends})(?:/(?:{link_character}*{link_end})?)?)($|[^a-z0-9\-])"),
        format!(r"\p{{Regional_Indicator}}\p{{Regional_Indicator}}|[0-9#*]\u{{fe0f}}?\u{{20e3}}|\p{{Extended_Pictographic}}(?:{emoji_style}(?:{joined_emoji})*|(?:{joined_emoji})+)"),
    ]
    .map(|pattern| Regex::new(&pattern).unwrap());
    Patterns { link, emoji_with_parts }
});

fn character_length(character: char) -> usize {
    match character {
        '\u{0}'..='\u{10ff}' | '\u{2000}'..='\u{200d}' | '\u{2010}'..='\u{201f}' | '\u{2032}'..='\u{2037}' => 1,
        _ => 2,
    }
}

pub fn post_length(text: &str) -> usize {
    let Patterns { link, emoji_with_parts } = &*PATTERNS;
    let all = nfc(text.trim());
    let words = link.replace_all(&all, "$1");
    let characters = emoji_with_parts.replace_all(&words, "");
    link.find_iter(&all).count() * LINK_LENGTH + emoji_with_parts.find_iter(&words).count() * EMOJI_LENGTH + characters.chars().map(character_length).sum::<usize>()
}

#[cfg(test)]
mod tests {
    use super::post_length;

    #[derive(serde::Deserialize)]
    struct Case {
        why: String,
        text: String,
        length: usize,
    }

    #[test]
    fn a_text_counts_as_in_the_text_field_and_on_x() {
        let cases: Vec<Case> = serde_json::from_str(include_str!("../../src/lib/postLength.cases.json")).unwrap();
        assert!(cases.len() > 30);
        for Case { why, text, length } in cases {
            assert_eq!(post_length(&text), length, "{why}");
        }
    }
}
