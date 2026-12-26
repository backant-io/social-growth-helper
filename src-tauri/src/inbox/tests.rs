use super::*;
use crate::browser::mock::MockDriver;
use crate::browser::{BrowserDriver, ChromeLaunchConfig};
use crate::drafts::repo as drepo;
use crate::drafts::repo::testutil::{db, post};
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
        assert_eq!(check(&db, &profile, NOW + second, read).await.unwrap(), 0);
    }
    assert_eq!(reads.load(Ordering::SeqCst), 3);
}

#[tokio::test]
async fn a_check_that_failed_does_not_look_like_an_empty_inbox() {
    let (conn, profile) = db();
    let db = Mutex::new(conn);
    let logged_out = || async { Err(AppError::Validation(BrowserState::LoggedOut.message().into())) };
    for second in 0..3 {
        let why = check(&db, &profile, NOW + second, logged_out()).await.unwrap_err().to_string();
        assert_eq!(why, BrowserState::LoggedOut.message(), "each check that did not read X says so");
    }
    let after_login = async { feed(vec![mention("101", "sara", "@me hello", Some("me"), 5)]) };
    assert_eq!(check(&db, &profile, NOW + 10, after_login).await.unwrap(), 1);
}

#[tokio::test]
async fn a_second_check_waits_for_the_first_one_and_does_not_hide_its_failure() {
    let (conn, profile) = db();
    let db = Mutex::new(conn);
    let slow_failure = async {
        tokio::task::yield_now().await;
        Err(AppError::Other("X did not show your mentions.".into()))
    };
    let (first, second) = tokio::join!(check(&db, &profile, NOW, slow_failure), check(&db, &profile, NOW, async { feed(vec![mention("101", "sara", "@me hello", Some("me"), 5)]) }));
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
