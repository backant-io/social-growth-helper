use super::analyzers::{edit_report, load_edit_samples, EditReport, MIN_PHRASE_COUNT, MIN_SCORED};
use super::outcomes::{OutcomeItem, MATURE_AGE_HOURS};
use super::store;
use crate::analytics::schedule::{compute_schedule, now_unix_secs, TrackedPostSchedule};
use crate::analytics::{health, pacing};
use crate::error::AppResult;
use rusqlite::Connection;
use std::collections::HashMap;

#[derive(Default)]
struct WaitingReplies {
    young: usize,
    without_link: usize,
    too_old: usize,
    without_views: usize,
    will_be_read: usize,
}

impl WaitingReplies {
    fn load(conn: &Connection, profile_id: &str, items: &[OutcomeItem]) -> AppResult<Self> {
        let schedule = compute_schedule(conn, profile_id, now_unix_secs())?.items;
        let posts: HashMap<&str, &TrackedPostSchedule> = schedule.iter().map(|p| (p.draft_id.as_str(), p)).collect();
        let mut replies = Self::default();
        for item in items.iter().filter(|i| !i.mature) {
            let Some(post) = posts.get(item.draft_id.as_str()) else {
                replies.without_link += 1;
                continue;
            };
            if post.age_hours > pacing::MAX_TRACKED_AGE_HOURS {
                replies.too_old += 1;
            } else if pacing::load_state(conn, profile_id, &post.platform_post_id)?.is_some_and(|s| s.retired) {
                replies.without_views += 1;
            } else {
                replies.will_be_read += 1;
                replies.young += usize::from(post.age_hours < MATURE_AGE_HOURS);
            }
        }
        Ok(replies)
    }
}

fn missing_results(conn: &Connection, profile_id: &str, items: &[OutcomeItem]) -> AppResult<Option<String>> {
    if items.is_empty() {
        return Ok(Some("There are no published replies yet. Learning starts when your first replies are on X.".into()));
    }
    let ready = ready_results(items);
    if ready >= MIN_SCORED {
        return Ok(None);
    }
    let replies = WaitingReplies::load(conn, profile_id, items)?;
    let mut text = format!("{ready} of {} replies have a view count from 24 hours or more after the reply. Learning needs {MIN_SCORED}.", items.len());
    let last_day = pacing::MAX_TRACKED_AGE_HOURS / 24.0;
    let reasons = [
        (replies.young, format!(" {} are less than 24 hours old.", replies.young)),
        (replies.without_link, format!(" {} have no link to X, so the app cannot read them.", replies.without_link)),
        (replies.too_old, format!(" {} are more than {last_day} days old, so the app does not open them again.", replies.too_old)),
        (replies.without_views, format!(" X shows no view count for {}.", replies.without_views)),
    ];
    text.extend(reasons.into_iter().filter(|(count, _)| *count > 0).map(|(_, reason)| reason));
    text.push_str(&match replies.will_be_read {
        _ if health::load_status(conn).blocked.is_some() => " X asks you to sign in before the app can read more.".into(),
        0 => " New replies give the missing results.".into(),
        count => format!(" The app reads {count} by itself."),
    });
    Ok(Some(text))
}

fn ready_results(items: &[OutcomeItem]) -> usize {
    items.iter().filter(|i| i.mature).count()
}

fn missing_edits(edits: &EditReport) -> Option<String> {
    (edits.edited_drafts < MIN_PHRASE_COUNT)
        .then(|| format!("You changed {} of {} drafts. Learning needs {MIN_PHRASE_COUNT} changed drafts to learn from your edits.", edits.edited_drafts, edits.drafts))
}

pub fn missing_data(conn: &Connection, profile_id: &str, items: &[OutcomeItem], edits: &EditReport) -> AppResult<Vec<String>> {
    Ok(missing_results(conn, profile_id, items)?.into_iter().chain(missing_edits(edits)).collect())
}

pub fn examined_data(items: &[OutcomeItem], edits: &EditReport) -> Option<String> {
    let (ready, edited) = (ready_results(items), edits.edited_drafts);
    match (ready >= MIN_SCORED, edited >= MIN_PHRASE_COUNT) {
        (true, true) => Some(format!("No new pattern in the results of {ready} replies and {edited} changed drafts.")),
        (true, false) => Some(format!("No new pattern in the results of {ready} replies.")),
        (false, true) => Some(format!("No new pattern in your {edited} changed drafts.")),
        (false, false) => None,
    }
}

