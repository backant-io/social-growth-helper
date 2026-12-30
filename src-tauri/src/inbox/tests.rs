use super::*;
use crate::browser::mock::MockDriver;
use crate::browser::{BrowserDriver, ChromeLaunchConfig};
use crate::drafts::repo as drepo;
use crate::drafts::repo::testutil::{acknowledge, db, post};
use crate::growth::first_hour;
use crate::publish::needs_answer;
use serde_json::json;
use std::sync::atomic::{AtomicU32, Ordering};

const NOW: i64 = 1_800_000_000;

fn mention(id: &str, handle: &str, text: &str, replying_to: Option<&str>, minutes_ago: i64) -> ScrapedPost {
    serde_json::from_value(json!({
        "id": id, "handle": handle, "author": "Sara", "text": text, "replying_to": replying_to,
        "time": format_unix(NOW - minutes_ago * 60), "avatar_url": "https://pbs.twimg.com/profile_images/1/a_bigger.jpg",
        "metrics_label": "2 replies, 5 likes"
    }))
    .unwrap()
}

fn replied(conn: &Connection, profile: &str, post_id: &str, handle: &str, text: &str, minutes_ago: i64) {
    let observed = post(conn, profile, post_id, handle, "their post");
    let d = drepo::create(conn, profile, &observed, None).unwrap();
    drepo::save_edit(conn, &d, text).unwrap();
    conn.execute("UPDATE reply_drafts SET status = 'published', published_at = ?2 WHERE id = ?1", [&d, &format_unix(NOW - minutes_ago * 60)]).unwrap();
}

#[test]
fn mentions_wait_until_they_are_answered_or_dismissed() {
    let (conn, profile) = db();
    replied(&conn, &profile, "50", "sara", "Our numbers say no.", 60);
    let page = [
        mention("101", "sara", "@me which numbers?", Some("Me"), 30),
        mention("102", "marc", "ask @me about this", None, 20),
        mention("103", "ME", "my own post", None, 10),
        mention("104", "old", "@me hello", Some("me"), 60 * 24 * 8),
    ];
    assert_eq!(store(&conn, &profile, Some("me"), &page, NOW).unwrap(), 2);
    assert_eq!(store(&conn, &profile, Some("me"), &page, NOW).unwrap(), 0, "seen one time");

    let items = list(&conn, &profile, NOW).unwrap();
    assert_eq!(items.iter().map(|i| i.handle.as_str()).collect::<Vec<_>>(), ["marc", "sara"], "newest first");
    assert!(items.iter().all(|i| i.status == InboxStatus::Waiting && i.draft_id.is_none()));
    assert_eq!(items[1].your_text.as_deref(), Some("Our numbers say no."), "the reply that she answers");
    assert_eq!((items[0].your_text.as_deref(), items[1].url.as_str()), (None, "https://x.com/sara/status/101"));

    let draft = first_hour::open_draft(&conn, &profile, &items[1].id).unwrap();
    assert_eq!(first_hour::open_draft(&conn, &profile, &items[1].id).unwrap(), draft, "one draft for one message");
    let context = drepo::post_context(&conn, &items[1].id).unwrap().unwrap();
    assert!(context.contains("Our numbers say no."), "the model sees what we said: {context}");
    crate::publish::repo::mark_published(&conn, &draft, Some("105"), None).unwrap();
    dismiss(&conn, &profile, &items[0].id).unwrap();

    let items = list(&conn, &profile, NOW).unwrap();
    assert_eq!(items.iter().map(|i| i.status).collect::<Vec<_>>(), [InboxStatus::Dismissed, InboxStatus::Replied]);
    assert_eq!(items[1].draft_id.as_deref(), Some(draft.as_str()));
    assert!(dismiss(&conn, &profile, "unknown").is_err());
}

