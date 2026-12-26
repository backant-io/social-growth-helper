use crate::drafts::attempts::nfc;
use regex::{Captures, Regex, RegexBuilder};
use serde::Deserialize;
use std::error::Error;
use std::ops::Range;
use std::sync::LazyLock;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Rules {
    link: String,
    plain_domain: String,
    emoji: String,
    light: String,
    names: Vec<(String, String)>,
    link_length: usize,
    emoji_length: usize,
}

struct Counter {
    link: Regex,
    plain_domain: Regex,
    emoji: Regex,
    light: Regex,
    link_length: usize,
    emoji_length: usize,
}

static COUNTER: LazyLock<Counter> = LazyLock::new(|| Counter::read(include_str!("../../src/lib/postLength.rules.json")).unwrap());

fn length_of(captures: &Captures, group: usize) -> usize {
    captures.get(group).map_or(0, |found| found.len())
}

impl Counter {
    fn read(rules: &str) -> Result<Self, Box<dyn Error>> {
        let rules: Rules = serde_json::from_str(rules)?;
        let full = |rule: &str| rules.names.iter().fold(rule.to_string(), |pattern, (name, meaning)| pattern.replace(name, meaning));
        let any_case = |rule: &str| RegexBuilder::new(&full(rule)).case_insensitive(true).build();
        Ok(Self {
            link: any_case(&rules.link)?,
            plain_domain: any_case(&rules.plain_domain)?,
            emoji: Regex::new(&full(&rules.emoji))?,
            light: Regex::new(&full(&rules.light))?,
            link_length: rules.link_length,
            emoji_length: rules.emoji_length,
        })
    }

    fn plain_domains(&self, domain: &str) -> Vec<Range<usize>> {
        let mut found: Vec<Range<usize>> = vec![];
        while let Some(captures) = self.plain_domain.captures_at(domain, found.last().map_or(0, |last| last.end)) {
            let start = captures.get_match().start();
            found.push(start..start + length_of(&captures, 1));
        }
        found
    }

    fn links(&self, text: &str) -> Vec<Range<usize>> {
        let mut links = vec![];
        let mut end = 0;
        while let Some(captures) = self.link.captures_at(text, end) {
            let [before, protocol, domain, path, rest] = [1, 2, 3, 4, 5].map(|group| length_of(&captures, group));
            let start = captures.get_match().start() + before;
            let domain_start = start + protocol;
            end = domain_start + domain + path + rest;
            if protocol > 0 {
                links.push(start..end);
            } else if !captures[1].contains(['-', '_', '.', '/']) {
                let mut plain = self.plain_domains(&text[domain_start..domain_start + domain]);
                if let Some(last) = plain.last_mut().filter(|_| path > 0) {
                    last.end = end - domain_start;
                }
                links.extend(plain.into_iter().map(|link| domain_start + link.start..domain_start + link.end));
            }
        }
        links
    }

    fn words_length(&self, text: &str) -> usize {
        let characters = self.emoji.replace_all(text, "");
        self.emoji.find_iter(text).count() * self.emoji_length + characters.chars().count() * 2 - self.light.find_iter(&characters).count()
    }

    fn length(&self, text: &str) -> usize {
        let links = if text.contains('.') { self.links(text) } else { vec![] };
        let starts = std::iter::once(0).chain(links.iter().map(|link| link.end));
        let ends = links.iter().map(|link| link.start).chain([text.len()]);
        links.len() * self.link_length + starts.zip(ends).map(|(start, end)| self.words_length(&text[start..end])).sum::<usize>()
    }
}

pub fn post_length(text: &str) -> usize {
    COUNTER.length(&nfc(text.trim()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Deserialize)]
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
