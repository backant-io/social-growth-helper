//! Phase 4: X Analytics ingestor, read-only widget data sandbox, starter dashboard, and reprompt builder.
//!
//! Designed as a self-contained additive module so Phase 2 (`llm/`, `style/`) and Phase 3
//! (`scout/`, `draft/`, `publish/`) merge cleanly without shared-file churn.

pub mod builder;
#[cfg(test)]
mod chart_days_tests;
pub mod commands;
pub mod csv;
pub mod dashboard;
pub mod extract;
pub mod health;
pub mod ingest;
mod numbers;
pub mod pacing;
pub mod period_retry;
mod post_metrics;
#[cfg(test)]
mod post_tracking_tests;
#[cfg(test)]
mod repair_tests;
mod prompt_words;
pub mod sandbox;
pub mod schedule;
pub mod spec;
pub mod starter;
#[cfg(test)]
mod true_numbers_tests;
pub mod views;
pub mod vision_heal;
pub mod worker;