#[test]
fn replies_under_own_posts_are_in_the_inbox_and_a_mention_of_the_same_post_is_not_a_second_item() {
    let (conn, profile) = db();
    let watched = first_hour::register(&conn, &profile, "900", "me", "My post about tests", &format_unix(NOW - 3_600), "creator").unwrap();
    let raw = serde_json::from_value(json!({ "id": "901", "handle": "sara", "text": "@me what about speed?", "name": "Sara", "time": format_unix(NOW - 60) })).unwrap();
    first_hour::store_replies(&conn, &profile, &watched, &[raw]).unwrap();
    assert_eq!(store(&conn, &profile, Some("me"), &[mention("901", "sara", "@me what about speed?", Some("me"), 1)], NOW).unwrap(), 0);

    let items = list(&conn, &profile, NOW).unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].your_text.as_deref(), Some("My post about tests"));
    dismiss(&conn, &profile, &items[0].id).unwrap();
    assert_eq!(list(&conn, &profile, NOW).unwrap()[0].status, InboxStatus::Dismissed);
    restore(&conn, &profile, &items[0].id).unwrap();
    assert_eq!(list(&conn, &profile, NOW).unwrap()[0].status, InboxStatus::Waiting);
}

#[test]
fn a_skipped_mention_comes_back_with_the_text_that_the_user_wrote() {
    let (conn, profile) = db();
    store(&conn, &profile, Some("me"), &[mention("101", "sara", "@me which numbers?", Some("me"), 5)], NOW).unwrap();
    let id = list(&conn, &profile, NOW).unwrap()[0].id.clone();
    let draft = first_hour::open_draft(&conn, &profile, &id).unwrap();
    drepo::save_edit(&conn, &draft, "My own long answer.").unwrap();
    dismiss(&conn, &profile, &id).unwrap();
    restore(&conn, &profile, &id).unwrap();
    let item = &list(&conn, &profile, NOW).unwrap()[0];
    assert_eq!((item.status, item.draft_id.as_deref()), (InboxStatus::Waiting, Some(draft.as_str())));
    assert_eq!(drepo::get_view(&conn, &draft).unwrap().edited_text, "My own long answer.");
    assert!(restore(&conn, &profile, "unknown").is_err());
}

#[test]
fn a_picture_is_in_the_inbox_with_or_without_words() {
    let (conn, profile) = db();
    let picture = json!([{ "kind": "image", "url": "https://pbs.twimg.com/media/chart.jpg", "alt": "A chart" }]);
    let with = |id: &str, text: &str, more: serde_json::Value| {
        let mut post = json!({ "id": id, "handle": "sara", "text": text, "time": format_unix(NOW - 60), "replying_to": "me" });
        post.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        serde_json::from_value::<ScrapedPost>(post).unwrap()
    };
    let page = [
        with("1", "@me what do you think of this chart?", json!({ "media": picture })),
        with("2", "", json!({ "image_urls": ["https://pbs.twimg.com/media/only.jpg"] })),
        with("3", " ", json!({ "has_media": true })),
        with("4", " ", json!({})),
    ];
    assert_eq!(store(&conn, &profile, Some("me"), &page, NOW).unwrap(), 3, "only the post with no content is not a message");
    let watched = first_hour::register(&conn, &profile, "900", "me", "My post", &format_unix(NOW - 3_600), "creator").unwrap();
    let raw = serde_json::from_value(json!({ "id": "5", "handle": "marc", "text": "", "time": format_unix(NOW - 30), "media": picture })).unwrap();
    assert_eq!(first_hour::store_replies(&conn, &profile, &watched, &[raw]).unwrap(), 1);

    let items = list(&conn, &profile, NOW).unwrap();
    let shown = |post: &str| items.iter().find(|i| i.url.ends_with(&format!("/{post}"))).unwrap().media.iter().map(|m| (m.kind.clone(), m.url.clone())).collect::<Vec<_>>();
    let image = |name: &str| vec![("image".to_string(), Some(format!("https://pbs.twimg.com/media/{name}.jpg")))];
    assert_eq!([shown("1"), shown("2"), shown("5")], [image("chart"), image("only"), image("chart")]);
    assert_eq!(shown("3"), [("video".to_string(), None)], "the page shows that there is something to see");
}

