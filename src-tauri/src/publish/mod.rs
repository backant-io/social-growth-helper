//! Publish: the only code that changes anything on X. Every entry point needs an [`gate::Approval`], a value that
//! only `gate` can create and only an explicit user click (a Tauri command in `commands`) asks it to.

pub mod actions;
pub mod checklist;
pub mod commands;
pub mod compose;
pub mod evidence;
pub mod executor;
pub mod gate;
pub mod nav_heal;
pub mod needs_answer;
pub mod outcome;
pub mod pacing;
pub mod posting;
pub mod queue;
pub mod ready;
pub mod reconfirm;
pub mod reply_agent;
pub mod repo;
pub mod shown;
pub mod thread;
pub mod vision;

#[cfg(test)]
mod fake;

#[cfg(test)]
mod flow_tests;

#[cfg(test)]
mod link_tests;

#[cfg(test)]
mod replay_tests;

#[cfg(test)]
mod retry_tests;

#[cfg(test)]
mod same_text_tests;

#[cfg(test)]
mod review_tests;

#[cfg(test)]
mod third_review_tests;

#[cfg(test)]
mod thread_tests;
