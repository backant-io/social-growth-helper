//! Publish ownership gate (DRF-04, DRF-11, DRF-27). [`Approval`] has private fields and no public
//! constructor: the only ways to obtain one are [`approve_bundle`] and [`approve_action`], which the Tauri
//! commands call when the user clicks Publish or an action button. The executor takes `&Approval`, so no
//! other code path (scout, drafts, a model response, a scraped post) can make X change.
//!
//! Reply and Quote carry text and only ever pass through `approve_bundle`, which requires the exact text
//! the user was shown in the confirmation. Single-action approvals refuse text actions. An original post from
//! Creator (OGC) passes through `approve_top_level` with the same rules: exact confirmed text, kill switch, and
//! acknowledgement, and it runs through the same serial worker.

use crate::auto_dm::drafts as auto_dm;
use crate::creator::drafts as ogc;
use crate::drafts::attempts;
use crate::drafts::bundle::{text_action, ActionKind, TextMode};
use crate::drafts::edit::{pre_publish_problems, text_problems, DEFAULT_MAX_CHARS};
use crate::drafts::repo;
use crate::error::{AppError, AppResult};
use crate::onboarding::require_acknowledged;
use crate::util::new_id;
use rusqlite::Connection;
use std::path::PathBuf;

#[derive(Debug, Clone)]
enum Scope {
    Bundle { draft_id: String, actions: Vec<ActionKind>, text: String, kind: &'static str },
    Single { action: ActionKind, undo: bool },
    TopLevel { ogc_draft_id: String, text: String, media: Vec<PathBuf> },
    Dm { draft_id: String, text: String },
}

#[derive(Debug, Clone)]
pub struct Approval {
    ref_id: String,
    scope: Scope,
    platform_post_id: String,
    handle: String,
    post_text: String,
}

impl Approval {
    pub fn ref_id(&self) -> &str {
        &self.ref_id
    }
    pub fn platform_post_id(&self) -> &str {
        &self.platform_post_id
    }
    pub fn handle(&self) -> &str {
        &self.handle
    }
    pub fn post_text(&self) -> &str {
        &self.post_text
    }
    pub fn source(&self) -> &'static str {
        match self.scope {
            Scope::Bundle { .. } => "publish",
            Scope::Single { .. } => "action_click",
            Scope::TopLevel { .. } => "ogc_publish",
            Scope::Dm { .. } => "auto_dm",
        }
    }
    pub fn draft_id(&self) -> Option<&str> {
        match &self.scope {
            Scope::Bundle { draft_id, .. } => Some(draft_id),
            // OGC and Auto DM use dedicated tables; reply_drafts helpers must not see their ids.
            Scope::Single { .. } | Scope::TopLevel { .. } | Scope::Dm { .. } => None,
        }
    }

    /// For an approved Auto DM: the draft id and exact text.
    pub fn dm(&self) -> Option<(&str, &str)> {
        match &self.scope {
            Scope::Dm { draft_id, text } => Some((draft_id, text)),
            _ => None,
        }
    }
    pub fn bundle(&self) -> Vec<ActionKind> {
        match &self.scope {
            Scope::Bundle { actions, .. } => actions.clone(),
            Scope::Single { action, .. } => vec![*action],
            Scope::TopLevel { .. } | Scope::Dm { .. } => vec![],
        }
    }
    pub fn undo(&self) -> bool {
        matches!(self.scope, Scope::Single { undo: true, .. })
    }
    /// The exact approved text (empty for bundles without a text action).
    pub fn text(&self) -> &str {
        match &self.scope {
            Scope::Bundle { text, .. } => text,
            Scope::TopLevel { text, .. } => text,
            Scope::Dm { text, .. } => text,
            Scope::Single { .. } => "",
        }
    }
    pub fn kind(&self) -> &'static str {
        match &self.scope {
            Scope::Bundle { kind, .. } => kind,
            Scope::Single { .. } => "single_action",
            Scope::TopLevel { .. } => "ogc",
            Scope::Dm { .. } => "dm",
        }
    }
    /// For an approved OGC post: the Creator draft id, the exact text, and the attachments.
    pub fn top_level(&self) -> Option<(&str, &str, &[PathBuf])> {
        match &self.scope {
            Scope::TopLevel { ogc_draft_id, text, media } => Some((ogc_draft_id, text, media)),
            _ => None,
        }
    }
}