#[test]
fn a_picture_that_did_not_load_does_not_replace_the_stored_picture() {
    let (conn, profile) = db();
    let read = |more: serde_json::Value| {
        let mut post = json!({ "id": "1", "handle": "sara", "text": "@me this chart?", "has_media": true, "time": format_unix(NOW - 60) });
        post.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        store(&conn, &profile, Some("me"), &[serde_json::from_value(post).unwrap()], NOW).unwrap();
        list(&conn, &profile, NOW).unwrap()[0].media.iter().map(|m| (m.kind.clone(), m.url.clone())).collect::<Vec<_>>()
    };
    let not_loaded = vec![("video".to_string(), None)];
    let chart = vec![("image".to_string(), Some("https://pbs.twimg.com/media/chart.jpg".to_string()))];
    assert_eq!(read(json!({})), not_loaded);
    assert_eq!(read(json!({ "image_urls": ["https://pbs.twimg.com/media/chart.jpg"] })), chart);
    assert_eq!(read(json!({})), chart, "the user still sees the chart");
}

#[test]
fn skip_closes_a_failed_reply_so_that_nothing_asks_for_an_answer() {
    let (conn, profile) = db();
    store(&conn, &profile, Some("me"), &[mention("101", "sara", "@me which numbers?", Some("me"), 30)], NOW).unwrap();
    let id = list(&conn, &profile, NOW).unwrap().remove(0).id;
    let draft = first_hour::open_draft(&conn, &profile, &id).unwrap();
    let state = || (needs_answer::list(&conn, &profile).unwrap().len(), drepo::get_view(&conn, &draft).unwrap().status, list(&conn, &profile, NOW).unwrap()[0].status);
    drepo::set_status(&conn, &draft, "publishing", None).unwrap();
    assert!(dismiss(&conn, &profile, &id).unwrap_err().to_string().contains("goes out now"));
    assert_eq!(state(), (0, "publishing".to_string(), InboxStatus::Waiting), "it stays until the reply is out");
    drepo::set_status(&conn, &draft, "failed", Some("The X window is not open.")).unwrap();
    assert_eq!(state().0, 1);
    dismiss(&conn, &profile, &id).unwrap();
    assert_eq!(state(), (0, "discarded".to_string(), InboxStatus::Dismissed));
}

#[test]
fn a_post_that_is_not_in_the_inbox_keeps_its_reply() {
    let (conn, profile) = db();
    let observed = post(&conn, &profile, "102", "marc", "their post");
    let draft = drepo::create(&conn, &profile, &observed, None).unwrap();
    assert!(dismiss(&conn, &profile, &observed).is_err());
    assert_eq!(drepo::get_view(&conn, &draft).unwrap().status, "draft");
}

#[test]
fn undo_opens_only_the_reply_that_skip_closed() {
    let (conn, profile) = db();
    store(&conn, &profile, Some("me"), &[mention("101", "sara", "@me which numbers?", Some("me"), 30)], NOW).unwrap();
    let id = list(&conn, &profile, NOW).unwrap().remove(0).id;
    let draft = first_hour::open_draft(&conn, &profile, &id).unwrap();
    drepo::save_edit(&conn, &draft, "My own long answer.").unwrap();
    drepo::set_status(&conn, &draft, "failed", Some("The X window is not open.")).unwrap();
    let skip_and_undo = || {
        dismiss(&conn, &profile, &id).unwrap();
        restore(&conn, &profile, &id).unwrap();
        (list(&conn, &profile, NOW).unwrap().remove(0).draft_id, needs_answer::list(&conn, &profile).unwrap().into_iter().map(|item| item.text).collect::<Vec<_>>())
    };
    assert_eq!(skip_and_undo(), (Some(draft.clone()), vec!["My own long answer.".to_string()]), "the failed reply is failed again");
    drepo::discard(&conn, &draft, None).unwrap();
    assert_eq!(skip_and_undo(), (None, vec![]), "a reply that the user discarded stays away");
}

fn feed(posts: Vec<ScrapedPost>) -> AppResult<FeedRead> {
    Ok(FeedRead { state: "ok".into(), me: Some("me".into()), posts, empty: false })
}

#[tokio::test]
async fn a_page_that_opens_again_and_again_reads_x_one_time_a_minute() {
    let (conn, profile) = db();
    let db = Mutex::new(conn);
    let reads = AtomicU32::new(0);
    for second in 0..180 {
        let read = async {
            reads.fetch_add(1, Ordering::SeqCst);
            feed(vec![])
        };
        assert_eq!(check(&db, &profile, NOW + second, Reader::User, read).await.unwrap(), 0);
    }
    assert_eq!(reads.load(Ordering::SeqCst), 3);
}

