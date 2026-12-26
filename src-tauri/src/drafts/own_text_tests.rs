use super::bundle::ActionKind;
use super::generate::Variant;
use super::repo::testutil::{db, evaluation, post};
use super::repo::{add_variants, bundle_of, create_for_evaluation, get_view, replace_unchanged_text, save_edit, set_status};
use rusqlite::Connection;

fn draft_with_two_variants() -> (Connection, String, Vec<String>) {
    let (conn, profile) = db();
    let e = evaluation(&conn, &post(&conn, &profile, "601", "ada_demo", "t"), 80.0);
    let d = create_for_evaluation(&conn, &profile, &e).unwrap();
    let variants = ["first idea", "second idea"].map(|text| Variant { text: text.into(), tone: "dry".into(), format: String::new() });
    let ids = add_variants(&conn, &d, &variants, "m").unwrap();
    (conn, d, ids)
}

#[test]
fn a_new_draft_likes_nothing_by_itself() {
    let (conn, d, _) = draft_with_two_variants();
    assert_eq!(bundle_of(&conn, &d).unwrap(), [ActionKind::Reply]);
}

#[test]
fn a_new_version_replaces_only_the_text_that_the_user_saw_when_he_asked_for_it() {
    let (conn, d, ids) = draft_with_two_variants();
    let text = || get_view(&conn, &d).unwrap().edited_text;
    replace_unchanged_text(&conn, &d, &ids[1], "first idea").unwrap();
    assert_eq!(text(), "second idea");
    save_edit(&conn, &d, "typed while the model worked").unwrap();
    replace_unchanged_text(&conn, &d, &ids[0], "second idea").unwrap();
    assert_eq!(text(), "typed while the model worked");
}

#[test]
fn a_new_version_does_not_change_a_reply_that_goes_out() {
    let (conn, d, ids) = draft_with_two_variants();
    set_status(&conn, &d, "publishing", None).unwrap();
    replace_unchanged_text(&conn, &d, &ids[1], "first idea").unwrap();
    assert_eq!(get_view(&conn, &d).unwrap().edited_text, "first idea");
}