fn require_open(kill_engaged: bool) -> AppResult<()> {
    if kill_engaged {
        return Err(AppError::Validation("Everything is paused (kill switch on). Resume it before publishing.".into()));
    }
    Ok(())
}

fn refuse_a_repeat(conn: &Connection, profile_id: &str, draft_id: &str, text: &str) -> AppResult<()> {
    match attempts::refusal(conn, profile_id, draft_id, text)? {
        Some(why) => Err(AppError::Validation(why)),
        None => Ok(()),
    }
}

#[derive(Debug, Clone)]
pub struct Confirmed {
    pub text: String,
    pub mode: TextMode,
    pub also_like: bool,
    pub repeat_ok: bool,
}

fn ask_before_a_repeat(conn: &Connection, profile_id: &str, draft_id: &str, text: &str, repeat_ok: bool) -> AppResult<()> {
    if repeat_ok || text.trim().is_empty() || attempts::refusal(conn, profile_id, draft_id, text)?.is_some() {
        return Ok(());
    }
    match attempts::posted_earlier(conn, profile_id, text)? {
        Some(what) => Err(AppError::AskBeforeRepeat(format!("You already posted exactly this text: {what}. Post it again?"))),
        None => Ok(()),
    }
}

impl Confirmed {
    fn actions(&self) -> Vec<String> {
        let like = (self.also_like && self.mode == TextMode::Reply).then_some("like");
        like.into_iter().chain([self.mode.as_str()]).map(str::to_string).collect()
    }
}

pub fn approve_confirmed(conn: &Connection, profile_id: &str, draft_id: &str, seen: &Confirmed, kill_engaged: bool) -> AppResult<Approval> {
    let stored = crate::drafts::bundle::draft_kind(&repo::bundle_of(conn, draft_id)?);
    if stored != seen.mode.as_str() {
        return Err(AppError::Validation(format!("This draft is now a {stored}, not a {}. Look at it and confirm again.", seen.mode.as_str())));
    }
    if text_action(&repo::bundle_of(conn, draft_id)?).is_some() {
        ask_before_a_repeat(conn, profile_id, draft_id, &seen.text, seen.repeat_ok)?;
    }
    repo::set_actions(conn, draft_id, &seen.actions())?;
    approve_bundle(conn, profile_id, draft_id, &seen.text, kill_engaged)
}

pub struct ConfirmedPost {
    pub text: String,
    pub media: Vec<String>,
    pub repeat_ok: bool,
}

pub fn approve_confirmed_post(conn: &Connection, profile_id: &str, draft_id: &str, seen: &ConfirmedPost, max_chars: usize, kill_engaged: bool) -> AppResult<Approval> {
    ask_before_a_repeat(conn, profile_id, draft_id, &seen.text, seen.repeat_ok)?;
    approve_top_level(conn, profile_id, draft_id, &seen.text, &seen.media, max_chars, kill_engaged)
}

pub fn check_thread(conn: &Connection, profile_id: &str, parts: &[(String, ConfirmedPost)], max_chars: usize, kill_engaged: bool) -> AppResult<()> {
    if parts.len() < 2 {
        return Err(AppError::Validation("A thread needs at least two parts.".into()));
    }
    let mut before: Option<ogc::OgcDraft> = None;
    for (i, (draft_id, seen)) in parts.iter().enumerate() {
        let draft = ogc::get(conn, profile_id, draft_id)?.ok_or_else(|| AppError::Validation(format!("Part {} was not found.", i + 1)))?;
        let in_part = |e: AppError| match e {
            AppError::Validation(why) => AppError::Validation(format!("Part {}: {why}", i + 1)),
            other => other,
        };
        if draft.status == "published" {
            crate::creator::queue::require_answer_to(conn, &draft, before.as_ref()).map_err(in_part)?;
            before = Some(draft);
            continue;
        }
        if parts[..i].iter().any(|(id, earlier)| id == draft_id || attempts::same_text(&earlier.text, &seen.text)) {
            return Err(in_part(AppError::Validation("It has the same text as an earlier part.".into())));
        }
        require_own_post_can_go_out(conn, profile_id, draft_id, &seen.text, max_chars, kill_engaged).map_err(in_part)?;
        ogc::check_claim(&draft, &seen.text, &seen.media, max_chars).map_err(in_part)?;
        ask_before_a_repeat(conn, profile_id, draft_id, &seen.text, seen.repeat_ok)?;
        before = Some(draft);
    }
    Ok(())
}