const MINUTE: i64 = 60;
const DAY: i64 = 86_400;

fn units(db: &Mutex<Connection>) -> i64 {
    db.lock().unwrap().query_row("SELECT COALESCE(SUM(units), 0) FROM analytics_budget_log", [], |r| r.get(0)).unwrap()
}

fn longest_gap(reads: &[i64]) -> i64 {
    reads.windows(2).map(|pair| pair[1] - pair[0]).max().unwrap() / MINUTE
}

fn busiest_day(times: &[i64]) -> usize {
    times.iter().map(|start| times.iter().filter(|at| (*start..start + DAY).contains(*at)).count()).max().unwrap()
}

async fn background_reads(db: &Mutex<Connection>, profile: &str, minutes: std::ops::Range<i64>, x_answers: bool, mut other_work: impl FnMut(i64)) -> Vec<i64> {
    let mut reads = vec![];
    for now in minutes.map(|minute| NOW + minute * MINUTE) {
        other_work(now);
        if is_due(&db.lock().unwrap(), profile, now).unwrap() {
            let page = async { if x_answers { feed(vec![]) } else { Err(AppError::Other("X did not show your mentions.".into())) } };
            assert_eq!(check(db, profile, now, Reader::Background, page).await.is_ok(), x_answers);
            reads.push(now);
        }
    }
    reads
}

#[tokio::test]
async fn new_answers_are_read_day_and_night_while_other_work_takes_all_units_that_it_can_get() {
    use crate::analytics::pacing::{can_spend, can_spend_unreserved, record_units, UnitKind, DAILY_UNIT_CAP};
    let (conn, profile) = db();
    assert!(!is_due(&conn, &profile, NOW).unwrap(), "nothing opens X before the user accepts the rules");
    acknowledge(&conn);
    let db = Mutex::new(conn);
    let (mut others, mut next_other) = (vec![], NOW);
    let reads = background_reads(&db, &profile, 0..4 * 24 * 60, true, |now| {
        if now < next_other {
            return;
        }
        let conn = db.lock().unwrap();
        let is_account_total = others.len() % 3 == 0;
        let may_read = if is_account_total { can_spend(&conn, &profile, now, 1) } else { can_spend_unreserved(&conn, &profile, now, 1) }.unwrap();
        next_other = now + if may_read { 2 * MINUTE } else { 10 * MINUTE };
        if may_read {
            record_units(&conn, &profile, now, 1, UnitKind::Dom).unwrap();
            others.push(now);
        }
    })
    .await;
    assert!(longest_gap(&reads) <= 150, "new answers wait {} minutes", longest_gap(&reads));
    assert!(others.len() >= 4 * 20, "Analytics reads {} pages in 4 days", others.len());
    let all: Vec<i64> = [reads, others].concat();
    assert!(busiest_day(&all) as i64 <= DAILY_UNIT_CAP, "{} pages in one day", busiest_day(&all));
}

#[tokio::test]
async fn a_background_read_that_fails_comes_again_soon_and_never_in_a_series() {
    let (conn, profile) = db();
    acknowledge(&conn);
    let db = Mutex::new(conn);
    let failed = background_reads(&db, &profile, 0..3 * 24 * 60, false, |_| ()).await;
    assert_eq!((failed[1] - failed[0]) / MINUTE, 30, "a short problem does not hide new answers for hours");
    assert!(busiest_day(&failed) <= 14 && longest_gap(&failed) <= 150, "{} pages in one day, {} minutes", busiest_day(&failed), longest_gap(&failed));
    let good = background_reads(&db, &profile, 3 * 24 * 60..4 * 24 * 60, true, |_| ()).await;
    assert!(good[0] - failed[failed.len() - 1] <= 150 * MINUTE && longest_gap(&good) <= 150);
}

#[tokio::test]
async fn the_user_can_look_when_the_budget_of_the_day_is_used() {
    use crate::analytics::pacing::{record_units, UnitKind, DAILY_UNIT_CAP};
    let (conn, profile) = db();
    record_units(&conn, &profile, NOW, DAILY_UNIT_CAP, UnitKind::Dom).unwrap();
    let db = Mutex::new(conn);
    for (new, hours) in [0, 5, 6, 12, 15, 18, 21].into_iter().enumerate() {
        let now = NOW + hours * 3_600;
        let page = async { feed(vec![mention(&format!("20{new}"), "sara", "@me hello", Some("me"), 5)]) };
        assert_eq!(check(&db, &profile, now, Reader::User, page).await.unwrap(), 1, "a click after {hours} hours");
    }
}

