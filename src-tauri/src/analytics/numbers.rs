use serde_json::Value;

fn suffix_multiplier(word: &str) -> Option<f64> {
    match word.trim_end_matches('.') {
        "k" | "tsd" => Some(1_000.0),
        "m" | "mio" => Some(1_000_000.0),
        "b" | "mrd" => Some(1_000_000_000.0),
        _ => None,
    }
}

fn groups_thousands_with_dots(number: &str) -> bool {
    let mut groups = number.trim_start_matches('-').split('.');
    let starts_like_a_group = groups.next().is_some_and(|g| (1..=3).contains(&g.len()));
    let rest: Vec<&str> = groups.collect();
    starts_like_a_group && !rest.is_empty() && rest.iter().all(|g| g.len() == 3)
}

fn parse_count_token(token: &str, next_word: Option<&str>) -> Option<i64> {
    let count = token.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '-').to_lowercase();
    let number = count.trim_end_matches(|c: char| c.is_ascii_alphabetic());
    let suffix = &count[number.len()..];
    let multiplier = if suffix.is_empty() { next_word.and_then(|w| suffix_multiplier(&w.to_lowercase())) } else { Some(suffix_multiplier(suffix)?) };
    let plain = match multiplier {
        Some(_) => number.replace(',', "."),
        None if groups_thousands_with_dots(number) => number.replace('.', ""),
        None => number.replace(',', ""),
    };
    let value: f64 = plain.parse().ok()?;
    Some((value * multiplier.unwrap_or(1.0)).round() as i64)
}

pub fn parse_compact_count(raw: &str) -> Option<i64> {
    let words: Vec<&str> = raw.split_whitespace().collect();
    words.iter().enumerate().filter(|(_, word)| !word.contains('%')).find_map(|(i, word)| parse_count_token(word, words.get(i + 1).copied()))
}

pub fn parse_percent(raw: &str) -> Option<f64> {
    let mut fallback: Option<f64> = None;
    for token in raw.split_whitespace() {
        let stripped = token.trim_matches(|c: char| !c.is_ascii_digit() && c != '.' && c != '-' && c != '+' && c != '%');
        if stripped.is_empty() {
            continue;
        }
        let is_signed_delta = stripped.starts_with('+') || stripped.starts_with('-');
        let num = stripped.trim_end_matches('%');
        if let Ok(v) = num.parse::<f64>() {
            let rounded = (v * 100.0).round() / 100.0;
            if !is_signed_delta {
                return Some(rounded);
            }
            if fallback.is_none() {
                fallback = Some(rounded);
            }
        }
    }
    fallback
}

pub(super) fn find_number_by_keys(val: &Value, keys: &[&str]) -> Option<f64> {
    match val {
        Value::Object(map) => {
            for k in keys {
                if let Some(v) = map.get(*k) {
                    if let Some(n) = v.as_f64() {
                        return Some(n);
                    }
                    if let Some(s) = v.as_str() {
                        if let Some(p) = parse_percent(s) {
                            return Some(p);
                        }
                        if let Some(c) = parse_compact_count(s) {
                            return Some(c as f64);
                        }
                    }
                }
            }
            for v in map.values() {
                if let Some(found) = find_number_by_keys(v, keys) {
                    return Some(found);
                }
            }
            None
        }
        Value::Array(arr) => {
            for v in arr {
                if let Some(found) = find_number_by_keys(v, keys) {
                    return Some(found);
                }
            }
            None
        }
        _ => None,
    }
}

pub(super) fn find_int_by_keys(val: &Value, keys: &[&str]) -> Option<i64> {
    find_number_by_keys(val, keys).map(|f| f.round() as i64)
}

pub(super) fn extract_labeled_metric(text: &str, label: &str) -> Option<String> {
    let want = label.to_lowercase();
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    for (idx, line) in lines.iter().enumerate() {
        if line.to_lowercase() == want {
            let collected: Vec<&str> = lines
                .iter()
                .skip(idx + 1)
                .take(3)
                .copied()
                .filter(|l| l.chars().any(|c| c.is_ascii_digit()))
                .collect();
            if !collected.is_empty() {
                return Some(collected.join(" "));
            }
        }
    }
    let has_digit = |l: &&str| l.chars().any(|c| c.is_ascii_digit());
    let is_verified_count = |l: &str| l.contains("verif") && !want.contains("verif");
    lines.iter().enumerate().find_map(|(idx, line)| {
        let lower = line.to_lowercase();
        let at = lower.find(&want).filter(|_| !is_verified_count(&lower))?;
        let same_line = lower.get(at + want.len()..).map(str::trim);
        same_line.into_iter().chain(lines.iter().skip(idx + 1).take(2).copied()).find(has_digit).map(ToString::to_string)
    })
}

fn same_metric(kind: &str, name: &str) -> bool {
    let letters = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>();
    letters(kind) == letters(name)
}

pub(super) fn grid_metric(val: &Value, names: &[&str]) -> Option<i64> {
    match val {
        Value::Object(map) => {
            let kind = map.get("metric_type").and_then(Value::as_str);
            if kind.is_some_and(|kind| names.iter().any(|name| same_metric(kind, name))) {
                let value = map.get("metric_value")?;
                return value.as_f64().map(|n| n.round() as i64).or_else(|| value.as_str().and_then(parse_compact_count));
            }
            map.values().find_map(|v| grid_metric(v, names))
        }
        Value::Array(items) => items.iter().find_map(|v| grid_metric(v, names)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_compact_counts_and_percentages() {
        assert_eq!(parse_compact_count("1.2K Views"), Some(1200));
        assert_eq!(parse_compact_count("3.4M"), Some(3_400_000));
        assert_eq!(parse_compact_count("1,234 Likes"), Some(1234));
        assert_eq!(parse_compact_count("+18% 142.3K"), Some(142_300));
        assert_eq!(parse_compact_count("+127"), Some(127));
        assert_eq!(parse_compact_count("-14"), Some(-14));
        assert_eq!(parse_percent("4.25%"), Some(4.25));
        assert_eq!(parse_percent("+0.5% 4.25%"), Some(4.25));
    }

    #[test]
    fn reads_counts_in_english_and_german_notation() {
        for (raw, want) in [
            ("4,510 Followers", 4_510),
            ("4.510 Follower", 4_510),
            ("1.234.567 Follower", 1_234_567),
            ("12.5K Followers", 12_500),
            ("12,5 Tsd. Follower", 12_500),
            ("1,2\u{a0}Mio. Follower", 1_200_000),
            ("-1,204", -1_204),
        ] {
            assert_eq!(parse_compact_count(raw), Some(want), "{raw}");
        }
    }

    #[test]
    fn a_label_never_takes_the_number_of_a_longer_label() {
        let text = "Verified followers\n527\nImpressions\n49.6K";
        assert_eq!(extract_labeled_metric(text, "Followers"), None);
        assert_eq!(extract_labeled_metric(&format!("{text}\nFollowers\n2,157"), "Followers").as_deref(), Some("2,157"));
        assert_eq!(extract_labeled_metric(&format!("{text}\nFollowers 2,157"), "Followers").as_deref(), Some("2,157"));
    }
}
