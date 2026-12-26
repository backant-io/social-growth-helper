use super::spec::{AllowedView, ChartType, WidgetSpec, MAX_WINDOW_DAYS};

const NUMBER_WORDS: [(&str, u32); 12] = [
    ("one", 1),
    ("two", 2),
    ("three", 3),
    ("four", 4),
    ("five", 5),
    ("six", 6),
    ("seven", 7),
    ("ten", 10),
    ("fourteen", 14),
    ("thirty", 30),
    ("sixty", 60),
    ("ninety", 90),
];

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
        let spelled = NUMBER_WORDS.iter().find(|(name, _)| name == word).map(|(_, count)| (*count, ""));
        let (count, rest) = spelled.or_else(|| Some((digits.parse().ok()?, &word[digits.len()..])))?;
        let unit = Some(rest).filter(|u| !u.is_empty()).or(words.get(i + 1).copied())?;
        match unit {
            "h" | "hour" | "hours" if i > 0 && matches!(words[i - 1], "last" | "past") => Some(count.div_ceil(24)),
            "d" | "day" | "days" => Some(count),
            "w" | "week" | "weeks" => count.checked_mul(7),
            "month" | "months" => count.checked_mul(30),
            _ => None,
        }
    });
    let phrase = [("last week", 7), ("past week", 7), ("this week", 7), ("last month", 30), ("past month", 30), ("this month", 30), ("quarter", 90), ("year", 365)];
    named.or_else(|| phrase.iter().find(|(p, _)| lower.contains(p)).map(|(_, days)| *days)).filter(|days| (1..=MAX_WINDOW_DAYS).contains(days))
}

pub fn follows_the_page(lower: &str) -> bool {
    lower.contains("the page") && ["follow", "same", "days of"].iter().any(|word| lower.contains(word))
}

fn last_days(days: u32) -> String {
    if days == 1 { "the last day".into() } else { format!("the last {days} days") }
}

pub fn own_days(view: AllowedView, days: u32) -> String {
    match (view, days) {
        (AllowedView::VAnalyticsAccountOverview, 7) => "always 7 days".into(),
        (AllowedView::VAnalyticsAccountOverview, _) => "always 4 weeks".into(),
        _ => format!("always {}", last_days(days)),
    }
}

pub fn summary_of(spec: &WidgetSpec, window_days: u32, text: &str) -> String {
    if spec.view == AllowedView::VAnalyticsAccountOverview {
        return text.into();
    }
    format!("Data of {}. {text}", last_days(window_days)).trim_end().into()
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
            ("this week", Some(7)),
            ("last seven days", Some(7)),
            ("last 48 hours", Some(2)),
            ("the past 24h", Some(1)),
            ("only replies within 3 hours", None),
            ("one value for each day", None),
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
