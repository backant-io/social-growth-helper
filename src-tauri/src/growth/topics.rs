const FILLER: &[&str] = &["a", "an", "and", "by", "for", "in", "my", "of", "on", "or", "the", "to", "with", "am", "das", "der", "die", "für", "im", "mit", "und", "von"];
const NOT_PLURAL: &[&str] = &["its", "news", "saas"];

fn has_no_spaces(c: char) -> bool {
    matches!(c, '\u{0e00}'..='\u{0eff}' | '\u{1000}'..='\u{109f}' | '\u{1780}'..='\u{17ff}' | '\u{3040}'..='\u{9fff}' | '\u{ac00}'..='\u{d7af}' | '\u{f900}'..='\u{faff}' | '\u{20000}'..='\u{323af}')
}

fn words(text: &str) -> Vec<String> {
    let mut words: Vec<String> = vec![];
    let mut script = None;
    for c in text.to_lowercase().chars() {
        let next = c.is_alphanumeric().then(|| has_no_spaces(c));
        match words.last_mut() {
            Some(word) if next.is_some() && next == script => word.push(c),
            _ if next.is_some() => words.push(c.to_string()),
            _ => {}
        }
        script = next;
    }
    words
}

fn without_s(word: &str) -> &str {
    word.strip_suffix('s').filter(|one| one.chars().count() >= 2 && !one.ends_with('s') && !NOT_PLURAL.contains(&word)).unwrap_or(word)
}

fn singular(word: &str) -> String {
    let one = without_s(word);
    one.strip_suffix("ie").map_or_else(|| one.to_string(), |stem| format!("{stem}y"))
}

fn is_about(topic: &str, word: &str) -> bool {
    if topic.contains(has_no_spaces) {
        return word.contains(topic);
    }
    if singular(topic) == singular(word) {
        return true;
    }
    let (topic, word) = (without_s(topic), without_s(word));
    let length = topic.chars().count();
    if let Some(ending) = word.strip_prefix(topic) {
        return length >= 5 || (length == 4 && (matches!(ending, "n" | "ed" | "ing") || ending.chars().count() >= 4));
    }
    let shorter = |ending| topic.strip_suffix(ending).is_some_and(|stem| stem.chars().count() >= 5 && stem == word);
    ["e", "n", "en"].into_iter().any(shorter) || (length >= 8 && word.contains(topic))
}

pub fn matches_niche(topic: &str, text: &str) -> bool {
    let text = words(text);
    topic.split([',', ';']).any(|topic| {
        let all = words(topic);
        let joined = all.concat();
        let main: Vec<&String> = all.iter().filter(|w| !FILLER.contains(&w.as_str())).collect();
        let found = main.iter().filter(|w| text.iter().any(|t| is_about(w, t))).count();
        !main.is_empty() && (found * 5 >= main.len() * 3 || (all.len() > 1 && text.iter().any(|t| is_about(&joined, t))))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn niche_matching_uses_phrases_or_all_words() {
        assert!(matches_niche("rust", "Learning Rust this week"));
        assert!(matches_niche("local-first software", "My local-first sync software broke"));
        assert!(matches_niche("indie hacking", "indie folks love hacking on weekends"));
        assert!(!matches_niche("indie hacking", "indie music"));
        assert!(!matches_niche("  ", "anything"));
        assert!(!matches_niche("rust", "I trust this team"), "part of a different word");
        assert!(!matches_niche("AI", "He said it again"), "short topics match a complete word only");
        assert!(matches_niche("AI", "AI wrote this") && matches_niche("AI agents", "An agent with AI inside"));
        assert!(matches_niche("startups", "Our startup died") && matches_niche("indie hacking", "#indiehacking is lonely"));
        assert!(matches_niche("AI coding tools for developers", "Which coding tools do developers pay for?"), "most words of a long topic");
        assert!(!matches_niche("AI coding tools for developers", "Which tools do you pay for?"));
        assert!(matches_niche("marketing, SaaS", "We moved our SaaS to annual plans"), "a list in one field");
    }

    #[test]
    fn a_shorter_word_with_a_different_meaning_is_not_the_topic() {
        for (topic, text) in [
            ("startups", "Start your morning with a glass of water"),
            ("startup", "Five star hotel, bad breakfast"),
            ("founders", "I found my keys under the sofa today"),
            ("marketing", "The market is closed today"),
            ("news", "A new day, a new coffee"),
            ("IT", "The dog lost its ball"),
            ("planes", "My plan for today"),
            ("real estate", "I really like this estate of mind"),
            ("Meta", "Heavy metal is back"),
            ("earnings", "Learning to cook this year"),
        ] {
            assert!(!matches_niche(topic, text), "{topic}: {text}");
        }
    }

    #[test]
    fn plurals_compounds_hashtags_and_text_without_spaces_are_the_topic() {
        for (topic, text) in [
            ("rust", "Three years of #rustlang"),
            ("Software", "Softwareentwicklung ist Teamarbeit"),
            ("Marketing", "Unsere Marketingstrategie für 2027"),
            ("Marketing", "Onlinemarketing ohne Budget"),
            ("Projekte", "Ein Projekt pro Woche"),
            ("Projekt", "Drei Projekte in einem Jahr"),
            ("agencies", "How our agency found its first client"),
            ("movies", "The best movie of the year"),
            ("VC", "Two VCs said no"),
            ("indie", "Lunch with ten #indiehackers"),
            ("SaaS", "#saastools that I pay for"),
            ("crypto", "A cryptocurrency for coffee"),
            ("indie hacking", "#indiehackingtips for January"),
            ("人工知能", "今日から人工知能の開発を始めました"),
            ("AI", "今日はAIで記事を書いた"),
            ("개발자", "오늘 개발자들과 이야기했다"),
        ] {
            assert!(matches_niche(topic, text), "{topic}: {text}");
        }
    }
}
