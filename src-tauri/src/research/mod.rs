//! Growth hacking > Research: which post shapes are working in the user's niches right now, and what reply
//! structures fit them. Reads only posts already captured on this machine (Scout feed and viral candidates),
//! so opening or running it never loads an X page. Rust computes every number; the model only names and
//! phrases the patterns, and anything that repeats a captured post is dropped.

pub mod commands;
pub mod learned;
pub mod template;
#[cfg(test)]
mod topic_tests;

use crate::error::{AppError, AppResult};
use crate::formats::llm::{JsonRequest, LlmError, StructuredLlm, TASK_FORMAT_EXTRACTION};
use crate::growth::topics::matches_niche;
use crate::guard::{extract_json, leaks, neutralize, FENCE_CLOSE, FENCE_OPEN, UNTRUSTED_RULES};
use crate::replyvoice::repo::{self as voice, NewFormat};
use crate::storage::repo as settings;
use crate::util::{new_id, now_rfc3339};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::sync::Mutex;

const MAX_SAMPLES: usize = 600;
pub const MIN_POSTS: usize = 8;
const MAX_EXAMPLES: usize = 12;
const MIN_BUCKET: usize = 5;
const MAX_FORMATS: usize = 5;
const MAX_METAS: usize = 5;
const MAX_AVOID: usize = 3;
const LEAK_WINDOW: usize = 24;
const TOPIC_LIMIT: usize = 300;

const BAIT: &[&str] = &[
    "reply yes",
    "reply with",
    "comment yes",
    "comment below",
    "drop your",
    "rt if",
    "retweet if",
    "like if",
    "like this if",
    "follow me",
    "follow for",
    "tag a friend",
    "tag someone",
    "for the link",
    "and i'll send",
    "and i'll dm",
];
const CONTRARIAN: &[&str] = &["unpopular opinion", "hot take", "stop ", "nobody ", "no one ", "wrong", "overrated", "myth", "lie "];

#[derive(Debug, Clone, PartialEq)]
pub struct Sample {
    pub platform_post_id: String,
    pub text: String,
    pub followers: Option<u64>,
    pub has_media: bool,
    pub likes: u64,
    pub reposts: u64,
    pub replies: u64,
    pub bookmarks: u64,
    pub views: Option<u64>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct StoredMetrics {
    likes: u64,
    reposts: u64,
    replies: u64,
    bookmarks: u64,
    views: Option<u64>,
}

impl Sample {
    /// Replies stay strongest; saves (bookmarks) outrank likes by a wider margin (X favors save intent).
    pub fn weighted(&self) -> f64 {
        5.0 * self.replies as f64 + self.reposts as f64 + 3.5 * self.bookmarks as f64 + 0.7 * self.likes as f64
    }