#[tokio::test]
async fn clicks_in_the_inbox_do_not_take_the_reads_of_analytics_or_of_the_background() {
    use crate::analytics::pacing::can_spend;
    let (conn, profile) = db();
    acknowledge(&conn);
    let db = Mutex::new(conn);
    for hour in 0..48 {
        check(&db, &profile, NOW + hour * 1_800, Reader::User, async { feed(vec![]) }).await.unwrap();
    }
    assert_eq!(units(&db), 48, "each page counts");
    let later = NOW + 47 * 1_800 + 2 * 3_600;
    assert!(can_spend(&db.lock().unwrap(), &profile, later, 1).unwrap(), "Analytics can still read");
    assert!(is_due(&db.lock().unwrap(), &profile, later).unwrap(), "the background can still read");
}

#[tokio::test]
async fn failed_looks_of_the_user_hold_back_nobody_after_the_login() {
    let (conn, profile) = db();
    acknowledge(&conn);
    let db = Mutex::new(conn);
    for minute in 0..12 {
        let logged_out = async { Err(AppError::Validation(BrowserState::LoggedOut.message().into())) };
        let why = check(&db, &profile, NOW + minute * MINUTE, Reader::User, logged_out).await.unwrap_err().to_string();
        assert_eq!(why, BrowserState::LoggedOut.message(), "each look that did not read X says so");
    }
    assert!(is_due(&db.lock().unwrap(), &profile, NOW + 12 * MINUTE).unwrap());
    let page = async { feed(vec![mention("101", "sara", "@me hello", Some("me"), 5)]) };
    assert_eq!(check(&db, &profile, NOW + 12 * MINUTE, Reader::User, page).await.unwrap(), 1);
}

#[tokio::test]
async fn a_pause_or_a_scout_session_refuses_the_look_before_anything_starts() {
    let looks = AtomicU32::new(0);
    let look = || async {
        looks.fetch_add(1, Ordering::SeqCst);
        AppResult::Ok(0)
    };
    let p3 = Phase3::new(true);
    assert!(when_x_is_free(&p3, look).await.unwrap_err().to_string().contains("Everything is paused"));

    p3.kill.release();
    let post_that_goes_out = p3.wait_for_publish_turn().await;
    let (refused, ()) = tokio::join!(when_x_is_free(&p3, look), async { p3.kill.engage() });
    assert!(refused.unwrap_err().to_string().contains("Everything is paused"), "a pause also ends the wait for a post");
    drop(post_that_goes_out);

    p3.kill.release();
    let (_, done) = tokio::sync::watch::channel(false);
    *p3.scout.lock().unwrap() = Some(crate::phase3::RunningScout { session_id: "s".into(), stop: Default::default(), pause: Default::default(), done });
    assert!(when_x_is_free(&p3, look).await.unwrap_err().to_string().contains("Scout uses X now"));
    assert_eq!(looks.load(Ordering::SeqCst), 0);
    *p3.scout.lock().unwrap() = None;
    assert_eq!(when_x_is_free(&p3, look).await.unwrap(), 0);
}

#[tokio::test]
async fn each_page_that_a_post_stops_counts_and_the_look_does_not_start_without_end() {
    let (conn, profile) = db();
    let (db, p3, opened) = (Mutex::new(conn), Phase3::new(false), AtomicU32::new(0));
    let look = || {
        check(&db, &profile, NOW, Reader::User, async {
            if opened.fetch_add(1, Ordering::SeqCst) < 10 {
                std::future::pending::<()>().await;
            }
            feed(vec![])
        })
    };
    let posts = async {
        let mut stopped = 0;
        loop {
            tokio::task::yield_now().await;
            if opened.load(Ordering::SeqCst) > stopped {
                stopped += 1;
                let _turn = p3.wait_for_publish_turn().await;
            }
        }
    };
    let result = tokio::select! {
        result = when_x_is_free(&p3, look) => result,
        () = posts => unreachable!(),
    };
    let opened = opened.load(Ordering::SeqCst);
    assert_eq!((units(&db), opened), (i64::from(opened), 3));
    assert!(result.unwrap_err().to_string().contains("Your posts go out now"));
}

