use super::actions::Timing;
use super::evidence::{Lookout, Proof};
use super::outcome;
use crate::browser::service::BrowserService;
use crate::control::KillSwitch;
use crate::drafts::attempts::{self, Attempt};
use crate::error::AppResult;
use crate::phase3::SearchTurn;
use crate::scout::session::BrowserRelauncher;
use rusqlite::Connection;
use std::sync::Mutex;

const PAGES_IN_ONE_LOOK: usize = 4;

pub async fn open_drafts(
    db: &Mutex<Connection>,
    browser: &BrowserService,
    kill: &KillSwitch,
    profile_id: &str,
    timing: Timing,
    relaunch: Option<&dyn BrowserRelauncher>,
    turn: &SearchTurn<'_>,
) -> AppResult<Vec<String>> {
    let pending = attempts::unknown_open(&db.lock().unwrap(), profile_id)?;
    let mut confirmed = vec![];
    for attempt in pending {
        if kill.is_engaged() || turn.is_wanted_by_a_click() {
            break;
        }
        if let Some(proof) = proof_after_reload(browser, kill, timing, relaunch, &attempt, turn).await {
            outcome::owner_says_on_x(&db.lock().unwrap(), profile_id, &attempt.submission.draft_id, proof.url.as_deref())?;
            confirmed.push(attempt.submission.draft_id);
        }
    }
    Ok(confirmed)
}

pub fn is_needed(conn: &Connection, profile_id: &str) -> AppResult<bool> {
    Ok(!attempts::unknown_open(conn, profile_id)?.is_empty() || !attempts::on_x_without_link(conn, profile_id)?.is_empty())
}

fn pages_to_read(attempts: &[Attempt]) -> Vec<String> {
    let shared_first = attempts.iter().rev().filter_map(|a| a.pages_with_the_link().pop());
    let then_single = attempts.iter().rev().flat_map(Attempt::pages_with_the_link);
    let mut pages: Vec<String> = vec![];
    for page in shared_first.chain(then_single) {
        if !pages.contains(&page) {
            pages.push(page);
        }
    }
    pages.truncate(PAGES_IN_ONE_LOOK);
    pages
}

pub async fn missing_links(db: &Mutex<Connection>, browser: &BrowserService, kill: &KillSwitch, profile_id: &str, timing: Timing, turn: &SearchTurn<'_>) -> AppResult<Vec<String>> {
    let mut open = attempts::on_x_without_link(&db.lock().unwrap(), profile_id)?;
    let mut found = vec![];
    for page in pages_to_read(&open) {
        if kill.is_engaged() || open.is_empty() {
            break;
        }
        let used_ids = attempts::known_post_ids(&db.lock().unwrap(), profile_id)?;
        let look = async {
            let driver = browser.lock().await;
            Lookout { d: &*driver, kill, t: timing }.links_on(&page, &open, used_ids).await
        };
        let Some(links) = turn.until_a_click_waits(look).await else { break };
        for (attempt, url) in links {
            outcome::store_link(&db.lock().unwrap(), profile_id, &attempt, &url)?;
            open.retain(|a| a.id != attempt.id);
            found.push(attempt.submission.draft_id);
        }
    }
    Ok(found)
}

