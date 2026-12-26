use super::repo::{dismiss, queue};
use crate::drafts::repo::testutil::{db, evaluation, post};
use crate::drafts::repo::{create_for_evaluation, set_status};
use crate::publish::needs_answer;
use crate::publish::repo::record_event;
use rusqlite::Connection;

fn status_of(conn: &Connection, draft: &str) -> String {
    conn.query_row("SELECT status FROM reply_drafts WHERE id = ?1", [draft], |r| r.get(0)).unwrap()
}

fn shown(conn: &Connection, profile: &str) -> Vec<(String, bool)> {
    let now = crate::scout::model::parse_rfc3339_unix(&crate::util::now_rfc3339()).unwrap();
    queue(conn, profile, 0.0, now, 10).unwrap().into_iter().map(|item| (item.evaluation_id, item.reposted)).collect()
}

#[test]
fn skip_closes_a_failed_reply_so_that_nothing_asks_for_an_answer() {
    let (conn, profile) = db();
    let e = evaluation(&conn, &post(&conn, &profile, "501", "ada_demo", "t"), 90.0);
    let d = create_for_evaluation(&conn, &profile, &e).unwrap();
    set_status(&conn, &d, "failed", Some("The X window is not open.")).unwrap();
    assert_eq!(needs_answer::list(&conn, &profile).unwrap().len(), 1);
    dismiss(&conn, &e, "other").unwrap();
    assert!(needs_answer::list(&conn, &profile).unwrap().is_empty());
}

#[test]
fn skip_is_refused_while_the_reply_goes_out() {
    let (conn, profile) = db();
    let e = evaluation(&conn, &post(&conn, &profile, "502", "ada_demo", "t"), 90.0);
    let d = create_for_evaluation(&conn, &profile, &e).unwrap();
    for status in ["queued_for_publish", "publishing"] {
        set_status(&conn, &d, status, None).unwrap();
        assert!(dismiss(&conn, &e, "other").unwrap_err().to_string().contains("goes out now"));
        assert_eq!((shown(&conn, &profile).len(), status_of(&conn, &d).as_str()), (1, status), "the post stays until the reply is out");
    }
}

#[test]
fn the_queue_says_which_posts_the_user_reposted() {
    let (conn, profile) = db();
    let e = evaluation(&conn, &post(&conn, &profile, "503", "ada_demo", "t"), 90.0);
    let repost = |action: &str, ok: bool| record_event(&conn, &profile, "503", action, "action_click", ok).unwrap();
    assert_eq!(shown(&conn, &profile), [(e.clone(), false)]);
    repost("repost", false);
    assert_eq!(shown(&conn, &profile), [(e.clone(), false)], "a failed repost is not on X");
    repost("repost", true);
    assert_eq!(shown(&conn, &profile), [(e.clone(), true)]);
    repost("unrepost", true);
    assert_eq!(shown(&conn, &profile), [(e, false)]);
}