#[tokio::test]
async fn a_background_read_that_a_post_stops_counts_and_comes_again_later() {
    let (conn, profile) = db();
    acknowledge(&conn);
    let (db, p3) = (Mutex::new(conn), Phase3::new(false));
    let is_open = || units(&db) > 0;
    let read = async {
        let turn = p3.try_search_turn().unwrap();
        turn.until_a_click_waits(check(&db, &profile, NOW, Reader::Background, std::future::pending())).await
    };
    let post = async {
        while !is_open() {
            tokio::task::yield_now().await;
        }
        drop(p3.wait_for_publish_turn().await);
    };
    let (stopped, ()) = tokio::join!(read, post);
    assert!(stopped.is_none());
    assert_eq!(units(&db), 1);
    assert!(!is_due(&db.lock().unwrap(), &profile, NOW + 75).unwrap());
    assert!(is_due(&db.lock().unwrap(), &profile, NOW + 31 * MINUTE).unwrap());
}

#[tokio::test]
async fn a_post_that_goes_out_stops_the_read_and_the_read_starts_again_after_it() {
    let p3 = Phase3::new(false);
    let (starts, posted) = (AtomicU32::new(0), AtomicU32::new(0));
    let look = || async {
        if starts.fetch_add(1, Ordering::SeqCst) == 0 {
            std::future::pending::<()>().await;
        }
        AppResult::Ok(posted.load(Ordering::SeqCst))
    };
    let click = async {
        while starts.load(Ordering::SeqCst) == 0 {
            tokio::task::yield_now().await;
        }
        let _turn = p3.wait_for_publish_turn().await;
        posted.fetch_add(1, Ordering::SeqCst);
    };
    let (posts_before_the_result, ()) = tokio::join!(when_x_is_free(&p3, look), click);
    assert_eq!((posts_before_the_result.unwrap(), starts.load(Ordering::SeqCst)), (1, 2));
}

#[tokio::test]
async fn a_check_that_failed_does_not_look_like_an_empty_inbox() {
    let (conn, profile) = db();
    let db = Mutex::new(conn);
    let logged_out = || async { Err(AppError::Validation(BrowserState::LoggedOut.message().into())) };
    for second in 0..3 {
        let why = check(&db, &profile, NOW + second, Reader::User, logged_out()).await.unwrap_err().to_string();
        assert_eq!(why, BrowserState::LoggedOut.message(), "each check that did not read X says so");
    }
    let after_login = async { feed(vec![mention("101", "sara", "@me hello", Some("me"), 5)]) };
    assert_eq!(check(&db, &profile, NOW + 10, Reader::User, after_login).await.unwrap(), 1);
}

#[tokio::test]
async fn a_second_check_waits_for_the_first_one_and_does_not_hide_its_failure() {
    let (conn, profile) = db();
    let db = Mutex::new(conn);
    let slow_failure = async {
        tokio::task::yield_now().await;
        Err(AppError::Other("X did not show your mentions.".into()))
    };
    let (first, second) = tokio::join!(check(&db, &profile, NOW, Reader::User, slow_failure), check(&db, &profile, NOW, Reader::User, async { feed(vec![mention("101", "sara", "@me hello", Some("me"), 5)]) }));
    assert_eq!((first.is_err(), second.unwrap()), (true, 1));
}

async fn browser(page: impl Fn(u32) -> serde_json::Value + Send + Sync + 'static) -> (BrowserService, MockDriver) {
    let looks = AtomicU32::new(0);
    let mut m = MockDriver::new().with_eval_fn(move |js| {
        assert!(js.contains("posts.push"), "the Inbox only reads");
        let mut read = page(looks.fetch_add(1, Ordering::SeqCst));
        if read.get("url").is_none() {
            read["url"] = json!(MENTIONS_URL);
        }
        read
    });
    m.launch(ChromeLaunchConfig { binary_path: "x".into(), profile_dir: "/tmp/p".into(), start_url: MENTIONS_URL.into(), width: 1, height: 1, invisible: true }).await.unwrap();
    (BrowserService::new(Box::new(m.clone())), m)
}