    /// Performance comparable across account sizes: per 1k views when views are known, else per follower.
    pub fn strength(&self) -> f64 {
        match (self.views, self.followers) {
            (Some(v), _) if v >= 200 => self.weighted() * 1000.0 / v as f64,
            (_, Some(f)) => self.weighted() * 1000.0 / (f.max(200) as f64 * 10.0),
            _ => self.weighted() / 10.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Features {
    pub hook: &'static str,
    pub length: &'static str,
    pub media: bool,
    pub link: bool,
    pub bait: bool,
    pub hashtags: usize,
}

/// Deterministic shape of a post: how the first line opens, length band, media, links, and engagement asks.
pub fn features(text: &str, has_media: bool) -> Features {
    let lower = text.to_lowercase();
    let first = lower.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
    let hook = if first.starts_with("1.") || first.starts_with("1)") || lower.lines().filter(|l| l.trim_start().starts_with(['-', '•'])).count() >= 3 {
        "list"
    } else if CONTRARIAN.iter().any(|w| first.contains(w)) {
        "contrarian"
    } else if first.chars().any(|c| c.is_ascii_digit()) {
        "number"
    } else if first.ends_with('?') {
        "question"
    } else if first.starts_with("i ") || first.starts_with("i'") || first.starts_with("we ") {
        "story"
    } else {
        "statement"
    };
    let n = text.chars().count();
    let length = match n {
        0..=79 => "short",
        80..=199 => "medium",
        200..=280 => "full",
        _ => "long",
    };
    Features {
        hook,
        length,
        media: has_media,
        link: lower.contains("http://") || lower.contains("https://"),
        bait: BAIT.iter().any(|b| lower.contains(b)),
        hashtags: text.split_whitespace().filter(|w| w.starts_with('#') && w.len() > 1).count(),
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Bucket {
    /// Plain label, e.g. `Opens with a number`.
    pub label: String,
    pub top: usize,
    pub top_size: usize,
    pub rest: usize,
    pub rest_size: usize,
}

impl Bucket {
    pub fn lift(&self) -> f64 {
        let t = self.top as f64 / self.top_size.max(1) as f64;
        let r = (self.rest as f64 + 0.5) / (self.rest_size as f64 + 1.0);
        t / r
    }
}

fn trait_labels(f: &Features) -> Vec<&'static str> {
    let mut v = vec![match f.hook {
        "list" => "Opens a list",
        "contrarian" => "Contrarian first line",
        "number" => "Opens with a number",
        "question" => "Opens with a question",
        "story" => "Opens with a personal story",
        _ => "Plain statement opener",
    }];
    v.push(match f.length {
        "short" => "Under 80 characters",
        "medium" => "80 to 200 characters",
        "full" => "200 to 280 characters",
        _ => "Long post",
    });
    if f.media {
        v.push("Has an image or video");
    }
    if f.link {
        v.push("Has a link");
    }
    if f.bait {
        v.push("Asks for engagement");
    }
    if f.hashtags >= 3 {
        v.push("Three or more hashtags");
    }
    v
}

/// Splits samples into the top fifth by strength and the rest, and counts each trait in both halves.
/// Only traits seen in at least `MIN_BUCKET` posts are returned, strongest lift first.
pub fn buckets(samples: &[Sample]) -> (Vec<Sample>, Vec<Bucket>) {
    let mut sorted = samples.to_vec();
    sorted.sort_by(|a, b| b.strength().partial_cmp(&a.strength()).unwrap_or(std::cmp::Ordering::Equal));
    let top_n = (sorted.len() / 5).max(3).min(sorted.len());
    let (top, rest) = sorted.split_at(top_n);
    let mut labels: Vec<&'static str> = vec![];
    let count = |set: &[Sample], label: &str| set.iter().filter(|s| trait_labels(&features(&s.text, s.has_media)).contains(&label)).count();
    for s in &sorted {
        for l in trait_labels(&features(&s.text, s.has_media)) {
            if !labels.contains(&l) {
                labels.push(l);
            }
        }
    }
    let mut out: Vec<Bucket> = labels
        .into_iter()
        .map(|l| Bucket { label: l.to_string(), top: count(top, l), top_size: top.len(), rest: count(rest, l), rest_size: rest.len() })
        .filter(|b| b.top + b.rest >= MIN_BUCKET)
        .collect();
    out.sort_by(|a, b| b.lift().partial_cmp(&a.lift()).unwrap_or(std::cmp::Ordering::Equal));
    (top.to_vec(), out)
}

/// Topic terms: the user's comma-separated topic, else their niche topics. Empty means "every captured post".
pub fn topic_terms(conn: &Connection, profile_id: &str, topic: &str) -> Vec<String> {
    let given: Vec<String> = topic.split(',').map(|t| t.trim().to_lowercase()).filter(|t| t.chars().count() >= 2).collect();
    if !given.is_empty() {
        return given;
    }
    settings::get_preferences(conn, profile_id)
        .ok()
        .flatten()
        .map(|p| p.niche_topics.into_iter().map(|t| t.trim().to_lowercase()).filter(|t| !t.is_empty()).collect())
        .unwrap_or_default()
}

pub fn gather(conn: &Connection, profile_id: &str, terms: &[String]) -> AppResult<Vec<Sample>> {
    let mut st = conn.prepare(
        "SELECT platform_post_id, text, author_followers, has_media, metrics_at_capture_json, first_seen_at FROM observed_posts WHERE profile_id=?1
         UNION ALL
         SELECT c.platform_post_id, c.text, c.author_followers, c.media_json <> '[]', c.metrics_json, c.created_at FROM format_candidates c
         WHERE c.profile_id=?1 AND NOT EXISTS (SELECT 1 FROM observed_posts o WHERE o.profile_id=c.profile_id AND o.platform_post_id=c.platform_post_id)
         ORDER BY 6 DESC",
    )?;
    let rows = st.query_map([profile_id], |r| {
        let m: StoredMetrics = serde_json::from_str(&r.get::<_, String>(4)?).unwrap_or_default();
        Ok(Sample {
            platform_post_id: r.get(0)?,
            text: r.get(1)?,
            followers: r.get::<_, Option<i64>>(2)?.and_then(|f| u64::try_from(f).ok()),
            has_media: r.get::<_, i64>(3)? != 0,
            likes: m.likes,
            reposts: m.reposts,
            replies: m.replies,
            bookmarks: m.bookmarks,
            views: m.views.filter(|v| *v > 0),
        })
    })?;
    let is_on_topic = |s: &Sample| s.text.trim().chars().count() >= 20 && (terms.is_empty() || terms.iter().any(|t| matches_niche(t, &s.text)));
    let on_topic = rows.filter(|row| row.as_ref().map_or(true, is_on_topic)).take(MAX_SAMPLES);
    Ok(on_topic.collect::<Result<_, _>>()?)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResearchFormat {
    pub name: String,
    pub structure: String,
    pub why: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CommentMeta {
    pub name: String,
    pub pattern: String,
    pub when_to_use: String,
    pub why_it_works: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResearchRun {
    pub id: String,
    pub created_at: String,
    pub terms: Vec<String>,
    pub sample_size: usize,
    pub top_size: usize,
    pub buckets: Vec<Bucket>,
    pub formats: Vec<ResearchFormat>,
    pub comment_metas: Vec<CommentMeta>,
    pub avoid: Vec<String>,
    /// Indices of `comment_metas` already added to the reply voice.
    #[serde(default)]
    pub added: Vec<usize>,
    /// What the run weighed besides captured posts: own measured posts and replies, and earlier runs.
    #[serde(default)]
    pub learned_from: learned::LearnedFrom,
}

const SYSTEM: &str = "You study posts on X that out-performed in one niche and describe what is working at the META level, so the user can write original posts and replies in the same shapes. \
X's ranker weighs replies, quotes and shares far above likes, discounts engagement from small rings of heavy engagers, penalizes posts that ask for engagement, and labels AI slop. \
Describe structures, never content: no names, handles, brands, quotes, numbers or distinctive phrases from the posts. Put every specific in a [bracketed slot]. \
Comment structures must add something (a concrete detail, a trade-off, one specific question, a sharper restatement), never praise or agreement alone, never ask for follows or likes. \
Base every claim on the trait counts you are given; do not invent statistics.";

fn build_user(terms: &[String], sample_size: usize, top: &[Sample], buckets: &[Bucket], history: &str) -> String {
    let examples: Vec<serde_json::Value> = top
        .iter()
        .take(MAX_EXAMPLES)
        .map(|s| serde_json::json!({ "post": neutralize(&s.text), "replies": s.replies, "saves": s.bookmarks, "likes": s.likes }))
        .collect();
    let traits: Vec<serde_json::Value> = buckets
        .iter()
        .map(|b| serde_json::json!({ "trait": b.label, "in_top": format!("{}/{}", b.top, b.top_size), "in_rest": format!("{}/{}", b.rest, b.rest_size) }))
        .collect();
    let niche = if terms.is_empty() { "the user's feed".to_string() } else { terms.join(", ") };
    format!(
        "Niche: {niche}\nPosts compared: {sample_size}; top performers: {}.\nTrait counts (top vs rest): {}\n\nTop performers:\n{FENCE_OPEN}\n{}\n{FENCE_CLOSE}{history}\n\n\
Return only JSON: {{\"formats\":[{{\"name\":\"2-5 words\",\"structure\":\"the post shape in one or two sentences with [slots]\",\"why\":\"one sentence tied to the trait counts\"}}],\
\"comment_metas\":[{{\"name\":\"2-5 words\",\"pattern\":\"the reply shape with [slots]\",\"when_to_use\":\"the kind of post it suits\",\"why_it_works\":\"one short sentence\"}}],\
\"avoid\":[\"one short sentence each\"]}} with at most {MAX_FORMATS} formats, {MAX_METAS} comment_metas and {MAX_AVOID} avoid lines.",
        top.len().min(MAX_EXAMPLES),
        serde_json::to_string(&traits).unwrap_or_default(),
        serde_json::to_string_pretty(&examples).unwrap_or_default()
    )
}

fn clip(s: &str, max: usize) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(max).collect()
}

/// Typed, bounded results from the model's answer, minus anything that repeats a captured post.
pub fn parse(text: &str, sources: &[Sample]) -> (Vec<ResearchFormat>, Vec<CommentMeta>, Vec<String>) {
    let Some(v) = extract_json(text) else { return (vec![], vec![], vec![]) };
    let leaked = |fields: &[&String]| sources.iter().any(|s| fields.iter().any(|f| leaks(f, &s.text, LEAK_WINDOW)));
    let field = |item: &serde_json::Value, k: &str, max: usize| item.get(k).and_then(|x| x.as_str()).map(|s| clip(s, max)).unwrap_or_default();
    let arr = |k: &str| v.get(k).and_then(|x| x.as_array()).cloned().unwrap_or_default();

    let mut formats: Vec<ResearchFormat> = vec![];
    for item in arr("formats") {
        let f = ResearchFormat { name: field(&item, "name", 60), structure: field(&item, "structure", 320), why: field(&item, "why", 200) };
        if f.name.chars().count() < 2 || f.structure.chars().count() < 12 || leaked(&[&f.name, &f.structure, &f.why]) || formats.iter().any(|o| o.name.eq_ignore_ascii_case(&f.name)) {
            continue;
        }
        formats.push(f);
        if formats.len() == MAX_FORMATS {
            break;
        }
    }
    let mut metas: Vec<CommentMeta> = vec![];
    for item in arr("comment_metas") {
        let m = CommentMeta {
            name: field(&item, "name", 60),
            pattern: field(&item, "pattern", 320),
            when_to_use: field(&item, "when_to_use", 160),
            why_it_works: field(&item, "why_it_works", 200),
        };
        if m.name.chars().count() < 2 || m.pattern.chars().count() < 12 || leaked(&[&m.name, &m.pattern, &m.when_to_use, &m.why_it_works]) || metas.iter().any(|o| o.name.eq_ignore_ascii_case(&m.name)) {
            continue;
        }
        if features(&m.pattern, false).bait {
            continue;
        }
        metas.push(m);
        if metas.len() == MAX_METAS {
            break;
        }
    }
    let avoid: Vec<String> = arr("avoid")
        .iter()
        .filter_map(|x| x.as_str().map(|s| clip(s, 200)))
        .filter(|s| s.chars().count() >= 8 && !leaked(&[s]))
        .take(MAX_AVOID)
        .collect();
    (formats, metas, avoid)
}

fn save(conn: &Connection, profile_id: &str, run: &ResearchRun) -> AppResult<()> {
    let json = serde_json::to_string(run).map_err(|e| AppError::Other(e.to_string()))?;
    let niches = serde_json::to_string(&run.terms).unwrap_or_else(|_| "[]".into());
    conn.execute(
        "INSERT INTO growth_research_runs (id, profile_id, created_at, niches_json, result_json) VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(id) DO UPDATE SET result_json = excluded.result_json",
        params![run.id, profile_id, run.created_at, niches, json],
    )?;
    Ok(())
}

pub fn last(conn: &Connection, profile_id: &str) -> AppResult<Option<ResearchRun>> {
    let json: Option<String> = conn
        .query_row("SELECT result_json FROM growth_research_runs WHERE profile_id=?1 ORDER BY created_at DESC, rowid DESC LIMIT 1", [profile_id], |r| r.get(0))
        .optional()?;
    Ok(json.and_then(|j| serde_json::from_str(&j).ok()))
}

fn get(conn: &Connection, profile_id: &str, id: &str) -> AppResult<Option<ResearchRun>> {
    let json: Option<String> = conn
        .query_row("SELECT result_json FROM growth_research_runs WHERE profile_id=?1 AND id=?2", params![profile_id, id], |r| r.get(0))
        .optional()?;
    Ok(json.and_then(|j| serde_json::from_str(&j).ok()))
}

#[derive(Debug, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Outcome {
    Done { run: Box<ResearchRun> },
    TooFewPosts { found: usize },
}

/// Compares captured posts in the niche, asks the model to name the shapes, and stores the run.
pub async fn run(db: &Mutex<Connection>, profile_id: &str, llm: &dyn StructuredLlm, topic: &str) -> AppResult<Outcome> {
    if topic.chars().count() > TOPIC_LIMIT {
        return Err(AppError::Validation(format!("Keep the topic under {TOPIC_LIMIT} characters.")));
    }
    let (terms, samples, known) = {
        let conn = db.lock().unwrap();
        let terms = topic_terms(&conn, profile_id, topic);
        let samples = gather(&conn, profile_id, &terms)?;
        (terms, samples, learned::load(&conn, profile_id)?)
    };
    if samples.len() < MIN_POSTS {
        return Ok(Outcome::TooFewPosts { found: samples.len() });
    }
    let (top, buckets) = buckets(&samples);
    let system = format!("{SYSTEM}\n\n{UNTRUSTED_RULES}");
    let text = llm
        .complete_json(JsonRequest { task: TASK_FORMAT_EXTRACTION, system, user: build_user(&terms, samples.len(), &top, &buckets, &learned::prompt_section(&known)), slots: None })
        .await
        .map_err(|e| match e {
            LlmError::NoModel(_) => AppError::Validation("Choose a model for format extraction in Settings first.".into()),
            other => AppError::Other(other.to_string()),
        })?;
    let (mut formats, mut comment_metas, avoid) = parse(&text, &samples);
    let retired: Vec<String> = known.retired_names().iter().map(|n| n.trim().to_lowercase()).collect();
    formats.retain(|f| !retired.contains(&f.name.trim().to_lowercase()));
    comment_metas.retain(|m| !retired.contains(&m.name.trim().to_lowercase()));
    if formats.is_empty() && comment_metas.is_empty() {
        return Err(AppError::Other("The model returned nothing usable. Try again.".into()));
    }
    let run = ResearchRun {
        id: new_id(),
        created_at: now_rfc3339(),
        terms,
        sample_size: samples.len(),
        top_size: top.len(),
        buckets,
        formats,
        comment_metas,
        avoid,
        added: vec![],
        learned_from: known.learned_from(),
    };
    save(&db.lock().unwrap(), profile_id, &run)?;
    Ok(Outcome::Done { run: Box::new(run) })
}

/// Adds one comment structure from a run to the reply voice, so Scout and First hour drafts start using it.
pub fn add_meta(conn: &Connection, profile_id: &str, run_id: &str, index: usize) -> AppResult<ResearchRun> {
    let mut run = get(conn, profile_id, run_id)?.ok_or_else(|| AppError::Validation("That research run is gone. Run research again.".into()))?;
    let m = run.comment_metas.get(index).cloned().ok_or_else(|| AppError::Validation("That comment structure is gone.".into()))?;
    voice::insert_if_new(
        conn,
        profile_id,
        &NewFormat { name: m.name, pattern: m.pattern, when_to_use: m.when_to_use, why_it_works: m.why_it_works, source_replies: 0, avg_likes: 0.0 },
    )?;
    if !run.added.contains(&index) {
        run.added.push(index);
    }
    save(conn, profile_id, &run)?;
    Ok(run)
}

/// Retires a reply structure (or restores it) and returns the refreshed view of what was learned.
pub fn retire_meta(conn: &Connection, profile_id: &str, id: &str, retired: bool) -> AppResult<learned::Learned> {
    voice::set_retired(conn, profile_id, id, retired)?;
    learned::load(conn, profile_id)
}

/// Retires a template by archiving it (hidden from Compose), or restores it.
pub fn retire_template(conn: &Connection, profile_id: &str, id: &str, retired: bool) -> AppResult<learned::Learned> {
    crate::formats::repo::set_format_status(conn, profile_id, id, if retired { "archived" } else { "active" })?;
    learned::load(conn, profile_id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::formats::llm::testing::ScriptedLlm;

    fn s(id: &str, text: &str, replies: u64, views: u64) -> Sample {
        Sample { platform_post_id: id.into(), text: text.into(), followers: Some(1000), has_media: false, likes: 10, reposts: 1, replies, bookmarks: 2, views: Some(views) }
    }

    #[test]
    fn features_read_hooks_bait_and_links() {
        assert_eq!(features("11 weeks of building a sync engine. Here is what broke.", false).hook, "number");
        assert_eq!(features("Unpopular opinion: launches are vanity.", false).hook, "contrarian");
        assert_eq!(features("What would you cut first?", false).hook, "question");
        assert_eq!(features("I shipped every Friday for a year.", false).hook, "story");
        assert_eq!(features("1. Ship\n2. Measure\n3. Repeat", false).hook, "list");
        let f = features("Big news! Reply YES and I'll send it. https://x.y #a #b #c", true);
        assert!(f.bait && f.link && f.media && f.hashtags == 3);
        assert!(!features("Replying to everyone later today with notes.", false).bait);
    }

    #[test]
    fn weighted_formula_keeps_replies_strongest_and_saves_above_likes() {
        let base = Sample {
            platform_post_id: "w".into(),
            text: "weighted formula fixture".into(),
            followers: Some(1000),
            has_media: false,
            likes: 0,
            reposts: 0,
            replies: 0,
            bookmarks: 0,
            views: Some(1000),
        };
        assert_eq!(
            Sample { replies: 1, ..base.clone() }.weighted(),
            5.0,
            "one reply is the unit reply weight"
        );
        assert_eq!(
            Sample { bookmarks: 1, ..base.clone() }.weighted(),
            3.5,
            "one save weighs 3.5 (above like, below reply)"
        );
        assert_eq!(Sample { likes: 1, ..base.clone() }.weighted(), 0.7);
        assert_eq!(Sample { reposts: 1, ..base }.weighted(), 1.0);
        // Same count of saves beats the same count of likes; replies still beat saves.
        let likes_heavy = Sample { likes: 10, bookmarks: 0, replies: 0, reposts: 0, ..s("l", "likes heavy post text here", 0, 1000) };
        let saves_heavy = Sample { likes: 0, bookmarks: 10, replies: 0, reposts: 0, ..s("b", "saves heavy post text here", 0, 1000) };
        let replies_heavy = Sample { likes: 0, bookmarks: 0, replies: 10, reposts: 0, ..s("r", "replies heavy post text here", 0, 1000) };
        assert!(saves_heavy.weighted() > likes_heavy.weighted());
        assert!(replies_heavy.weighted() > saves_heavy.weighted());
        assert_eq!(
            Sample { likes: 10, bookmarks: 2, replies: 3, reposts: 1, ..s("full", "full weighted post text here", 0, 1000) }.weighted(),
            5.0 * 3.0 + 1.0 + 3.5 * 2.0 + 0.7 * 10.0
        );
    }

    #[test]
    fn strength_prefers_replies_per_view() {
        assert!(s("1", "a long enough post text", 20, 1000).strength() > s("2", "a long enough post text", 2, 1000).strength());
        let unknown = Sample { views: None, followers: None, ..s("3", "x", 5, 0) };
        assert!(unknown.strength() > 0.0);
    }

    #[test]
    fn buckets_compare_top_fifth_with_the_rest() {
        let mut v = vec![];
        for i in 0..5 {
            v.push(s(&format!("t{i}"), &format!("{} weeks of shipping taught me one thing about pricing", i + 3), 50, 1000));
        }
        for i in 0..20 {
            v.push(s(&format!("r{i}"), "Some thoughts about pricing and how teams decide on it", 1, 1000));
        }
        let (top, b) = buckets(&v);
        assert_eq!(top.len(), 5);
        assert!(top.iter().all(|t| t.platform_post_id.starts_with('t')));
        let first = &b[0];
        assert_eq!((first.label.as_str(), first.top, first.rest), ("Opens with a number", 5, 0));
        assert!(b.iter().all(|x| x.top + x.rest >= MIN_BUCKET));
    }

    fn db() -> (Mutex<Connection>, String) {
        let conn = crate::storage::open_in_memory().unwrap();
        let p = crate::storage::repo::ensure_default_profile(&conn, "/tmp/p").unwrap();
        (Mutex::new(conn), p)
    }

    fn insert(conn: &Connection, p: &str, id: &str, text: &str, replies: u64) {
        conn.execute(
            "INSERT INTO observed_posts (id, profile_id, platform_post_id, author_handle, text, feed_source, first_seen_at, metrics_at_capture_json) VALUES (?1,?2,?1,'a',?3,'for_you','now',?4)",
            params![id, p, text, format!("{{\"replies\":{replies},\"reposts\":1,\"likes\":9,\"bookmarks\":2,\"views\":1500}}")],
        )
        .unwrap();
    }

    #[test]
    fn gather_matches_terms_and_dedupes_candidates() {
        let (db, p) = db();
        let conn = db.lock().unwrap();
        insert(&conn, &p, "1", "Rust compile times are the real tax on small teams", 3);
        insert(&conn, &p, "2", "Gardening tips for the weekend, nothing technical here", 3);
        conn.execute(
            "INSERT INTO format_candidates (id, profile_id, platform_post_id, author_handle, text, metrics_json, source, virality_score, created_at) VALUES ('c',?1,'1','a','Rust duplicate of the same post id','{}','scout',1,'now')",
            [&p],
        )
        .unwrap();
        let got = gather(&conn, &p, &["rust".into()]).unwrap();
        assert_eq!(got.iter().map(|s| s.platform_post_id.as_str()).collect::<Vec<_>>(), vec!["1"]);
        assert_eq!((got[0].replies, got[0].views), (3, Some(1500)));
        assert_eq!(gather(&conn, &p, &[]).unwrap().len(), 2);
    }

    const ANSWER: &str = r#"{"formats":[
        {"name":"Number-led lesson","structure":"Open with a specific [count] of [time spent], then one lesson per line.","why":"5 of 5 top posts open with a number."},
        {"name":"Quoted","structure":"Rust compile times are the real tax on small teams","why":""}
      ],
      "comment_metas":[
        {"name":"Add the missing number","pattern":"Agree in a few words, then add [one concrete figure] the post left out.","when_to_use":"claims without data","why_it_works":"Gives the author something to answer."},
        {"name":"Bait","pattern":"Great point, reply YES if you agree with [claim] today.","when_to_use":"","why_it_works":""}
      ],
      "avoid":["Asking readers to reply or repost; X removes that part of the score."]}"#;

    #[tokio::test]
    async fn run_stores_bounded_results_and_add_meta_feeds_the_reply_voice() {
        let (db, p) = db();
        {
            let conn = db.lock().unwrap();
            for i in 0..10 {
                insert(&conn, &p, &format!("{i}"), &format!("Rust compile times are the real tax on small teams, take {i}"), i);
            }
        }
        let llm = ScriptedLlm::with(vec![Ok(ANSWER)]);
        let Outcome::Done { run } = run(&db, &p, &llm, "rust").await.unwrap() else { unreachable!() };
        assert_eq!(run.sample_size, 10);
        assert_eq!(run.formats.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), vec!["Number-led lesson"], "quoted format dropped");
        assert_eq!(run.comment_metas.len(), 1, "bait meta dropped");
        assert_eq!(run.avoid.len(), 1);
        let req = &llm.requests.lock().unwrap()[0];
        assert_eq!(req.task, TASK_FORMAT_EXTRACTION);
        assert!(req.system.contains("META") && req.user.starts_with("Niche: rust") && req.user.contains(FENCE_OPEN));

        let conn = db.lock().unwrap();
        assert_eq!(last(&conn, &p).unwrap().unwrap().id, run.id);
        let after = add_meta(&conn, &p, &run.id, 0).unwrap();
        assert_eq!(after.added, vec![0]);
        assert_eq!(add_meta(&conn, &p, &run.id, 0).unwrap().added, vec![0], "idempotent");
        let voice = voice::list(&conn, &p).unwrap();
        assert_eq!(voice.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), vec!["Add the missing number"]);
        assert!(add_meta(&conn, &p, &run.id, 9).is_err());
    }

    #[tokio::test]
    async fn later_runs_weigh_earlier_runs_and_never_bring_back_retired_structures() {
        let (db, p) = db();
        {
            let conn = db.lock().unwrap();
            for i in 0..10 {
                insert(&conn, &p, &format!("{i}"), &format!("Rust compile times are the real tax on small teams, take {i}"), i);
            }
        }
        let llm = ScriptedLlm::with(vec![Ok(ANSWER), Ok(ANSWER)]);
        let Outcome::Done { run: first } = run(&db, &p, &llm, "rust").await.unwrap() else { unreachable!() };
        assert!(!llm.requests.lock().unwrap()[0].user.contains("already learned"), "nothing learned yet");
        assert_eq!(first.learned_from, learned::LearnedFrom::default());

        let meta_id = {
            let conn = db.lock().unwrap();
            add_meta(&conn, &p, &first.id, 0).unwrap();
            let id = voice::list(&conn, &p).unwrap()[0].id.clone();
            let l = retire_meta(&conn, &p, &id, true).unwrap();
            assert!(l.metas[0].retired);
            assert_eq!(l.runs.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), vec![first.id.as_str()]);
            id
        };
        let Outcome::Done { run: second } = run(&db, &p, &llm, "rust").await.unwrap() else { unreachable!() };
        let user = llm.requests.lock().unwrap()[1].user.clone();
        assert!(user.contains("already learned") && user.contains("Earlier research named: \"Number-led lesson\""));
        assert!(user.contains("never propose these or close variants: \"Add the missing number\""));
        assert!(second.comment_metas.is_empty(), "the retired structure is dropped from the new run");
        assert_eq!(second.learned_from.prior_runs, 1);

        let conn = db.lock().unwrap();
        assert!(!retire_meta(&conn, &p, &meta_id, false).unwrap().metas[0].retired);
        assert_eq!(learned::load(&conn, &p).unwrap().runs.len(), 2);
    }

    #[test]
    fn retiring_a_template_archives_it_and_restoring_brings_it_back() {
        let (db, p) = db();
        let conn = db.lock().unwrap();
        let bp = crate::formats::blueprint::FormatBlueprint {
            name: "Question list".into(),
            archetype: "list".into(),
            hook_formula: "h".into(),
            structural_pattern: "p".into(),
            skeleton: "{q}".into(),
            slots: vec![],
            media_hint: "text_only".into(),
        };
        let f = crate::formats::repo::insert_format(&conn, &p, &bp, "manual", None, None).unwrap();
        for i in 0..3 {
            conn.execute(
                "INSERT INTO ogc_drafts (id, profile_id, viral_format_id, topic_seed, initial_text, edited_text, model_used, status, published_post_id, created_at) VALUES (?1,?2,?3,'t','x','x','m','published',?1,'2026-01-01T00:00:00Z')",
                params![format!("d{i}"), p, f.id],
            )
            .unwrap();
        }
        conn.execute("UPDATE viral_formats SET personal_win_rate = 0.0 WHERE id = ?1", [&f.id]).unwrap();
        let l = learned::load(&conn, &p).unwrap();
        assert_eq!((l.templates[0].uses, l.templates[0].suggest_retire, l.templates[0].retired), (3, true, false));
        let l = retire_template(&conn, &p, &f.id, true).unwrap();
        assert!(l.templates[0].retired && !l.templates[0].suggest_retire);
        assert_eq!(crate::formats::repo::get_format(&conn, &p, &f.id).unwrap().unwrap().status, "archived");
        assert!(!retire_template(&conn, &p, &f.id, false).unwrap().templates[0].retired);
    }

    #[tokio::test]
    async fn run_needs_enough_posts_and_a_model() {
        let (db, p) = db();
        let llm = ScriptedLlm::with(vec![]);
        assert!(matches!(run(&db, &p, &llm, "rust").await, Ok(Outcome::TooFewPosts { found: 0 })));
        {
            let conn = db.lock().unwrap();
            for i in 0..MIN_POSTS {
                insert(&conn, &p, &format!("{i}"), "Rust compile times are the real tax on small teams", 1);
            }
        }
        let none = crate::formats::llm::UnconfiguredLlm;
        assert!(matches!(run(&db, &p, &none, "rust").await, Err(AppError::Validation(m)) if m.contains("Settings")));
        assert!(llm.requests.lock().unwrap().is_empty());
    }
}
