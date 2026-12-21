use super::evidence::Lookout;
use crate::browser::{BrowserDriver, BrowserError};
use crate::drafts::attempts::{self, Attempt, Submission};
use crate::error::AppError;
use rusqlite::Connection;
use std::sync::Mutex;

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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PostResult {
    Posted,
    Unconfirmed,
}

pub struct PostButton {
    pub x: f64,
    pub y: f64,
}

#[must_use]
pub struct Pressed(Attempt);

impl Pressed {
    pub fn attempt(&self) -> &Attempt {
        &self.0
    }
}

pub struct Ledger<'a> {
    pub db: &'a Mutex<Connection>,
    pub profile_id: &'a str,
    pub submission: Submission,
}

impl Ledger<'_> {
    pub fn refuse_a_repeat(&self) -> Result<(), NotPosted> {
        match attempts::refusal(&self.db.lock().unwrap(), self.profile_id, &self.submission.draft_id, &self.submission.text)? {
            Some(why) => Err(NotPosted::because(why)),
            None => Ok(()),
        }
    }

    pub async fn press(&self, d: &dyn BrowserDriver, button: PostButton, eyes: &Lookout<'_>) -> Result<Pressed, NotPosted> {
        let account = eyes.account().await;
        let attempt = attempts::record_click(&self.db.lock().unwrap(), self.profile_id, &self.submission, account.as_deref())?;
        if eyes.kill.is_engaged() {
            attempts::mark_no_click(&self.db.lock().unwrap(), &attempt.id)?;
            return Err(NotPosted::because("Stopped by the kill switch before posting."));
        }
        if let Err(e) = d.click_point(button.x, button.y).await {
            log::warn!("the answer to the click on Post is lost for draft {}: {e}", self.submission.draft_id);
        }
        Ok(Pressed(attempt))
    }

    pub async fn result(&self, pressed: Pressed, eyes: &Lookout<'_>) -> PostResult {
        let proof = eyes.proof_of(pressed.attempt()).await;
        self.finish(&pressed, proof)
    }

    pub fn finish(&self, pressed: &Pressed, proof: Option<super::evidence::Proof>) -> PostResult {
        let Some(proof) = proof else {
            return PostResult::Unconfirmed;
        };
        match attempts::mark_on_x(&self.db.lock().unwrap(), &pressed.attempt().id, proof.url.as_deref()) {
            Ok(()) => PostResult::Posted,
            Err(e) => {
                log::error!("could not store that draft {} is on X: {e}", self.submission.draft_id);
                PostResult::Unconfirmed
            }
        }
    }
}
