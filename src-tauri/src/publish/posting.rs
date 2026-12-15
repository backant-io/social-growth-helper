use super::attempts::{self, Attempt, Standing, Submission};
use super::evidence::{Lookout, Sighting};
use super::outcome;
use crate::browser::{BrowserDriver, BrowserError};
use crate::error::{AppError, AppResult};
use rusqlite::Connection;
use std::sync::Mutex;

const SAME_TEXT_ELSEWHERE: &str = "Another draft with the same text is not confirmed yet. Check X before you post it again.";
const ALREADY_POSTED: &str = "You already posted exactly this text.";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotPosted(String);

impl NotPosted {
    pub fn because(reason: impl Into<String>) -> Self {
        Self(reason.into())
    }

    pub fn reason(&self) -> &str {
        &self.0
    }
}

impl From<BrowserError> for NotPosted {
    fn from(e: BrowserError) -> Self {
        Self(e.to_string())
    }
}

impl From<AppError> for NotPosted {
    fn from(e: AppError) -> Self {
        Self(e.to_string())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PostResult {
    Posted { url: Option<String> },
    Unconfirmed,
}

pub struct PostButton {
    pub x: f64,
    pub y: f64,
}

#[must_use]
pub struct Pressed(Attempt);

pub struct Ledger<'a> {
    pub db: &'a Mutex<Connection>,
    pub profile_id: &'a str,
    pub submission: Submission,
}

impl Ledger<'_> {
    pub async fn settle_earlier(&self, eyes: &Lookout<'_>) -> Result<Option<PostResult>, NotPosted> {
        let (standing, open) = self.earlier()?;
        if let Standing::OnX { url, .. } = standing {
            return Ok(Some(PostResult::Posted { url }));
        }
        for attempt in open {
            let own = attempt.submission.draft_id == self.submission.draft_id;
            match eyes.look_for(&attempt).await {
                Sighting::Found { url } if own => return Ok(Some(self.posted(&attempt, url))),
                Sighting::Found { url } => {
                    let db = self.db.lock().unwrap();
                    attempts::mark_on_x(&db, &attempt, url.as_deref())?;
                    outcome::settle_known(&db)?;
                }
                Sighting::Absent => attempts::mark_not_on_x(&self.db.lock().unwrap(), &attempt)?,
                Sighting::Unclear if own => return Ok(Some(PostResult::Unconfirmed)),
                Sighting::Unclear => return Err(NotPosted::because(SAME_TEXT_ELSEWHERE)),
            }
        }
        if attempts::posted_by_another_draft(&self.db.lock().unwrap(), self.profile_id, &self.submission)? {
            return Err(NotPosted::because(ALREADY_POSTED));
        }
        Ok(None)
    }

    fn earlier(&self) -> AppResult<(Standing, Vec<Attempt>)> {
        let db = self.db.lock().unwrap();
        Ok((attempts::standing(&db, &self.submission.draft_id)?, attempts::unresolved(&db, self.profile_id, &self.submission)?))
    }

    fn about_to_click(&self) -> AppResult<Attempt> {
        attempts::record_click(&self.db.lock().unwrap(), self.profile_id, &self.submission)
    }

    pub async fn press(&self, d: &dyn BrowserDriver, button: PostButton) -> Result<Pressed, NotPosted> {
        let attempt = self.about_to_click()?;
        if let Err(e) = d.click_point(button.x, button.y).await {
            log::warn!("the answer to the click on Post is lost for draft {}: {e}", self.submission.draft_id);
        }
        Ok(Pressed(attempt))
    }

    pub async fn result(&self, pressed: Pressed, eyes: &Lookout<'_>) -> PostResult {
        let Pressed(attempt) = pressed;
        match eyes.result_of(&attempt).await {
            Sighting::Found { url } => self.posted(&attempt, url),
            Sighting::Absent | Sighting::Unclear => PostResult::Unconfirmed,
        }
    }

    fn posted(&self, attempt: &Attempt, url: Option<String>) -> PostResult {
        match attempts::mark_on_x(&self.db.lock().unwrap(), attempt, url.as_deref()) {
            Ok(()) => PostResult::Posted { url },
            Err(e) => {
                log::error!("could not store that draft {} is on X: {e}", self.submission.draft_id);
                PostResult::Unconfirmed
            }
        }
    }
}