async fn proof_after_reload(
    browser: &BrowserService,
    kill: &KillSwitch,
    timing: Timing,
    relaunch: Option<&dyn BrowserRelauncher>,
    attempt: &Attempt,
    turn: &SearchTurn<'_>,
) -> Option<Proof> {
    let page = attempt.look_url();
    if let Err(e) = super::nav_heal::open_url(browser, &page, kill, relaunch).await {
        log::warn!("could not reload {page} to recheck draft {} ({e})", attempt.submission.draft_id);
        return None;
    }
    let driver = browser.lock().await;
    turn.until_a_click_waits(Lookout { d: &*driver, kill, t: timing }.later_proof_of(attempt)).await.flatten()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::control::NullSink;
    use crate::drafts::repo::{self, testutil::*};
    use crate::phase3::Phase3;
    use crate::publish::executor::{execute, PublishEnv};
    use crate::publish::fake::FakeX;
    use crate::publish::gate::approve_bundle;
    use std::sync::Arc;

    fn leave_unconfirmed(conn: &Connection, draft_id: &str) {
        conn.execute("UPDATE reply_drafts SET status = 'unconfirmed', error_message = NULL WHERE id = ?1", [draft_id]).unwrap();
        conn.execute("UPDATE publish_attempts SET outcome = 'unknown', url = NULL WHERE draft_id = ?1", [draft_id]).unwrap();
        conn.execute("UPDATE draft_steps SET status = 'uncertain', detail = 'Not confirmed yet' WHERE draft_id = ?1 AND action = 'reply'", [draft_id])
            .unwrap();
    }

    async fn posted_then_left_unconfirmed(tweak: impl FnOnce(&mut crate::publish::fake::FakeState)) -> (Mutex<Connection>, String, String, FakeX, Arc<KillSwitch>) {
        let (conn, profile) = db();
        acknowledge(&conn);
        let observed = post(&conn, &profile, "111", crate::publish::fake::HANDLE, "a post worth answering");
        let draft = repo::create(&conn, &profile, &observed, None).unwrap();
        repo::save_edit(&conn, &draft, "my considered reply").unwrap();
        repo::set_actions(&conn, &draft, &["reply".into()]).unwrap();
        let fake = FakeX::new().with(tweak);
        let agent = crate::publish::fake::FakeReplyAgent(fake.clone());
        let kill = Arc::new(KillSwitch::new(false));
        let db = Mutex::new(conn);
        let env = PublishEnv {
            db: &db,
            browser: &fake.service(),
            kill: &kill,
            sink: &NullSink,
            profile_id: &profile,
            timing: Timing::INSTANT,
            step_gap_ms: (0, 0),
            shots_dir: None,
            vision: Some(&agent),
            relaunch: None,
        };
        let approval = approve_bundle(&db.lock().unwrap(), &profile, &draft, "my considered reply", false).unwrap();
        let result = execute(&env, &approval).await;
        assert!(result.ok, "{:?}", result.message);
        leave_unconfirmed(&db.lock().unwrap(), &draft);
        (db, profile, draft, fake, kill)
    }

    #[tokio::test]
    async fn an_unconfirmed_reply_already_under_the_post_is_confirmed_after_reload() {
        let (db, profile, draft, fake, kill) = posted_then_left_unconfirmed(|_| {}).await;
        fake.0.lock().unwrap().reloaded = false;
        let submits = fake.clicks().iter().filter(|c| *c == "submit").count();
        let confirmed = open_drafts(&db, &fake.service(), &kill, &profile, Timing::INSTANT, None, &Phase3::new(false).try_search_turn().unwrap()).await.unwrap();
        assert_eq!(confirmed, vec![draft.clone()]);
        assert_eq!(repo::get_view(&db.lock().unwrap(), &draft).unwrap().status, "published");
        assert_eq!(fake.clicks().iter().filter(|c| *c == "submit").count(), submits, "recheck does not post again");
        assert!(fake.0.lock().unwrap().calls.iter().any(|c| c.starts_with("navigate")), "the post is reloaded");
    }

    #[tokio::test]
    async fn an_unconfirmed_reply_that_is_not_on_the_post_stays_unconfirmed() {
        let (db, profile, draft, fake, kill) = posted_then_left_unconfirmed(|s| s.submit_ignored = false).await;
        fake.0.lock().unwrap().published.clear();
        fake.0.lock().unwrap().reply_hidden = true;
        let confirmed = open_drafts(&db, &fake.service(), &kill, &profile, Timing::INSTANT, None, &Phase3::new(false).try_search_turn().unwrap()).await.unwrap();
        assert!(confirmed.is_empty());
        assert_eq!(repo::get_view(&db.lock().unwrap(), &draft).unwrap().status, "unconfirmed");
    }
}
