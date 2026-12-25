use super::patch::tests::db;
use super::transfer::{export_to, import_from};
use crate::drafts::attempts;
use crate::drafts::repo::testutil::post;
use crate::publish::outcome;
use crate::secrets::{MemoryBackend, Platform, SecretsService};
use crate::storage::{self, repo};
use rusqlite::Connection;
use tempfile::tempdir;

fn secrets() -> SecretsService {
    SecretsService::with_backend(Box::new(MemoryBackend::new()), Platform::Macos, true)
}

fn own_draft(c: &Connection, pid: &str, text: &str) -> String {
    let new = crate::creator::drafts::NewDraft { format_id: None, batch_id: None, topic_seed: "t", text, model_used: "m", status: "draft", similarity: None };
    crate::creator::drafts::insert(c, pid, &new).unwrap().id
}

fn press_post(c: &Connection, pid: &str, draft_id: &str, text: &str) -> attempts::Attempt {
    let submission = attempts::Submission { draft_id: draft_id.into(), kind: attempts::TextKind::Post, target_handle: String::new(), target_post_id: String::new(), text: text.into() };
    attempts::record_click(c, pid, &submission, Some("me")).unwrap()
}

#[test]
fn an_old_export_does_not_make_a_posted_draft_free_again() {
    let (d, c, pid) = db();
    let [posted, unknown] = ["This went out", "Nobody saw this go out"].map(|t| own_draft(&c, &pid, t));
    let dest = d.path().join("old.zip");
    export_to(&c, &pid, &d.path().join("work"), &dest).unwrap();
    let attempt = press_post(&c, &pid, &posted, "This went out");
    attempts::mark_on_x(&c, &attempt.id, Some("https://x.com/me/status/9")).unwrap();
    outcome::close_own_post(&c, &pid, &posted, None).unwrap();
    press_post(&c, &pid, &unknown, "Nobody saw this go out");
    outcome::close_own_post(&c, &pid, &unknown, None).unwrap();

    import_from(&c, &pid, &d.path().join("work"), &d.path().join("bk"), &dest, &secrets()).unwrap();

    let after = |id: &str| crate::creator::drafts::get(&c, &pid, id).unwrap().unwrap();
    assert_eq!((after(&posted).status.as_str(), after(&posted).published_url.as_deref()), ("published", Some("https://x.com/me/status/9")));
    assert_eq!(after(&unknown).status, "unconfirmed");
    assert!(attempts::refusal(&c, &pid, &posted, "This went out").unwrap().is_some());
    let copy = own_draft(&c, &pid, "This went out");
    assert!(attempts::refusal(&c, &pid, &copy, "This went out").unwrap().is_some());
}

#[test]
fn the_attempts_of_the_export_come_to_a_new_machine_and_a_known_result_wins() {
    let (d, c, pid) = db();
    let id = own_draft(&c, &pid, "This went out");
    let attempt = press_post(&c, &pid, &id, "This went out");
    let unknown = d.path().join("unknown.zip");
    export_to(&c, &pid, &d.path().join("work"), &unknown).unwrap();
    attempts::mark_on_x(&c, &attempt.id, None).unwrap();
    outcome::close_own_post(&c, &pid, &id, None).unwrap();
    let known = d.path().join("known.zip");
    export_to(&c, &pid, &d.path().join("work"), &known).unwrap();

    let d2 = tempdir().unwrap();
    let (c2, _) = storage::open(&d2.path().join("b.db"), &d2.path().join("bk")).unwrap();
    let pid2 = repo::ensure_default_profile(&c2, "/other").unwrap();
    for (archive, status) in [(&unknown, "unconfirmed"), (&known, "published"), (&unknown, "published")] {
        import_from(&c2, &pid2, &d2.path().join("work"), &d2.path().join("bk"), archive, &secrets()).unwrap();
        assert_eq!(crate::creator::drafts::get(&c2, &pid2, &id).unwrap().unwrap().status, status);
    }
}

#[test]
fn a_link_that_the_app_found_after_the_export_stays_after_the_import() {
    let (d, c, pid) = db();
    let id = own_draft(&c, &pid, "This went out");
    let attempt = press_post(&c, &pid, &id, "This went out");
    attempts::mark_on_x(&c, &attempt.id, None).unwrap();
    outcome::close_own_post(&c, &pid, &id, None).unwrap();
    let observed = post(&c, &pid, "111", "naval", "a post");
    let reply = crate::drafts::repo::create(&c, &pid, &observed, None).unwrap();
    let submission = attempts::Submission { draft_id: reply.clone(), kind: attempts::TextKind::Reply, target_handle: "naval".into(), target_post_id: "111".into(), text: "My answer".into() };
    let answer = attempts::record_click(&c, &pid, &submission, Some("me")).unwrap();
    attempts::mark_on_x(&c, &answer.id, None).unwrap();
    outcome::close_engagement(&c, &reply, None).unwrap();
    let dest = d.path().join("without-link.zip");
    export_to(&c, &pid, &d.path().join("work"), &dest).unwrap();
    outcome::store_link(&c, &pid, &attempt, "https://x.com/me/status/9").unwrap();
    outcome::store_link(&c, &pid, &answer, "https://x.com/me/status/10").unwrap();

    import_from(&c, &pid, &d.path().join("work"), &d.path().join("bk"), &dest, &secrets()).unwrap();

    let own = crate::creator::drafts::get(&c, &pid, &id).unwrap().unwrap();
    assert_eq!((own.status.as_str(), own.published_url.as_deref()), ("published", Some("https://x.com/me/status/9")));
    let view = crate::drafts::repo::get_view(&c, &reply).unwrap();
    assert_eq!((view.status.as_str(), view.published_url.as_deref()), ("published", Some("https://x.com/me/status/10")));
    let post_id: String = c.query_row("SELECT published_post_id FROM reply_drafts WHERE id = ?1", [&reply], |r| r.get(0)).unwrap();
    assert_eq!(post_id, "10", "analytics follows this id");
}