#[tokio::test]
async fn reading_waits_for_the_page_scrolls_and_never_clicks() {
    let cards = |ids: &[&str]| ids.iter().map(|id| json!({ "id": id, "handle": "sara", "text": "hi @me" })).collect::<Vec<_>>();
    let (service, m) = browser(move |look| match look {
        0 | 1 => json!({ "state": "ok", "me": "me", "posts": [] }),
        2 => json!({ "state": "ok", "me": "me", "posts": cards(&["1", "2"]) }),
        _ => json!({ "state": "ok", "me": "me", "posts": cards(&["2", "3"]) }),
    })
    .await;
    let feed = read_mentions(&service, &KillSwitch::new(false), None, Duration::ZERO).await.unwrap();
    assert_eq!(feed.posts.iter().filter_map(|p| p.id.as_deref()).collect::<Vec<_>>(), ["1", "2", "3"]);
    assert_eq!(feed.me.as_deref(), Some("me"));
    let calls = m.calls();
    assert_eq!(calls.iter().filter(|c| c.starts_with("navigate")).count(), 1, "one page load: {calls:?}");
    assert!(!calls.iter().any(|c| c.starts_with("click") || c.starts_with("insert")), "{calls:?}");
}

#[tokio::test]
async fn a_logged_out_or_empty_page_is_told_apart() {
    let read = |page: serde_json::Value| async move {
        let (service, _) = browser(move |_| page.clone()).await;
        read_mentions(&service, &KillSwitch::new(false), None, Duration::ZERO).await
    };
    let logged_out = read(json!({ "state": "logged_out", "me": null, "posts": [] })).await.unwrap_err().to_string();
    assert_eq!(logged_out, BrowserState::LoggedOut.message());
    assert!(read(json!({ "state": "ok", "me": "me", "posts": [], "empty": true })).await.unwrap().posts.is_empty(), "no mentions is a good answer");
    let blank = read(json!({ "state": "ok", "me": null, "posts": [] })).await.unwrap_err().to_string();
    assert!(blank.contains("did not show your mentions"), "{blank}");
    let home = json!({ "state": "ok", "me": "me", "url": "https://x.com/home", "posts": [{ "id": "1", "handle": "a", "text": "a feed post" }] });
    assert!(read(home).await.is_err(), "a feed post is not a message to the user");
}

#[test]
fn an_upgrade_offers_unsent_messages_and_lost_viral_posts_again() {
    use crate::storage::{migrate, MIGRATIONS};
    let mut conn = Connection::open_in_memory().unwrap();
    let before = MIGRATIONS.iter().position(|m| m.name == "inbox_and_messages").unwrap();
    migrate(&mut conn, &MIGRATIONS[..before], None).unwrap();
    let profile = crate::storage::repo::ensure_default_profile(&conn, "/tmp/p").unwrap();
    for (id, status) in [("a", "confirmed"), ("b", "sent")] {
        conn.execute(
            "INSERT INTO auto_dm_drafts (id, profile_id, recipient_handle, edited_text, status, user_approved_at, created_at) VALUES (?1, ?2, 'sara', 'hi', ?3, 'now', 'now')",
            params![id, profile, status],
        )
        .unwrap();
    }
    for (id, error) in [("outage", "model call failed: service not available"), ("useless", "the model did not return a usable format after a retry: x")] {
        conn.execute(
            "INSERT INTO format_candidates (id, profile_id, platform_post_id, author_handle, text, metrics_json, source, virality_score, status, error_message, created_at)
             VALUES (?1, ?2, ?1, 'sara', 't', '{}', 'scout', 50, 'failed', ?3, 'now')",
            params![id, profile, error],
        )
        .unwrap();
    }
    migrate(&mut conn, MIGRATIONS, None).unwrap();

    let queue = crate::auto_dm::drafts::list_queue(&conn, &profile).unwrap();
    assert_eq!(queue.iter().map(|d| d.id.as_str()).collect::<Vec<_>>(), ["a"]);
    assert!(queue[0].error_message.as_deref().unwrap().starts_with("Not sent."));
    let waiting = crate::formats::repo::list_candidates(&conn, &profile, "pending", 10).unwrap();
    assert_eq!(waiting.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["outage"]);
}