struct PostToAnswer {
    handle: String,
    id: String,
}

fn post_to_answer(conn: &Connection, profile_id: &str, draft_id: &str) -> AppResult<Option<PostToAnswer>> {
    let Some(before) = crate::creator::queue::previous_part(conn, profile_id, draft_id)? else { return Ok(None) };
    if before.status != "published" {
        return Err(AppError::Validation("Post the part before this one first.".into()));
    }
    let link = before.published_url.ok_or_else(|| AppError::Validation("The part before this one is on X, but X does not show its link yet. Try again in a minute.".into()))?;
    let (handle, id) = super::checklist::parse_post_url(&link)?;
    Ok(Some(PostToAnswer { handle, id }))
}

/// The user clicked Publish and confirmed `confirmed_text` for `draft_id`.
pub(in crate::publish) fn approve_bundle(conn: &Connection, profile_id: &str, draft_id: &str, confirmed_text: &str, kill_engaged: bool) -> AppResult<Approval> {
    require_open(kill_engaged)?;
    require_acknowledged(conn)?;
    let view = repo::get_view(conn, draft_id)?;
    if !matches!(view.status.as_str(), "draft" | "failed") {
        return Err(AppError::Validation(format!("this draft is {}; it cannot be published again", view.status)));
    }
    let actions = repo::bundle_of(conn, draft_id)?;
    let text_kind = text_action(&actions);
    if text_kind.is_some() && confirmed_text != view.edited_text {
        return Err(AppError::Validation("The text changed after the confirmation opened. Review it and confirm again.".into()));
    }
    let style = repo::load_style(conn, profile_id)?;
    let problems = pre_publish_problems(&view.edited_text, &actions, DEFAULT_MAX_CHARS, &style.banned, &[]);
    if !problems.is_empty() {
        return Err(AppError::Validation(problems.join(" ")));
    }
    if text_kind.is_some() {
        refuse_a_repeat(conn, profile_id, draft_id, &view.edited_text)?;
    }
    for a in &actions {
        match repo::step_status(conn, draft_id, *a)?.as_deref() {
            Some("done") | Some("skipped") => {}
            _ => repo::upsert_step(conn, draft_id, *a, "pending", None)?,
        }
    }
    super::repo::mark_approved(conn, draft_id)?;
    Ok(Approval {
        ref_id: new_id(),
        platform_post_id: view.post.platform_post_id.clone(),
        handle: view.post.handle.clone(),
        post_text: view.post.text.clone(),
        scope: Scope::Bundle { draft_id: draft_id.to_string(), actions, text: if text_kind.is_some() { view.edited_text } else { String::new() }, kind: crate::drafts::bundle::draft_kind(&repo::bundle_of(conn, draft_id)?) },
    })
}

/// The user clicked Publish on a Creator draft and confirmed `expected_text`. Claims the draft atomically, so a
/// second click cannot publish it again.
pub fn approve_top_level(conn: &Connection, profile_id: &str, ogc_draft_id: &str, expected_text: &str, expected_media: &[String], max_chars: usize, kill_engaged: bool) -> AppResult<Approval> {
    require_own_post_can_go_out(conn, profile_id, ogc_draft_id, expected_text, max_chars, kill_engaged)?;
    let target = post_to_answer(conn, profile_id, ogc_draft_id)?.unwrap_or(PostToAnswer { handle: String::new(), id: String::new() });
    let claimed = ogc::claim(conn, profile_id, ogc_draft_id, expected_text, expected_media, max_chars)?;
    Ok(Approval {
        ref_id: new_id(),
        platform_post_id: target.id,
        handle: target.handle,
        post_text: claimed.text().to_string(),
        scope: Scope::TopLevel { ogc_draft_id: claimed.draft_id().to_string(), text: claimed.text().to_string(), media: claimed.media().to_vec() },
    })
}

