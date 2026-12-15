//! Scout: reads the user's own X feed (in an invisible browser by default, or the visible X window), scores posts for reply potential and fills
//! the reply queue. Read-only against X; it can never act (see `crate::guard`).

pub mod adapt;
pub mod commands;
pub mod filter;
pub mod model;
pub mod outlier;
pub mod recover;
pub mod replies;
pub mod repo;
pub mod score;
pub mod search;
pub mod session;
pub mod stale_cdp;
pub mod transient;
