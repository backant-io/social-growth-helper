//! What Research has learned so far: the user's own measured results (What worked patterns, template win rates,
//! reply-structure hit rates), what they retired, and what earlier runs said. Shown in the view and fed into the
//! next run's prompt, so niche trends are weighed against personal results instead of starting from zero.

use super::ResearchRun;
use crate::error::AppResult;
use crate::guard::neutralize;
use crate::replyvoice::repo as voice;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};

/// Earlier runs kept in view and in the prompt.
const RUNS: usize = 5;
/// Published posts on a template with no win before it is flagged as worth retiring.
pub const TEMPLATE_RETIRE_AT: usize = 3;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MetaStat {
    pub id: String,
    pub name: String,
    pub pattern: String,
    pub uses: u32,
    pub measured: u32,
    pub hits: u32,
    pub hit_rate: Option<f64>,
    pub suggest_retire: bool,
    pub retired: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TemplateStat {
    pub id: String,
    pub name: String,
    /// Published posts that used the template.
    pub uses: u32,
    /// Share of measured posts at or above the user's usual (`viral_formats.personal_win_rate`).
    pub win_rate: Option<f64>,
    pub suggest_retire: bool,
    pub retired: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RunSummary {
    pub id: String,
    pub created_at: String,
    pub sample_size: usize,
    pub formats: Vec<String>,
    pub avoid: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Learned {
    /// Own posts with 24h stats.
    pub own_posts: usize,
    pub early: bool,
    /// What worked / didn't, as plain sentences from the user's own posts.
    pub patterns: Vec<String>,
    pub metas: Vec<MetaStat>,
    pub templates: Vec<TemplateStat>,
    /// Recent runs, newest first.
    pub runs: Vec<RunSummary>,
}

/// Counts of what a run weighed besides captured posts.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LearnedFrom {
    pub own_posts: usize,
    pub measured_replies: usize,
    pub prior_runs: usize,
}

impl Learned {
    pub fn learned_from(&self) -> LearnedFrom {
        LearnedFrom {
            own_posts: self.own_posts,
            measured_replies: self.metas.iter().map(|m| m.measured as usize).sum(),
            prior_runs: self.runs.len(),
        }
    }

    /// Names the user retired; Research never proposes them again.
    pub fn retired_names(&self) -> Vec<String> {
        self.metas.iter().filter(|m| m.retired).map(|m| m.name.clone()).chain(self.templates.iter().filter(|t| t.retired).map(|t| t.name.clone())).collect()
    }
}

fn templates(conn: &Connection, profile_id: &str) -> AppResult<Vec<TemplateStat>> {
    let mut st = conn.prepare(
        "SELECT f.id, f.name, f.personal_win_rate, f.status, COUNT(d.id) FROM viral_formats f
         JOIN ogc_drafts d ON d.viral_format_id = f.id AND d.status = 'published'
         WHERE f.profile_id = ?1 GROUP BY f.id
         ORDER BY COALESCE(f.personal_win_rate, 0.5) DESC, COUNT(d.id) DESC, f.name",
    )?;
    let rows = st.query_map([profile_id], |r| {
        let (win_rate, status, uses): (Option<f64>, String, u32) = (r.get(2)?, r.get(3)?, r.get(4)?);
        let retired = status == "archived";
        Ok(TemplateStat {
            id: r.get(0)?,
            name: r.get(1)?,
            uses,
            win_rate,
            suggest_retire: !retired && uses as usize >= TEMPLATE_RETIRE_AT && win_rate == Some(0.0),
            retired,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub fn runs(conn: &Connection, profile_id: &str) -> AppResult<Vec<RunSummary>> {
    let mut st = conn.prepare("SELECT result_json FROM growth_research_runs WHERE profile_id=?1 ORDER BY created_at DESC, rowid DESC LIMIT ?2")?;
    let rows: Vec<String> = st.query_map(params![profile_id, RUNS as i64], |r| r.get(0))?.collect::<Result<_, _>>()?;
    Ok(rows
        .iter()
        .filter_map(|j| serde_json::from_str::<ResearchRun>(j).ok())
        .map(|r| RunSummary { id: r.id, created_at: r.created_at, sample_size: r.sample_size, formats: r.formats.into_iter().map(|f| f.name).collect(), avoid: r.avoid })
        .collect())
}

/// Recounts reply-structure hits from the latest stats, then gathers everything learned. SQLite only.
pub fn load(conn: &Connection, profile_id: &str) -> AppResult<Learned> {
    voice::recompute_hits(conn, profile_id)?;
    let metas = voice::list(conn, profile_id)?
        .into_iter()
        .map(|f| MetaStat {
            hit_rate: f.hit_rate(),
            suggest_retire: f.suggest_retire(),
            id: f.id,
            name: f.name,
            pattern: f.pattern,
            uses: f.uses,
            measured: f.measured,
            hits: f.hits,
            retired: f.retired,
        })
        .collect();
    let ww = crate::growth::what_worked::view(conn, profile_id)?;
    Ok(Learned {
        own_posts: ww.mature_posts,
        early: ww.early,
        patterns: ww.patterns.into_iter().map(|p| p.text).collect(),
        metas,
        templates: templates(conn, profile_id)?,
        runs: runs(conn, profile_id)?,
    })
}

fn pct(v: f64) -> String {
    format!("{}%", (v * 100.0).round() as i64)
}

fn quoted(names: impl Iterator<Item = String>) -> String {
    names.map(|n| format!("\"{}\"", neutralize(&n))).collect::<Vec<_>>().join(", ")
}

/// The prompt section with the user's own accumulated results; empty when nothing has been learned yet.
pub fn prompt_section(l: &Learned) -> String {
    let mut lines: Vec<String> = vec![];
    if !l.patterns.is_empty() {
        let read = if l.early { ", early read" } else { "" };
        lines.push(format!("- Their own posts ({} with 24h stats{read}): {}", l.own_posts, l.patterns.iter().map(|p| neutralize(p)).collect::<Vec<_>>().join(" ")));
    }
    let tpl: Vec<String> = l
        .templates
        .iter()
        .filter(|t| !t.retired)
        .filter_map(|t| t.win_rate.map(|w| format!("\"{}\" beat their usual in {} of posts ({} uses)", neutralize(&t.name), pct(w), t.uses)))
        .collect();
    if !tpl.is_empty() {
        lines.push(format!("- Their templates: {}", tpl.join("; ")));
    }
    let metas: Vec<String> = l
        .metas
        .iter()
        .filter(|m| !m.retired && m.hit_rate.is_some())
        .map(|m| format!("\"{}\" {} of {} measured replies beat their usual", neutralize(&m.name), m.hits, m.measured))
        .collect();
    if !metas.is_empty() {
        lines.push(format!("- Their reply structures: {}", metas.join("; ")));
    }
    let retired = l.retired_names();
    if !retired.is_empty() {
        lines.push(format!("- Retired by the user, never propose these or close variants: {}", quoted(retired.into_iter())));
    }
    if let Some(prev) = l.runs.first() {
        let named = quoted(l.runs.iter().flat_map(|r| r.formats.clone()).collect::<std::collections::BTreeSet<_>>().into_iter());
        let avoid = prev.avoid.iter().map(|a| neutralize(a)).collect::<Vec<_>>().join(" ");
        let mut line = format!("- Earlier research named: {named}. Keep one only if today's trait counts still support it.");
        if !avoid.is_empty() {
            line.push_str(&format!(" Last run said to avoid: {avoid}"));
        }
        lines.push(line);
    }
    if lines.is_empty() {
        return String::new();
    }
    format!(
        "\n\nWhat the user has already learned (their own measured results, not captured posts). Weigh niche trends against it, prefer shapes that work in the niche AND for them, and say so in \"why\" when they agree or clash:\n{}",
        lines.join("\n")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meta(name: &str, measured: u32, hits: u32, retired: bool) -> MetaStat {
        MetaStat {
            id: name.into(),
            name: name.into(),
            pattern: "p".into(),
            uses: measured,
            measured,
            hits,
            hit_rate: (measured >= 3).then_some(hits as f64 / measured as f64),
            suggest_retire: false,
            retired,
        }
    }

    #[test]
    fn prompt_section_is_empty_without_history_and_lists_results_retired_and_prior_runs() {
        let empty = Learned { own_posts: 0, early: true, patterns: vec![], metas: vec![meta("New", 1, 1, false)], templates: vec![], runs: vec![] };
        assert_eq!(prompt_section(&empty), "", "untested formats add nothing");

        let l = Learned {
            own_posts: 7,
            early: true,
            patterns: vec!["Posts with media reached 2.1x your usual.".into(), "Question hooks did worse than statements.".into()],
            metas: vec![meta("Add the missing number", 6, 4, false), meta("Bait question", 5, 0, true)],
            templates: vec![
                TemplateStat { id: "t".into(), name: "Contrarian take".into(), uses: 4, win_rate: Some(0.75), suggest_retire: false, retired: false },
                TemplateStat { id: "u".into(), name: "Question list".into(), uses: 5, win_rate: Some(0.0), suggest_retire: true, retired: true },
            ],
            runs: vec![RunSummary { id: "r".into(), created_at: "2026-12-10T10:00:00Z".into(), sample_size: 30, formats: vec!["Number-led lesson".into()], avoid: vec!["Engagement asks.".into()] }],
        };
        let s = prompt_section(&l);
        assert!(s.contains("Their own posts (7 with 24h stats, early read): Posts with media reached 2.1x"));
        assert!(s.contains("\"Contrarian take\" beat their usual in 75% of posts (4 uses)"));
        assert!(!s.contains("\"Question list\" beat"), "retired templates are not offered as winners");
        assert!(s.contains("\"Add the missing number\" 4 of 6 measured replies"));
        assert!(s.contains("never propose these or close variants: \"Bait question\", \"Question list\""));
        assert!(s.contains("Earlier research named: \"Number-led lesson\"") && s.contains("Last run said to avoid: Engagement asks."));
        assert_eq!(l.learned_from(), LearnedFrom { own_posts: 7, measured_replies: 11, prior_runs: 1 });
    }
}
