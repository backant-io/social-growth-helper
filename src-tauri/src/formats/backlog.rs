use super::llm::StructuredLlm;
use super::pipeline::{self, BatchSummary, ADDED_BY_HAND};
use super::repo::{self, Candidate};
use crate::error::AppResult;
use crate::growth::topics::matches_niche;
use crate::storage::repo::{get_preferences, get_setting, set_setting};
use crate::util::format_unix;
use rusqlite::{params, Connection};
use std::sync::Mutex;

pub const MAX_WAITING: usize = 50;
const MAX_AGE_DAYS: i64 = 14;
const MIN_WORDS: usize = 6;
const AUTO_PER_DAY: usize = 5;
const AUTO_KEY: &str = "templates_prepared_at";
const DAY: i64 = 86_400;
const LEFT: &str = "Older or weaker than the posts that wait.";

fn has_structure(text: &str) -> bool {
    text.split_whitespace().filter(|w| !w.starts_with("http") && !w.starts_with('@') && !w.starts_with('#')).count() >= MIN_WORDS
}

fn by_hand(c: &Candidate) -> bool {
    c.reasons.iter().any(|r| r.starts_with(ADDED_BY_HAND))
}

fn ranked(conn: &Connection, profile_id: &str) -> AppResult<Vec<(bool, Candidate)>> {
    let topics = get_preferences(conn, profile_id)?.unwrap_or_default().niche_topics;
    let mut posts: Vec<(bool, Candidate)> = repo::list_candidates(conn, profile_id, "pending", usize::MAX >> 1)?
        .into_iter()
        .map(|c| (topics.is_empty() || topics.iter().any(|t| matches_niche(t, &c.text)), c))
        .collect();
    posts.sort_by_key(|(fits, c)| (!by_hand(c), !fits));
    Ok(posts)
}

pub fn waiting(conn: &Connection, profile_id: &str) -> AppResult<Vec<Candidate>> {
    Ok(ranked(conn, profile_id)?.into_iter().map(|(_, c)| c).collect())
}

pub fn tidy(conn: &Connection, profile_id: &str, now: i64) -> AppResult<usize> {
    let too_old = format_unix(now - MAX_AGE_DAYS * DAY);
    let mut kept = 0;
    let mut left = 0;
    for (_, c) in ranked(conn, profile_id)? {
        if by_hand(&c) || (c.created_at > too_old && has_structure(&c.text) && kept < MAX_WAITING) {
            kept += 1;
            continue;
        }
        repo::set_candidate_status(conn, profile_id, &c.id, "dismissed", None, Some(LEFT))?;
        left += 1;
    }
    Ok(left)
}

pub async fn prepare_new(db: &Mutex<Connection>, profile_id: &str, llm: &dyn StructuredLlm, now: i64) -> AppResult<BatchSummary> {
    let posts = {
        let conn = db.lock().unwrap();
        tidy(&conn, profile_id, now)?;
        let last = get_setting(&conn, AUTO_KEY)?.and_then(|v| v.parse::<i64>().ok()).unwrap_or(0);
        let mut posts: Vec<Candidate> = ranked(&conn, profile_id)?.into_iter().filter(|(fits, _)| *fits).map(|(_, c)| c).collect();
        let is_new = posts.iter().any(|c| c.created_at > format_unix(last));
        if now - last < DAY || !is_new {
            return Ok(BatchSummary::default());
        }
        set_setting(&conn, AUTO_KEY, &now.to_string())?;
        posts.truncate(AUTO_PER_DAY);
        posts
    };
    pipeline::process(db, profile_id, llm, posts).await
}

