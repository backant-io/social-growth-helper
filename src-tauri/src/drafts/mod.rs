//! Reply drafts: variants, editing, bundles and pre-publish checks. Nothing here can publish; the
//! only way to post is `publish::gate`, which needs an approval created by an explicit user click.

pub mod answer;
pub mod attempts;
pub mod bundle;
pub mod commands;
pub mod edit;
pub mod generate;
pub mod links;
pub mod repo;
pub mod skip;

#[cfg(test)]
mod answer_tests;
#[cfg(test)]
mod own_text_tests;
