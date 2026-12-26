use super::spec::{ChartType, MAX_WINDOW_DAYS};

pub fn chart_name(chart: ChartType) -> &'static str {
    match chart {
        ChartType::Kpi => "one number",
        ChartType::Line => "a line chart",
        ChartType::Bar => "a bar chart",
        ChartType::Table => "a table",
        ChartType::StackedBar => "a stacked bar chart",
        ChartType::Heatmap => "a heatmap",
        ChartType::Scatter => "a scatter chart",
        ChartType::Funnel => "a funnel",
    }
}

pub fn detect_window_days(lower: &str) -> Option<u32> {
    let words: Vec<&str> = lower.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let named = words.iter().enumerate().find_map(|(i, word)| {
        let digits = word.trim_end_matches(|c: char| c.is_ascii_alphabetic());
        let count: u32 = digits.parse().ok()?;
        let unit = Some(&word[digits.len()..]).filter(|u| !u.is_empty()).or(words.get(i + 1).copied())?;
        match unit {
            "d" | "day" | "days" => Some(count),
            "w" | "week" | "weeks" => count.checked_mul(7),
            "month" | "months" => count.checked_mul(30),
            _ => None,
        }
    });
    let phrase = [("last week", 7), ("last month", 30), ("quarter", 90), ("year", 365)];
    named.or_else(|| phrase.iter().find(|(p, _)| lower.contains(p)).map(|(_, days)| *days)).filter(|days| (1..=MAX_WINDOW_DAYS).contains(days))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_names_its_days_in_the_words_of_the_user() {
        for (text, days) in [
            ("last 7d", Some(7)),
            ("only the last 14 days", Some(14)),
            ("the last 2 weeks", Some(14)),
            ("3 months of replies", Some(90)),
            ("last week", Some(7)),
            ("this quarter", Some(90)),
            ("one value per week", None),
            ("top 5 posts", None),
            ("900 days", None),
            ("0 days", None),
        ] {
            assert_eq!(detect_window_days(text), days, "{text}");
        }
    }
}