pub fn count(conn: &Connection, profile_id: &str) -> AppResult<usize> {
    Ok(conn.query_row("SELECT count(*) FROM format_candidates WHERE profile_id = ?1 AND status = 'pending'", params![profile_id], |r| r.get::<_, i64>(0))? as usize)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::formats::detect::PostMetrics;
    use crate::formats::llm::testing::ScriptedLlm;
    use crate::formats::llm::{JsonRequest, LlmError};
    use crate::formats::pipeline::{PostInput, PostSource};
    use crate::formats::repo::testing::db;
    use crate::formats::repo::NewCandidate;
    use crate::storage::repo::{save_preferences, Preferences};

    const NOW: i64 = 1_800_000_000;

    fn add(conn: &Connection, pid: &str, id: &str, text: &str, score: f64, days_ago: i64) {
        let c = NewCandidate {
            platform_post_id: id.into(),
            author_handle: "alice".into(),
            author_followers: Some(2_000),
            text: text.into(),
            metrics: PostMetrics { likes: 900, ..Default::default() },
            posted_at: None,
            source: "scout",
            virality_score: score,
            reasons: vec![],
            author_name: "Alice".into(),
            avatar_url: None,
            media: vec![],
        };
        repo::insert_candidate(conn, pid, &c).unwrap().unwrap();
        conn.execute("UPDATE format_candidates SET created_at = ?2 WHERE platform_post_id = ?1", params![id, format_unix(NOW - days_ago * DAY)]).unwrap();
    }

    fn topics(conn: &Connection, pid: &str, list: &[&str]) {
        save_preferences(conn, pid, Preferences { niche_topics: list.iter().map(|t| t.to_string()).collect(), ..Default::default() }).unwrap();
    }

    fn ids(posts: Vec<Candidate>) -> Vec<String> {
        posts.into_iter().map(|c| c.platform_post_id).collect()
    }

    fn template(n: usize) -> String {
        const WORDS: [&str; 6] = ["alpha beta gamma", "delta epsilon zeta", "theta iota kappa", "lambda sigma omega", "north south east", "winter spring summer"];
        let w = WORDS[n % 6];
        format!(r#"{{"name":"Format {n}","archetype":"type_{n}","hook_formula":"{w}","structural_pattern":"{w}","skeleton":"{w} {{a}} {{b}}","slots":[{{"key":"a","label":"A","hint":""}},{{"key":"b","label":"B","hint":""}}],"media_hint":"text_only"}}"#)
    }

    #[test]
    fn a_large_backlog_shrinks_to_the_best_posts_and_topic_posts_come_first() {
        let (conn, pid, _d) = db();
        topics(&conn, &pid, &["rust"]);
        for i in 0..200 {
            add(&conn, &pid, &format!("1{i}"), "My cat sleeps on the keyboard all day long", 60.0 + (i % 40) as f64, 1);
        }
        add(&conn, &pid, "rust-weak", "Why I moved our whole team to Rust", 41.0, 1);
        add(&conn, &pid, "rust-strong", "Rust made me a better C programmer, here is how", 77.0, 1);
        add(&conn, &pid, "rust-old", "Rust is the last language you will learn", 99.0, 20);
        add(&conn, &pid, "rust-short", "Rust. Wow. https://t.co/x", 99.0, 1);

        assert_eq!(tidy(&conn, &pid, NOW).unwrap(), 154);
        let best = ids(waiting(&conn, &pid).unwrap());
        assert_eq!((best.len(), &best[..2]), (MAX_WAITING, &["rust-strong".to_string(), "rust-weak".to_string()][..]));
        assert_eq!(tidy(&conn, &pid, NOW).unwrap(), 0, "a second run changes nothing");

        let again = NewCandidate { platform_post_id: "rust-old".into(), author_handle: "alice".into(), author_followers: None, text: "t".into(), metrics: PostMetrics::default(), posted_at: None, source: "scout", virality_score: 99.0, reasons: vec![], author_name: String::new(), avatar_url: None, media: vec![] };
        assert!(repo::insert_candidate(&conn, &pid, &again).unwrap().is_none(), "a post that left does not come back");
    }

    #[test]
    fn a_post_that_the_user_added_by_hand_stays() {
        let (conn, pid, _d) = db();
        for i in 0..60 {
            add(&conn, &pid, &format!("1{i}"), "My cat sleeps on the keyboard all day long", 90.0, 1);
        }
        let mine = PostInput { platform_post_id: "mine".into(), author_handle: "bob".into(), text: "Short one".into(), ..Default::default() };
        pipeline::consider_post(&conn, &pid, &mine, PostSource::Manual, &Default::default(), true).unwrap();
        conn.execute("UPDATE format_candidates SET created_at = ?1 WHERE platform_post_id = 'mine'", [format_unix(NOW)]).unwrap();
        tidy(&conn, &pid, NOW).unwrap();
        assert_eq!(ids(waiting(&conn, &pid).unwrap())[0], "mine");
    }

    #[test]
    fn a_strong_post_that_the_user_added_by_hand_stays_also_after_weeks() {
        let (conn, pid, _d) = db();
        let strong = PostMetrics { likes: 9_000, ..Default::default() };
        let mine = PostInput { platform_post_id: "mine".into(), author_handle: "bob".into(), author_followers: Some(1_000), text: "Ship it. Now.".into(), metrics: strong.clone(), ..Default::default() };
        let found = PostInput { platform_post_id: "found".into(), ..mine.clone() };
        assert!(pipeline::consider_post(&conn, &pid, &mine, PostSource::Manual, &Default::default(), true).unwrap().verdict.flagged);
        pipeline::consider_post(&conn, &pid, &found, PostSource::Manual, &Default::default(), false).unwrap();
        conn.execute("UPDATE format_candidates SET created_at = ?1", [format_unix(NOW - 60 * DAY)]).unwrap();
        assert_eq!(tidy(&conn, &pid, NOW).unwrap(), 1, "a post from a search is not a post that the user added");
        assert_eq!(ids(waiting(&conn, &pid).unwrap()), ["mine"]);
    }

    struct SlowModel(ScriptedLlm);

    #[async_trait::async_trait]
    impl StructuredLlm for SlowModel {
        async fn complete_json(&self, req: JsonRequest) -> Result<String, LlmError> {
            let answer = self.0.complete_json(req).await;
            for _ in 0..20 {
                tokio::task::yield_now().await;
            }
            answer
        }
    }

    #[tokio::test]
    async fn two_batches_at_the_same_time_send_each_post_to_the_model_one_time() {
        let (conn, pid, _d) = db();
        for i in 0..5 {
            add(&conn, &pid, &format!("5{i}"), "Rust taught our team to ship with less fear", 50.0 + i as f64, 0);
        }
        conn.execute("UPDATE format_candidates SET created_at = ?1", [crate::util::now_rfc3339()]).unwrap();
        let db = Mutex::new(conn);
        let replies: Vec<String> = (0..20).map(template).collect();
        let llm = SlowModel(ScriptedLlm::with(replies.iter().map(|r| Ok(r.as_str())).collect()));
        let now = crate::util::now_epoch_secs();
        let clicked = repo::list_candidates(&db.lock().unwrap(), &pid, "pending", 1).unwrap().remove(0);

        let (a, b, one) = tokio::join!(prepare_new(&db, &pid, &llm, now), pipeline::process_pending(&db, &pid, &llm, 5), pipeline::process_candidate(&db, &pid, &llm, &clicked.id));
        let (a, b) = (a.unwrap(), b.unwrap());
        assert_eq!(llm.0.requests.lock().unwrap().len(), 5);
        assert_eq!((a.stopped_reason, b.stopped_reason), (None, None));
        let stored = repo::get_candidate(&db.lock().unwrap(), &pid, &clicked.id).unwrap().unwrap();
        assert_eq!(one.unwrap().format.id, stored.format_id.unwrap(), "a click on a post that is ready opens its template");
        let formats = repo::list_formats(&db.lock().unwrap(), &pid, true, repo::FormatSort::Recent).unwrap();
        assert_eq!(formats.iter().map(|f| f.observation_count).sum::<i64>(), 5, "each post counts one time");
    }

    #[tokio::test]
    async fn new_topic_posts_become_templates_one_batch_a_day_and_nothing_new_asks_nothing() {
        let (conn, pid, _d) = db();
        topics(&conn, &pid, &["rust"]);
        for i in 0..8 {
            add(&conn, &pid, &format!("5{i}"), "Rust taught our team to ship with less fear", 50.0 + i as f64, 1);
        }
        add(&conn, &pid, "cats", "My cat sleeps on the keyboard all day long", 100.0, 1);
        let db = Mutex::new(conn);
        let replies: Vec<String> = (0..20).map(template).collect();
        let llm = ScriptedLlm::with(replies.iter().map(|r| Ok(r.as_str())).collect());
        let requests = || llm.requests.lock().unwrap().len();

        for minute in 0..60 {
            prepare_new(&db, &pid, &llm, NOW + minute * 60).await.unwrap();
        }
        assert_eq!(requests(), 5);
        let names = |status: &str| ids(repo::list_candidates(&db.lock().unwrap(), &pid, status, 100).unwrap());
        assert_eq!(names("extracted"), ["57", "56", "55", "54", "53"], "the strongest posts on topic");
        assert!(names("pending").contains(&"cats".to_string()));

        prepare_new(&db, &pid, &llm, NOW + 2 * DAY).await.unwrap();
        assert_eq!(requests(), 5, "no new post, no request");
        add(&db.lock().unwrap(), &pid, "new", "Rust again: the compiler found it before the customer", 95.0, -1);
        prepare_new(&db, &pid, &llm, NOW + 2 * DAY).await.unwrap();
        assert_eq!(names("extracted")[0], "new");
        assert_eq!(requests(), 9, "the new post and the three that waited");
    }
}