fn require_own_post_can_go_out(conn: &Connection, profile_id: &str, draft_id: &str, text: &str, max_chars: usize, kill_engaged: bool) -> AppResult<()> {
    require_open(kill_engaged)?;
    require_acknowledged(conn)?;
    let style = repo::load_style(conn, profile_id)?;
    let problems = text_problems(text, max_chars, &style.banned, &[]);
    if !problems.is_empty() {
        return Err(AppError::Validation(problems.join(" ")));
    }
    refuse_a_repeat(conn, profile_id, draft_id, text)
}

/// The user clicked one of the no-text action buttons (or its reversal) on a post.
pub fn approve_action(conn: &Connection, observed_post_id: &str, action: ActionKind, undo: bool, kill_engaged: bool) -> AppResult<Approval> {
    require_open(kill_engaged)?;
    require_acknowledged(conn)?;
    if action.is_text() {
        return Err(AppError::Validation("Reply and Quote post your own words, so they only go through Publish.".into()));
    }
    let post = repo::post_by_observed(conn, observed_post_id)?;
    Ok(Approval { ref_id: new_id(), platform_post_id: post.platform_post_id, handle: post.handle, post_text: post.text, scope: Scope::Single { action, undo } })
}

/// The user confirmed Send on an Auto DM draft. Requires Auto DM on, under daily cap, exact text,
/// kill switch clear, and rules acknowledgement. Claims the draft so a second click cannot resend.
pub fn approve_dm(conn: &Connection, profile_id: &str, draft_id: &str, expected_text: &str, kill_engaged: bool) -> AppResult<Approval> {
    require_open(kill_engaged)?;
    require_acknowledged(conn)?;
    let settings = crate::auto_dm::get_settings(conn);
    if !settings.enabled {
        return Err(AppError::Validation("Auto DM is off. Turn it on in Settings.".into()));
    }
    auto_dm::require_under_cap(conn, profile_id, draft_id)?;
    let claimed = auto_dm::claim(conn, profile_id, draft_id, expected_text)?;
    Ok(Approval {
        ref_id: new_id(),
        platform_post_id: String::new(),
        handle: claimed.handle().to_string(),
        post_text: String::new(),
        scope: Scope::Dm {
            draft_id: claimed.draft_id().to_string(),
            text: claimed.text().to_string(),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drafts::repo::testutil::*;

    fn ready() -> (Connection, String, String, String) {
        let (conn, profile) = db();
        acknowledge(&conn);
        let o = post(&conn, &profile, "111", "naval", "a post");
        let d = repo::create(&conn, &profile, &o, None).unwrap();
        repo::save_edit(&conn, &d, "my reply").unwrap();
        (conn, profile, o, d)
    }

    #[test]
    fn publish_requires_the_exact_confirmed_text() {
        let (conn, profile, _, d) = ready();
        let err = approve_bundle(&conn, &profile, &d, "my reply (edited later)", false).unwrap_err().to_string();
        assert!(err.contains("changed after"));
        assert_eq!(repo::get_view(&conn, &d).unwrap().status, "draft", "a refused approval changes nothing");
        let a = approve_bundle(&conn, &profile, &d, "my reply", false).unwrap();
        assert_eq!((a.text(), a.source(), a.kind()), ("my reply", "publish", "reply"));
        assert_eq!(repo::get_view(&conn, &d).unwrap().status, "queued_for_publish");
        assert!(repo::get_view(&conn, &d).unwrap().steps.iter().all(|s| s.status == "pending"));
    }

    #[test]
    fn publish_runs_prechecks_and_respects_the_kill_switch_and_acknowledgement() {
        let (conn, profile, _, d) = ready();
        repo::save_edit(&conn, &d, &"x".repeat(300)).unwrap();
        assert!(approve_bundle(&conn, &profile, &d, &"x".repeat(300), false).unwrap_err().to_string().contains("300 characters"));
        repo::save_edit(&conn, &d, "fine").unwrap();
        assert!(approve_bundle(&conn, &profile, &d, "fine", true).unwrap_err().to_string().contains("paused"));
        let (conn2, profile2) = db();
        let o = post(&conn2, &profile2, "1", "a", "t");
        let d2 = repo::create(&conn2, &profile2, &o, None).unwrap();
        repo::save_edit(&conn2, &d2, "hi").unwrap();
        assert!(matches!(approve_bundle(&conn2, &profile2, &d2, "hi", false), Err(AppError::RulesNotAcknowledged)));
    }

    #[test]
    fn single_actions_refuse_text_and_accept_reversals() {
        let (conn, _, o, _) = ready();
        assert!(approve_action(&conn, &o, ActionKind::Reply, false, false).is_err());
        assert!(approve_action(&conn, &o, ActionKind::Quote, false, false).is_err());
        let a = approve_action(&conn, &o, ActionKind::Like, true, false).unwrap();
        assert!(a.undo() && a.draft_id().is_none() && a.text().is_empty());
        assert_eq!(a.source(), "action_click");
    }

    #[test]
    fn retry_keeps_done_steps_and_resets_failed_ones() {
        let (conn, profile, _, d) = ready();
        repo::set_actions(&conn, &d, &["like".into(), "reply".into()]).unwrap();
        repo::upsert_step(&conn, &d, ActionKind::Like, "done", None).unwrap();
        repo::upsert_step(&conn, &d, ActionKind::Reply, "failed", Some("boom")).unwrap();
        repo::set_status(&conn, &d, "failed", Some("boom")).unwrap();
        approve_bundle(&conn, &profile, &d, "my reply", false).unwrap();
        let s = repo::steps(&conn, &d).unwrap();
        assert_eq!((s[0].status.as_str(), s[1].status.as_str()), ("done", "pending"));
    }

    #[test]
    fn top_level_post_needs_acknowledgement_kill_switch_and_exact_text() {
        let (conn, profile) = db();
        let d = crate::creator::drafts::insert(
            &conn,
            &profile,
            &crate::creator::drafts::NewDraft { format_id: None, batch_id: None, topic_seed: "t", text: "hi there", model_used: "m", status: "variant", similarity: None },
        )
        .unwrap();
        assert!(matches!(approve_top_level(&conn, &profile, &d.id, "hi there", &[], 280, false), Err(AppError::RulesNotAcknowledged)));
        acknowledge(&conn);
        assert!(approve_top_level(&conn, &profile, &d.id, "hi there", &[], 280, true).unwrap_err().to_string().contains("paused"));
        assert!(approve_top_level(&conn, &profile, &d.id, "other", &[], 280, false).unwrap_err().to_string().contains("changed"));
        let a = approve_top_level(&conn, &profile, &d.id, "hi there", &[], 280, false).unwrap();
        assert_eq!((a.source(), a.kind(), a.draft_id(), a.text()), ("ogc_publish", "ogc", None, "hi there"));
        assert_eq!(a.top_level().map(|(id, text, media)| (id.to_string(), text.to_string(), media.len())), Some((d.id.clone(), "hi there".into(), 0)));
        assert!(approve_top_level(&conn, &profile, &d.id, "hi there", &[], 280, false).is_err(), "a second click cannot claim it again");
    }

    fn variant(conn: &Connection, profile: &str, text: &str) -> String {
        crate::creator::drafts::insert(
            conn,
            profile,
            &crate::creator::drafts::NewDraft { format_id: None, batch_id: None, topic_seed: "t", text, model_used: "m", status: "variant", similarity: None },
        )
        .unwrap()
        .id
    }

    #[test]
    fn top_level_post_runs_the_banned_phrase_check_without_claiming_the_draft() {
        let (conn, profile) = db();
        acknowledge(&conn);
        conn.execute(
            "INSERT INTO style_guides (id, profile_id, version, free_text_guide, banned_patterns_json, is_active, created_at) VALUES ('g',?1,1,'Plain.','[\"synergy\"]',1,'t')",
            [&profile],
        )
        .unwrap();
        let d = variant(&conn, &profile, "Pure Synergy wins");
        let err = approve_top_level(&conn, &profile, &d, "Pure Synergy wins", &[], 280, false).unwrap_err().to_string();
        assert!(err.contains("banned phrase"), "{err}");
        let status: String = conn.query_row("SELECT status FROM ogc_drafts WHERE id=?1", [&d], |r| r.get(0)).unwrap();
        assert_eq!(status, "variant", "a refused approval changes nothing");
    }

    #[test]
    fn a_text_that_is_already_on_x_goes_out_again_only_after_a_question() {
        let (conn, profile) = db();
        acknowledge(&conn);
        let ask = |id: &str, text: &str, repeat_ok: bool| approve_confirmed_post(&conn, &profile, id, &ConfirmedPost { text: text.into(), media: vec![], repeat_ok }, 280, false);
        let first = variant(&conn, &profile, "Ship small, ship often");
        ogc::mark_published(&conn, &profile, &first, None).unwrap();
        let again = variant(&conn, &profile, "ship small,  ship often");
        let question = ask(&again, "ship small,  ship often", false).unwrap_err();
        assert!(matches!(question, AppError::AskBeforeRepeat(_)));
        assert!(question.to_string().starts_with("[ask:repeat] You already posted exactly this text: your own post of 2"), "{question}");
        assert_eq!(ogc::get(&conn, &profile, &again).unwrap().unwrap().status, "variant", "a question changes nothing");
        assert!(ask(&again, "ship small,  ship often", true).is_ok());

        let o = post(&conn, &profile, "5", "a", "t");
        let reply = repo::create(&conn, &profile, &o, None).unwrap();
        repo::save_edit(&conn, &reply, "Reply text that went out").unwrap();
        repo::set_status(&conn, &reply, "published", None).unwrap();
        let copy = variant(&conn, &profile, "Reply text that went out");
        assert!(ask(&copy, "Reply text that went out", false).unwrap_err().to_string().contains("your reply to @a"));

        let fresh = variant(&conn, &profile, "Something new entirely");
        assert!(ask(&fresh, "Something new entirely", false).is_ok());
    }

    #[test]
    fn a_like_goes_out_only_when_the_user_saw_the_switch_on() {
        for (mode, also_like, stored, wanted) in [
            (TextMode::Reply, true, "reply", vec![ActionKind::Like, ActionKind::Reply]),
            (TextMode::Reply, false, "reply", vec![ActionKind::Reply]),
            (TextMode::Quote, true, "quote", vec![ActionKind::Quote]),
        ] {
            let (conn, profile, _, d) = ready();
            repo::set_actions(&conn, &d, &["like".into(), "follow".into(), stored.into()]).unwrap();
            let seen = Confirmed { text: "my reply".into(), mode, also_like, repeat_ok: false };
            let approval = approve_confirmed(&conn, &profile, &d, &seen, false).unwrap();
            assert_eq!(approval.bundle(), wanted, "{stored} with also_like={also_like}");
            assert_eq!(repo::bundle_of(&conn, &d).unwrap(), wanted, "a retry does the same");
        }
    }

    #[test]
    fn an_own_post_goes_out_as_a_reply_or_quote_only_after_the_same_question() {
        for (mode, action) in [(TextMode::Reply, "reply"), (TextMode::Quote, "quote")] {
            let (conn, profile, _, d) = ready();
            let own = variant(&conn, &profile, "my reply");
            ogc::mark_published(&conn, &profile, &own, None).unwrap();
            repo::set_actions(&conn, &d, &[action.into()]).unwrap();
            let seen = |repeat_ok| Confirmed { text: "my reply".into(), mode, also_like: false, repeat_ok };
            assert!(matches!(approve_confirmed(&conn, &profile, &d, &seen(false), false), Err(AppError::AskBeforeRepeat(_))));
            assert!(approve_confirmed(&conn, &profile, &d, &seen(true), false).is_ok());
        }
    }
}