pub fn why_nothing_new(conn: &Connection, profile_id: &str, items: &[OutcomeItem]) -> AppResult<String> {
    let open = store::proposed_count(conn, profile_id)?;
    if open > 0 {
        return Ok(format!("Nothing new. {open} {} for your decision.", if open == 1 { "suggestion waits" } else { "suggestions wait" }));
    }
    let edits = edit_report(&load_edit_samples(conn, profile_id, None)?);
    let missing = missing_data(conn, profile_id, items, &edits)?;
    Ok(examined_data(items, &edits).into_iter().chain(missing).collect::<Vec<_>>().join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::learning::patch::tests::db;
    use crate::learning::patch::PatchOp;
    use crate::learning::reflection::{compute_signals, run, run_if_due, Mode, AUTO_INTERVAL_HOURS};
    use crate::learning::store::list;
    use crate::util::format_unix;
    use rusqlite::params;

    struct Reply {
        views: Option<i64>,
        read_after_hours: f64,
        minutes_after_post: i64,
        hours_ago: i64,
        text: String,
    }

    fn publish(c: &Connection, pid: &str, i: usize, r: &Reply) {
        let at = crate::analytics::schedule::now_unix_secs() - r.hours_ago * 3600;
        let id = format!("r{i}");
        c.execute(
            "INSERT INTO observed_posts (id, profile_id, platform_post_id, author_handle, text, feed_source, posted_at, first_seen_at, metrics_at_capture_json)
             VALUES (?1, ?2, ?1, 'someone', 'a post', 'for_you', ?3, ?3, '{}')",
            params![id, pid, format_unix(at - r.minutes_after_post * 60)],
        )
        .unwrap();
        c.execute(
            "INSERT INTO reply_drafts (id, profile_id, observed_post_id, initial_text, edited_text, model_used, style_guide_version, status, published_at, published_post_id, created_at)
             VALUES (?1, ?2, ?1, ?3, ?3, 'model', 1, 'published', ?4, 'x' || ?1, ?4)",
            params![id, pid, r.text, format_unix(at)],
        )
        .unwrap();
        c.execute(
            "INSERT INTO analytics_snapshots (id, profile_id, scope, platform_post_id, draft_kind, draft_id, captured_at, age_hours, impressions)
             VALUES (?1, ?2, 'post', 'x' || ?1, 'reply', ?1, ?3, ?4, ?5)",
            params![id, pid, format_unix(at + (r.read_after_hours * 3600.0) as i64), r.read_after_hours, r.views],
        )
        .unwrap();
    }

    fn unedited_replies(c: &Connection, pid: &str, count: usize, views: impl Fn(usize) -> Option<i64>, read_after_hours: f64) {
        for i in 0..count {
            let reply = Reply {
                views: views(i),
                read_after_hours,
                minutes_after_post: if i % 4 == 0 { 8 } else { 240 },
                hours_ago: 48 + i as i64,
                text: format!("A reply with number {i} and its own words"),
            };
            publish(c, pid, i, &reply);
        }
    }

    #[test]
    fn the_automatic_pass_learns_from_180_replies_that_were_never_edited() {
        let (_d, c, pid) = db();
        let noise = [30, 55, 80, 45, 120, 65, 38, 210, 72, 50, 95];
        unedited_replies(&c, &pid, 180, |i| Some(noise[i % noise.len()] * if i % 4 == 0 { 3 } else { 1 }), 26.0);
        let summary = run(&c, &pid, Mode::Light, vec![], None).unwrap();
        assert!(summary.insights_created >= 3, "{}", summary.note);
        assert!(!summary.low_confidence);
        let cards = list(&c, &pid, &["proposed"]).unwrap();
        let timing = cards.iter().find(|i| i.category == "scout_timing").unwrap();
        assert!(timing.hypothesis.contains("under 15 minutes"), "{}", timing.hypothesis);
        assert!(cards.iter().any(|i| i.category == "few_shot_promotion"));
        assert!(compute_signals(&c, &pid).unwrap().missing.iter().all(|m| !m.contains("view count")));
    }

    #[test]
    fn one_viral_reply_in_a_small_group_is_not_a_pattern() {
        let (_d, c, pid) = db();
        for i in 0..180 {
            let early = i < 4;
            let reply = Reply {
                views: Some(if i == 0 { 90_000 } else { 60 + (i as i64 * 7) % 40 }),
                read_after_hours: 26.0,
                minutes_after_post: if early { 5 } else { 90 },
                hours_ago: 48 + i as i64,
                text: format!("A reply with number {i} and its own words"),
            };
            publish(&c, &pid, i, &reply);
        }
        run(&c, &pid, Mode::Light, vec![], None).unwrap();
        assert!(list(&c, &pid, &["proposed"]).unwrap().iter().all(|i| i.category != "scout_timing"));
    }

    #[test]
    fn says_that_view_counts_are_missing() {
        let (_d, c, pid) = db();
        unedited_replies(&c, &pid, 180, |i| (i < 2).then_some(100), 26.0);
        let note = run(&c, &pid, Mode::Light, vec![], None).unwrap().note;
        assert!(note.starts_with("2 of 180 replies have a view count from 24 hours or more after the reply. Learning needs 10."), "{note}");
        assert!(note.contains("The app reads 178 by itself."), "{note}");
        assert!(note.contains("You changed 0 of 180 drafts."), "{note}");

        health::set_blocked(&c, "logged_out").unwrap();
        c.execute("UPDATE reply_drafts SET published_post_id = NULL WHERE id IN ('r5', 'r6', 'r7')", []).unwrap();
        let missing = compute_signals(&c, &pid).unwrap().missing;
        assert!(missing[0].contains("3 have no link to X") && missing[0].contains("sign in"), "{missing:?}");
    }

    #[test]
    fn young_replies_are_named_as_the_reason() {
        let (_d, c, pid) = db();
        for i in 0..12 {
            let reply = Reply { views: Some(50), read_after_hours: 1.0, minutes_after_post: 10, hours_ago: 2, text: "A reply that is new".into() };
            publish(&c, &pid, i, &reply);
        }
        let missing = compute_signals(&c, &pid).unwrap().missing;
        assert!(missing[0].contains("0 of 12 replies") && missing[0].contains("12 are less than 24 hours old. The app reads 12 by itself."), "{missing:?}");
    }

    #[test]
    fn a_later_reading_without_views_does_not_hide_the_earlier_result() {
        let (_d, c, pid) = db();
        unedited_replies(&c, &pid, 3, |_| Some(100), 26.0);
        c.execute(
            "INSERT INTO analytics_snapshots (id, profile_id, scope, platform_post_id, draft_kind, draft_id, captured_at, age_hours)
             VALUES ('late', ?1, 'post', 'xr0', 'reply', 'r0', '2099-01-01T00:00:00Z', 72.0)",
            [&pid],
        )
        .unwrap();
        let (items, _) = crate::learning::outcomes::load(&c, &pid).unwrap();
        assert!(items.iter().all(|i| i.mature && i.impressions == Some(100)));
    }

    #[test]
    fn enough_data_without_a_pattern_and_open_suggestions_have_their_own_words() {
        let (_d, c, pid) = db();
        unedited_replies(&c, &pid, 12, |_| Some(100), 26.0);
        for i in 0..3 {
            c.execute("UPDATE reply_drafts SET initial_text = edited_text || ' ' || ?1 WHERE id = ?2", params![["alpha", "beta", "gamma"][i], format!("r{i}")]).unwrap();
        }
        assert_eq!(run(&c, &pid, Mode::Light, vec![], None).unwrap().note, "Only 12 published replies so far (minimum 30). No new pattern in the results of 12 replies and 3 changed drafts.");

        c.execute("UPDATE analytics_snapshots SET impressions = 900 WHERE id = 'r4'", []).unwrap();
        assert_eq!(run(&c, &pid, Mode::Light, vec![], None).unwrap().insights_created, 1);
        assert!(run(&c, &pid, Mode::Light, vec![], None).unwrap().note.contains("Nothing new. 1 suggestion waits for your decision."));
    }

    #[test]
    fn replies_that_the_app_does_not_open_again_are_named_as_the_reason() {
        let (_d, c, pid) = db();
        for i in 0..180 {
            let reply = Reply { views: None, read_after_hours: 26.0, minutes_after_post: 10, hours_ago: 15 * 24 + i, text: format!("Reply {i}") };
            publish(&c, &pid, i as usize, &reply);
        }
        let note = run(&c, &pid, Mode::Light, vec![], None).unwrap().note;
        assert!(note.contains("180 are more than 14 days old, so the app does not open them again. New replies give the missing results."), "{note}");
        assert!(!note.contains("by itself"), "{note}");

        let recent = |id: &str| c.execute("UPDATE reply_drafts SET published_at = ?1 WHERE id = ?2", params![format_unix(crate::analytics::schedule::now_unix_secs() - 9 * 24 * 3600), id]).unwrap();
        for id in ["r1", "r2", "r3"] {
            recent(id);
        }
        crate::analytics::pacing::retire(&c, &pid, "xr1", 0).unwrap();
        let missing = compute_signals(&c, &pid).unwrap().missing;
        assert!(missing[0].contains("177 are more than 14 days old") && missing[0].contains("X shows no view count for 1."), "{missing:?}");
        assert!(missing[0].contains("The app reads 2 by itself."), "{missing:?}");
    }

    #[test]
    fn complete_results_are_named_although_no_draft_was_changed() {
        let (_d, c, pid) = db();
        unedited_replies(&c, &pid, 180, |_| Some(100), 26.0);
        let note = run(&c, &pid, Mode::Light, vec![], None).unwrap().note;
        assert_eq!(note, "No new pattern in the results of 180 replies. You changed 0 of 180 drafts. Learning needs 3 changed drafts to learn from your edits.");
        let signals = compute_signals(&c, &pid).unwrap();
        assert_eq!(signals.examined.as_deref(), Some("No new pattern in the results of 180 replies."));
        assert_eq!(signals.missing.len(), 1);
    }

    fn proposed_changes(c: &Connection, pid: &str) -> Vec<(String, String)> {
        let now = crate::analytics::schedule::now_unix_secs();
        run_if_due(c, pid, now + (AUTO_INTERVAL_HOURS + 1) * 3600).unwrap().unwrap();
        let change = |i: store::Insight| match &i.patch.ops[0] {
            PatchOp::AddCriterion { text } | PatchOp::AddBanned { pattern: text } => Some((i.id, text.clone())),
            _ => None,
        };
        let mut changes: Vec<_> = list(c, pid, &["proposed"]).unwrap().into_iter().filter_map(change).collect();
        changes.sort_by(|a, b| a.1.cmp(&b.1));
        changes
    }

    fn texts(changes: &[(String, String)]) -> Vec<&str> {
        changes.iter().map(|(_, text)| text.as_str()).collect()
    }

    #[test]
    fn a_rejected_suggestion_does_not_come_back_in_other_words() {
        let (_d, c, pid) = db();
        unedited_replies(&c, &pid, 12, |i| Some([300, 100, 30][i % 3]), 26.0);
        c.execute("UPDATE observed_posts SET posted_at = NULL", []).unwrap();
        let topic = |id: &str, text: &str| c.execute("UPDATE observed_posts SET text = ?1 WHERE id = ?2", [text, id]).unwrap();
        let wrote = |id: &str, text: &str| c.execute("UPDATE reply_drafts SET initial_text = ?1, edited_text = ?1 WHERE id = ?2", [text, id]).unwrap();
        for id in ["r0", "r3", "r6"] {
            topic(id, "compilers and databases");
        }
        topic("r9", "compilers");
        for id in ["r2", "r5", "r8"] {
            wrote(id, "totally agree friend");
        }
        let first = proposed_changes(&c, &pid);
        assert_eq!(texts(&first), ["Favor posts about compilers, databases", "totally agree friend"]);
        for (id, _) in &first {
            store::reject(&c, &pid, id).unwrap();
        }

        for (i, id) in ["r12", "r13"].iter().enumerate() {
            publish(&c, &pid, 12 + i, &Reply { views: Some(300), read_after_hours: 26.0, minutes_after_post: 240, hours_ago: 40, text: "Another reply with its own words".into() });
            topic(id, "databases");
        }
        c.execute("UPDATE observed_posts SET posted_at = NULL", []).unwrap();
        wrote("r11", "totally agree here");
        assert_eq!(proposed_changes(&c, &pid), []);

        for id in ["r0", "r3", "r6"] {
            topic(id, "compilers and databases and kernels");
        }
        assert_eq!(texts(&proposed_changes(&c, &pid)), ["Favor posts about kernels"]);
    }
}
