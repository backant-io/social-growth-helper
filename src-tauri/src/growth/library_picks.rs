use super::library::{list, rank_key, signal_line, LibraryItem};
use super::topics::matches_niche;
use crate::error::{AppError, AppResult};
use crate::formats::detect::PostMetrics;
use crate::formats::llm::{JsonRequest, LlmError, StructuredLlm, TASK_FORMAT_EXTRACTION};
use crate::guard::{extract_json, neutralize, UNTRUSTED_RULES};
use crate::lifecycle::JobRegistry;
use crate::storage::repo::{get_preferences, get_setting, set_setting};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Mutex;

const MAX_PICKS: usize = 6;
const PICK_SHORTLIST: usize = 12;
const PICKS_KEY: &str = "library_picks";

const PICK_SYSTEM: &str = "You rank saved viral posts for a creator's Compose inspiration. \
Return JSON only: {\"picks\":[{\"id\":\"…\",\"reason\":\"…\"}]}. \
Pick at most 6 ids from the candidate list. Reasons are one short calm clause (no hashtags, no CTAs). \
Never invent ids. Prefer niche fit and patterns that matched their own analytics.";

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct PickedItem {
    pub id: String,
    pub post_id: String,
    pub handle: String,
    pub text: String,
    pub metrics: PostMetrics,
    pub niches: Vec<String>,
    pub saved_at: String,
    pub source_query: String,
    pub author_name: String,
    pub avatar_url: Option<String>,
    pub posted_at: Option<String>,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct PickedResult {
    pub picks: Vec<PickedItem>,
    pub message: Option<String>,
    pub used_ai: bool,
}

fn pick_score(item: &LibraryItem, niches: &[String], pattern_needles: &[String]) -> (i64, u64, i64) {
    let niche_hits = niches
        .iter()
        .filter(|n| item.niches.iter().any(|i| i.eq_ignore_ascii_case(n)) || matches_niche(n, &item.text))
        .count() as i64;
    let text_l = item.text.to_ascii_lowercase();
    let pattern_hits = pattern_needles.iter().filter(|n| !n.is_empty() && text_l.contains(n.as_str())).count() as i64;
    let (views, rate) = rank_key(&item.metrics);
    (niche_hits * 10 + pattern_hits * 3, views, rate)
}

fn deterministic_reason(item: &LibraryItem, niches: &[String]) -> String {
    let fits: Vec<&str> = niches
        .iter()
        .filter(|n| item.niches.iter().any(|i| i.eq_ignore_ascii_case(n)) || matches_niche(n, &item.text))
        .map(|s| s.as_str())
        .collect();
    let mut parts = Vec::new();
    if !fits.is_empty() {
        parts.push(format!("Fits {}", fits.into_iter().take(2).collect::<Vec<_>>().join(", ")));
    } else if !item.niches.is_empty() {
        parts.push(format!("Tagged {}", item.niches.iter().take(2).cloned().collect::<Vec<_>>().join(", ")));
    }
    let sig = signal_line(&item.metrics);
    if !sig.is_empty() {
        parts.push(sig);
    }
    if parts.is_empty() {
        "Saved inspiration".into()
    } else {
        parts.join(" · ")
    }
}

fn pattern_needles(patterns: &[String]) -> Vec<String> {
    const STOP: &[&str] = &["posts", "with", "your", "usual", "than", "from", "that", "this", "were", "did", "better", "worse", "reached", "more", "replies"];
    let mut out = Vec::new();
    for p in patterns {
        for w in p.to_ascii_lowercase().split(|c: char| !c.is_alphanumeric() && c != '-') {
            if w.chars().count() < 4 || STOP.contains(&w) {
                continue;
            }
            if !out.iter().any(|o: &String| o == w) {
                out.push(w.to_string());
            }
            if out.len() >= 24 {
                return out;
            }
        }
    }
    out
}

fn to_picked(item: LibraryItem, reason: String) -> PickedItem {
    PickedItem {
        id: item.id,
        post_id: item.post_id,
        handle: item.handle,
        text: item.text,
        metrics: item.metrics,
        niches: item.niches,
        saved_at: item.saved_at,
        source_query: item.source_query,
        author_name: item.author_name,
        avatar_url: item.avatar_url,
        posted_at: item.posted_at,
        reason,
    }
}

pub fn shortlist_picks(conn: &Connection, profile_id: &str) -> AppResult<(Vec<LibraryItem>, Vec<String>, Vec<String>)> {
    let prefs = get_preferences(conn, profile_id)?.unwrap_or_default();
    let niches = prefs.niche_topics;
    let ww = super::what_worked::view(conn, profile_id)?;
    let patterns: Vec<String> = ww.patterns.into_iter().map(|p| p.text).collect();
    let needles = pattern_needles(&patterns);
    let mut items = list(conn, profile_id, None)?;
    items.sort_by_key(|i| std::cmp::Reverse(pick_score(i, &niches, &needles)));
    items.truncate(PICK_SHORTLIST);
    Ok((items, niches, patterns))
}

fn build_pick_user(niches: &[String], patterns: &[String], candidates: &[LibraryItem]) -> String {
    let mut s = String::new();
    s.push_str("Niches: ");
    if niches.is_empty() {
        s.push_str("(none set)");
    } else {
        s.push_str(&niches.join(", "));
    }
    s.push('\n');
    if !patterns.is_empty() {
        s.push_str("What worked for them:\n");
        for p in patterns.iter().take(3) {
            s.push_str("- ");
            s.push_str(&neutralize(p));
            s.push('\n');
        }
    }
    s.push_str("Candidates (pick by id):\n");
    for (i, c) in candidates.iter().enumerate() {
        let text = neutralize(&c.text);
        let niche = if c.niches.is_empty() {
            String::new()
        } else {
            format!(" niches={}", c.niches.join("|"))
        };
        s.push_str(&format!(
            "{}. id={} @{} views={} likes={}{}\n{}\n",
            i + 1,
            c.id,
            c.handle,
            c.metrics.views.unwrap_or(0),
            c.metrics.likes,
            niche,
            text
        ));
    }
    s.push_str("\nReturn JSON {\"picks\":[{\"id\":\"…\",\"reason\":\"…\"}]} with at most 6 picks.");
    s
}

fn parse_ai_picks(raw: &str, candidates: &[LibraryItem]) -> Vec<PickedItem> {
    let Some(v) = extract_json(raw) else {
        return vec![];
    };
    let arr = v.get("picks").and_then(|p| p.as_array()).cloned().unwrap_or_default();
    let mut out = Vec::new();
    for entry in arr {
        let id = entry.get("id").and_then(|x| x.as_str()).unwrap_or("").trim();
        let reason = entry.get("reason").and_then(|x| x.as_str()).unwrap_or("").trim();
        if id.is_empty() {
            continue;
        }
        let Some(item) = candidates.iter().find(|c| c.id == id) else {
            continue;
        };
        if out.iter().any(|p: &PickedItem| p.id == item.id) {
            continue;
        }
        let reason = if reason.is_empty() {
            deterministic_reason(item, &[])
        } else {
            neutralize(reason).chars().take(120).collect()
        };
        out.push(to_picked(item.clone(), reason));
        if out.len() >= MAX_PICKS {
            break;
        }
    }
    out
}

fn deterministic_picks(items: Vec<LibraryItem>, niches: &[String]) -> Vec<PickedItem> {
    items
        .into_iter()
        .take(MAX_PICKS)
        .map(|i| {
            let reason = deterministic_reason(&i, niches);
            to_picked(i, reason)
        })
        .collect()
}

#[derive(Serialize, Deserialize)]
struct StoredPicks {
    input: u64,
    picks: Vec<(String, String)>,
    message: Option<String>,
    used_ai: bool,
}

fn stored_picks(conn: &Connection, input: u64, candidates: &[LibraryItem]) -> AppResult<Option<PickedResult>> {
    let Some(raw) = get_setting(conn, PICKS_KEY)? else { return Ok(None) };
    let Some(stored) = serde_json::from_str::<StoredPicks>(&raw).ok().filter(|s| s.input == input) else { return Ok(None) };
    let picks = stored
        .picks
        .into_iter()
        .filter_map(|(id, reason)| candidates.iter().find(|c| c.id == id).map(|c| to_picked(c.clone(), reason)))
        .collect();
    Ok(Some(PickedResult { picks, message: stored.message, used_ai: stored.used_ai }))
}

fn store_picks(conn: &Connection, input: u64, r: &PickedResult) -> AppResult<()> {
    let stored = StoredPicks { input, picks: r.picks.iter().map(|p| (p.id.clone(), p.reason.clone())).collect(), message: r.message.clone(), used_ai: r.used_ai };
    set_setting(conn, PICKS_KEY, &serde_json::to_string(&stored).map_err(|e| AppError::Other(e.to_string()))?)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ask {
    OnNewInput,
    Again,
}

pub async fn picked(db: &Mutex<Connection>, profile_id: &str, llm: &dyn StructuredLlm, jobs: &JobRegistry, ask: Ask) -> AppResult<PickedResult> {
    static ONE_AT_A_TIME: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _turn = ONE_AT_A_TIME.lock().await;
    let (candidates, niches, patterns) = shortlist_picks(&db.lock().unwrap(), profile_id)?;
    if candidates.is_empty() {
        return Ok(PickedResult { picks: vec![], message: Some("Save a few strong posts first.".into()), used_ai: false });
    }
    let user = build_pick_user(&niches, &patterns, &candidates);
    let mut hasher = DefaultHasher::new();
    (profile_id, &user).hash(&mut hasher);
    let input = hasher.finish();
    if let Some(stored) = stored_picks(&db.lock().unwrap(), input, &candidates)?.filter(|_| ask == Ask::OnNewInput) {
        return Ok(stored);
    }
    let _job = jobs.register("Picking library inspiration");
    let system = format!("{PICK_SYSTEM}\n\n{UNTRUSTED_RULES}");
    let answer = llm.complete_json(JsonRequest { task: TASK_FORMAT_EXTRACTION, system, user, slots: None }).await;
    let local = |message: &str| PickedResult { picks: deterministic_picks(candidates.clone(), &niches), message: Some(message.into()), used_ai: false };
    let result = match answer {
        Ok(raw) => match parse_ai_picks(&raw, &candidates) {
            picks if picks.is_empty() => local("Ranked from your niches and What worked. The model gave no usable answer."),
            picks => PickedResult { picks, message: None, used_ai: true },
        },
        Err(LlmError::NoModel(_)) => return Ok(local("Ranked from your niches and What worked. Choose a format-extraction model in Settings for AI picks.")),
        Err(e) => {
            log::warn!("library picks: the model did not answer ({e}); the local ranking stays until the library changes or the user selects Refresh picks");
            local("Ranked from your niches and What worked. The model did not answer.")
        }
    };
    store_picks(&db.lock().unwrap(), input, &result)?;
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::super::library::{save, unsave, SaveInput};
    use super::*;
    use crate::drafts::repo::testutil::{acknowledge, db};

    #[tokio::test]
    async fn picked_ranks_by_niche_without_model_and_with_ai() {
        use crate::formats::llm::testing::ScriptedLlm;
        use crate::storage::repo::{save_preferences, Preferences};

        let (conn, profile) = db();
        acknowledge(&conn);
        save_preferences(
            &conn,
            &profile,
            Preferences {
                niche_topics: vec!["rust".into()],
                ..Default::default()
            },
        )
        .unwrap();
        let save_one = |post_id: &str, text: &str, views: u64| {
            save(
                &conn,
                &profile,
                SaveInput {
                    post_id: post_id.into(),
                    handle: "alice".into(),
                    text: text.into(),
                    metrics: PostMetrics { likes: 20, reposts: 1, replies: 2, bookmarks: 3, views: Some(views) },
                    source_query: "rust".into(),
                    author_name: "Alice".into(),
                    avatar_url: None,
                    posted_at: None,
                },
            )
            .unwrap()
        };
        save_one("1", "cats and dogs only", 99_000);
        save_one("2", "shipping rust tools locally", 8_000);

        let rust_id = list(&conn, &profile, None).unwrap().into_iter().find(|i| i.post_id == "2").unwrap().id;
        let db = Mutex::new(conn);
        let jobs = JobRegistry::new();
        let none = crate::formats::llm::UnconfiguredLlm;
        let det = picked(&db, &profile, &none, &jobs, Ask::OnNewInput).await.unwrap();
        assert!(!det.used_ai);
        assert_eq!(det.picks[0].post_id, "2");
        assert!(det.picks[0].reason.to_ascii_lowercase().contains("rust"));

        let reply = format!(r#"{{"picks":[{{"id":"{rust_id}","reason":"Strong niche fit"}}]}}"#);
        let llm = ScriptedLlm::with(vec![Ok(reply.as_str())]);
        let ai = picked(&db, &profile, &llm, &jobs, Ask::OnNewInput).await.unwrap();
        assert!(ai.used_ai, "a model that the user chose later is used");
        assert_eq!(ai.picks.len(), 1);
        assert_eq!(ai.picks[0].id, rust_id);
        assert_eq!(ai.picks[0].reason, "Strong niche fit");
    }

    fn saved(post_id: &str, text: &str) -> SaveInput {
        SaveInput {
            post_id: post_id.into(),
            handle: "alice".into(),
            text: text.into(),
            metrics: PostMetrics { likes: 20, reposts: 1, replies: 2, bookmarks: 3, views: Some(8_000) },
            source_query: "rust".into(),
            author_name: "Alice".into(),
            avatar_url: None,
            posted_at: None,
        }
    }

    struct SlowModel(crate::formats::llm::testing::ScriptedLlm);

    #[async_trait::async_trait]
    impl StructuredLlm for SlowModel {
        async fn complete_json(&self, req: JsonRequest) -> Result<String, LlmError> {
            let answer = self.0.complete_json(req).await;
            tokio::task::yield_now().await;
            answer
        }
    }

    #[tokio::test]
    async fn an_open_home_page_asks_the_model_one_time_until_the_library_changes() {
        use crate::formats::llm::testing::ScriptedLlm;

        let (conn, profile) = db();
        let first = save(&conn, &profile, saved("1", "shipping rust tools locally")).unwrap().id;
        let db = Mutex::new(conn);
        let jobs = JobRegistry::new();
        let reply = format!(r#"{{"picks":[{{"id":"{first}","reason":"Fits"}}]}}"#);
        let llm = SlowModel(ScriptedLlm::with(vec![Ok(reply.as_str()); 80]));
        let requests = || llm.0.requests.lock().unwrap().len();

        let (a, b) = tokio::join!(picked(&db, &profile, &llm, &jobs, Ask::OnNewInput), picked(&db, &profile, &llm, &jobs, Ask::OnNewInput));
        assert_eq!(a.unwrap(), b.unwrap());
        for _ in 0..60 {
            assert_eq!(picked(&db, &profile, &llm, &jobs, Ask::OnNewInput).await.unwrap().picks[0].reason, "Fits");
        }
        assert_eq!(requests(), 1, "one hour on the home page is one request");

        let second = save(&db.lock().unwrap(), &profile, saved("2", "another rust post")).unwrap().id;
        picked(&db, &profile, &llm, &jobs, Ask::OnNewInput).await.unwrap();
        picked(&db, &profile, &llm, &jobs, Ask::OnNewInput).await.unwrap();
        assert_eq!(requests(), 2, "a new saved post is new input");

        unsave(&db.lock().unwrap(), &profile, &first).unwrap();
        unsave(&db.lock().unwrap(), &profile, &second).unwrap();
        assert!(picked(&db, &profile, &llm, &jobs, Ask::OnNewInput).await.unwrap().picks.is_empty());
        assert_eq!(requests(), 2, "an empty library needs no model");
    }

    #[tokio::test]
    async fn a_model_that_fails_is_not_asked_again_each_minute() {
        use crate::formats::llm::testing::ScriptedLlm;

        let (conn, profile) = db();
        save(&conn, &profile, saved("1", "shipping rust tools locally")).unwrap();
        let db = Mutex::new(conn);
        let jobs = JobRegistry::new();
        let llm = ScriptedLlm::with(vec![Err("service not available"); 80]);
        for _ in 0..60 {
            let r = picked(&db, &profile, &llm, &jobs, Ask::OnNewInput).await.unwrap();
            assert_eq!((r.picks.len(), r.used_ai), (1, false), "the local ranking stays");
        }
        assert_eq!(llm.requests.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn refresh_picks_asks_a_model_again_that_did_not_answer() {
        use crate::formats::llm::testing::ScriptedLlm;

        let (conn, profile) = db();
        let id = save(&conn, &profile, saved("1", "shipping rust tools locally")).unwrap().id;
        let db = Mutex::new(conn);
        let jobs = JobRegistry::new();
        let reply = format!(r#"{{"picks":[{{"id":"{id}","reason":"Fits"}}]}}"#);
        let llm = ScriptedLlm::with(vec![Err("offline"), Ok(reply.as_str())]);
        assert!(!picked(&db, &profile, &llm, &jobs, Ask::OnNewInput).await.unwrap().used_ai);

        let clicked = picked(&db, &profile, &llm, &jobs, Ask::Again).await.unwrap();
        assert_eq!((clicked.used_ai, clicked.message.as_deref(), clicked.picks[0].reason.as_str()), (true, None, "Fits"));
        assert_eq!(picked(&db, &profile, &llm, &jobs, Ask::OnNewInput).await.unwrap(), clicked, "the home page shows the new picks");
        assert_eq!(llm.requests.lock().unwrap().len(), 2);
    }
}
