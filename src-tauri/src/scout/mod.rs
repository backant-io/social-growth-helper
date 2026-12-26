//! Scout: reads the user's own X feed (in an invisible browser by default, or the visible X window), scores posts for reply potential and fills
//! the reply queue. Read-only against X; it can never act (see `crate::guard`).

pub mod adapt;
mod awake;
pub mod commands;
mod drafting;
pub mod empty;
pub mod history;
mod hold;
pub mod filter;
pub mod model;
pub mod outlier;
pub mod recover;
pub mod replies;
pub mod repo;
pub mod score;
mod scoring;
pub mod search;
pub mod session;
mod targets;
mod views;
pub mod stale_cdp;
pub mod transient;

#[cfg(test)]
mod outcome_tests;
#[cfg(test)]
mod skip_tests;
