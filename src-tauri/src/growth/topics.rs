const FILLER: &[&str] = &["a", "an", "and", "by", "for", "in", "my", "of", "on", "or", "the", "to", "with", "am", "das", "der", "die", "für", "im", "mit", "und", "von"];

fn words(text: &str) -> Vec<String> {
    text.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_string).collect()
}

fn same_word(a: &str, b: &str) -> bool {
    let (short, long) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    let Some(ending) = long.strip_prefix(short) else { return false };
    ending.is_empty() || ending == "s" || (short.chars().count() >= 4 && ending.chars().count() <= 3)
}

pub fn matches_niche(topic: &str, text: &str) -> bool {
    let text = words(text);
    topic.split([',', ';']).any(|topic| {
        let all = words(topic);
        let joined = all.concat();
        let main: Vec<&String> = all.iter().filter(|w| !FILLER.contains(&w.as_str())).collect();
        let found = main.iter().filter(|w| text.iter().any(|t| same_word(w, t))).count();
        !main.is_empty() && (found * 5 >= main.len() * 3 || (all.len() > 1 && text.contains(&joined)))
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
}
