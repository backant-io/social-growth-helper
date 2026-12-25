use super::analyzers::{edit_report, load_edit_samples, EditReport, MIN_PHRASE_COUNT, MIN_SCORED};
use super::outcomes::{self, OutcomeItem, MATURE_AGE_HOURS};
use super::store;
use crate::analytics::health;
use crate::error::AppResult;
use rusqlite::Connection;

struct ReadState {
    needs_sign_in: bool,
    without_link: usize,
    now_unix: i64,
}

impl ReadState {
    fn load(conn: &Connection, profile_id: &str) -> AppResult<Self> {
        let without_link: i64 = conn.query_row(
            "SELECT COUNT(*) FROM reply_drafts WHERE profile_id = ?1 AND status = 'published'
             AND COALESCE(published_post_id, '') = '' AND COALESCE(published_url, '') = ''",
            [profile_id],
            |r| r.get(0),
        )?;
        Ok(Self {
            needs_sign_in: health::load_status(conn).blocked.is_some(),
            without_link: without_link.max(0) as usize,
            now_unix: crate::analytics::schedule::now_unix_secs(),
        })
    }
}

fn missing_results(items: &[OutcomeItem], reads: &ReadState) -> Option<String> {
    if items.is_empty() {
        return Some("There are no published replies yet. Learning starts when your first replies are on X.".into());
    }
    let ready = items.iter().filter(|i| i.mature).count();
    if ready >= MIN_SCORED {
        return None;
    }
    let is_young = |i: &&OutcomeItem| {
        let age = i.published_at.as_deref().and_then(outcomes::parse_ts).map(|at| (reads.now_unix - at) as f64 / 3600.0);
        age.is_some_and(|hours| hours < MATURE_AGE_HOURS)
    };
    let young = items.iter().filter(is_young).count();
    let mut text = format!("{ready} of {} replies have a view count from 24 hours or more after the reply. Learning needs {MIN_SCORED}.", items.len());
    if young > 0 {
        text.push_str(&format!(" {young} are less than 24 hours old."));
    }
    if reads.without_link > 0 {
        text.push_str(&format!(" {} have no link to X, so the app cannot read them.", reads.without_link));
    }
    text.push_str(if reads.needs_sign_in { " X asks you to sign in before the app can read more." } else { " The app reads the others by itself." });
    Some(text)
}

fn missing_edits(edits: &EditReport) -> Option<String> {
    (edits.edited_drafts < MIN_PHRASE_COUNT)
        .then(|| format!("You changed {} of {} drafts. Learning needs {MIN_PHRASE_COUNT} changed drafts to learn from your edits.", edits.edited_drafts, edits.drafts))
}

pub fn missing_data(conn: &Connection, profile_id: &str, items: &[OutcomeItem], edits: &EditReport) -> AppResult<Vec<String>> {
    let reads = ReadState::load(conn, profile_id)?;
    Ok(missing_results(items, &reads).into_iter().chain(missing_edits(edits)).collect())
}

pub fn why_nothing_new(conn: &Connection, profile_id: &str, items: &[OutcomeItem]) -> AppResult<String> {
    let open = store::proposed_count(conn, profile_id)?;
    if open > 0 {
        return Ok(format!("Nothing new. {open} {} for your decision.", if open == 1 { "suggestion waits" } else { "suggestions wait" }));
    }
    let edits = edit_report(&load_edit_samples(conn, profile_id, None)?);
    let missing = missing_data(conn, profile_id, items, &edits)?;
    if missing.is_empty() {
        let ready = items.iter().filter(|i| i.mature).count();
        return Ok(format!("No new pattern in the results of {ready} replies and {} changed drafts.", edits.edited_drafts));
    }
    Ok(missing.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::learning::patch::tests::db;
    use crate::learning::reflection::{compute_signals, run, Mode};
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
        assert!(note.contains("The app reads the others by itself."), "{note}");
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
        assert!(missing[0].contains("0 of 12 replies") && missing[0].contains("12 are less than 24 hours old."), "{missing:?}");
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
        let (items, _) = outcomes::load(&c, &pid).unwrap();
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
}
