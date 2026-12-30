use super::actions::Timing;
use super::evidence::Lookout;
use super::outcome;
use crate::browser::service::BrowserService;
use crate::control::KillSwitch;
use crate::drafts::attempts::{self, Attempt};
use crate::error::AppResult;
use crate::phase3::SearchTurn;
use rusqlite::Connection;
use std::sync::Mutex;

const PAGES_IN_ONE_LOOK: usize = 4;

pub fn is_needed(conn: &Connection, profile_id: &str) -> AppResult<bool> {
    Ok(!attempts::on_x_without_link(conn, profile_id)?.is_empty())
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
