use crate::desk::{not_built, until, Desk};
use serde_json::{json, Value};
use social_growth_helper_lib::analytics::worker::{run_tick, TickEnv, TickOutcome};
use social_growth_helper_lib::phase3::TauriSink;
use social_growth_helper_lib::util::now_epoch_secs;

pub async fn scout(d: &Desk, feed: &str, keywords: &[&str]) -> Vec<Value> {
    d.call("scout_start", json!({ "params": { "feed_source": feed, "max_duration_sec": 300, "max_posts": 5, "stop_after_queued": 1, "threshold": 72, "keywords": keywords } })).await;
    until("the end of the Scout session", || async { (d.call("scout_status", json!({})).await["running"] == false).then_some(()) }).await;
    let queue = d.call("scout_queue", json!({})).await.as_array().expect("a queue").clone();
    agrees_with_x(d, &queue).await;
    queue
}

async fn agrees_with_x(d: &Desk, queue: &[Value]) {
    let state = d.x.state().await;
    let posts = state["posts"].as_array().expect("the posts of the copy");
    assert!(!queue.is_empty(), "Scout found nothing: {}", d.call("activity_list", json!({ "limit": 20 })).await);
    for item in queue {
        let truth = posts.iter().find(|p| p["id"] == item["post"]["platform_post_id"]).expect("the post is on the copy");
        assert_eq!(item["metrics"], truth["metrics"], "numbers of {}", truth["text"]);
        assert_eq!((&item["post"]["text"], &item["post"]["handle"]), (&truth["text"], &truth["handle"]));
        assert_eq!(truth["promoted"], false, "an ad is not a reply opportunity");
    }
}

pub async fn scout_search(d: Desk) {
    d.log_in().await;
    let queue = scout(&d, "keywords", &["SQLite"]).await;
    assert!(queue.iter().all(|item| item["post"]["text"].as_str().is_some_and(|t| t.contains("SQLite"))), "{queue:?}");
}

pub async fn scout_following_in_german(d: Desk) {
    d.x.set(json!({ "lang": "de" })).await;
    d.log_in().await;
    let queue = scout(&d, "following", &[]).await;
    let followed = d.x.state().await["following"].clone();
    let others: Vec<&Value> = queue.iter().map(|item| &item["post"]["handle"]).filter(|h| !followed.as_array().is_some_and(|all| all.contains(h))).collect();
    assert!(others.is_empty(), "not followed: {others:?}");
}

async fn own_post(d: &Desk) -> Value {
    let state = d.x.state().await;
    let mut posts = state["posts"].as_array().expect("the posts of the copy").iter();
    posts.find(|p| p["handle"] == state["me"]["handle"]).expect("a post of the user").clone()
}

pub async fn replies_under_own_post(d: Desk) {
    d.x.set(json!({ "lang": "de" })).await;
    d.log_in().await;
    let own = own_post(&d).await;
    d.x.set(json!({ "posts": [{ "handle": "eva_data", "text": "What do you do on a bad day?", "reply_to": own["id"] }] })).await;
    let url = format!("https://x.com/{}/status/{}", own["handle"].as_str().expect("a handle"), own["id"].as_str().expect("an id"));
    d.call("growth_first_hour_watch_link", json!({ "url": url })).await;
    let list = d.call("growth_first_hour_check", json!({})).await;
    let replies = list[0]["replies"].as_array().expect("the replies").clone();
    let reply = replies.iter().find(|r| r["text"] == "What do you do on a bad day?").unwrap_or_else(|| panic!("the reply is missing: {list}"));
    let draft = d.call("growth_first_hour_open_draft", json!({ "observedId": reply["observed_id"] })).await;
    let text = "I write one line and go on the next day.";
    d.call("draft_save_edit", json!({ "draftId": draft["id"], "text": text })).await;
    d.call("publish_draft", json!({ "draftId": draft["id"], "confirmedText": text, "confirmedMode": "reply" })).await;
    let view = crate::send::finished(&d, draft["id"].as_str().expect("an id")).await;
    assert_eq!(view["status"], "published", "{view}");
    assert_eq!(d.x.sent_one_time(text).await["reply_to"], reply["platform_post_id"]);
}

pub async fn mentions(d: Desk) {
    d.log_in().await;
    let new = d.call_if_built("inbox_check", json!({})).await;
    let items = d.call("inbox_list", json!({})).await;
    let of = |handle: &str| items.as_array().expect("a list").iter().find(|i| i["handle"] == handle).unwrap_or_else(|| panic!("no message of {handle}: {items}")).clone();
    let (mention, reply) = (of("finn_design"), of("eva_data"));
    assert_eq!((new.as_u64(), &mention["status"], &reply["status"]), (Some(2), &json!("waiting"), &json!("waiting")), "{items}");
    assert!(mention["text"].as_str().is_some_and(|t| t.contains("which post to answer first")), "{mention}");
    d.call("inbox_dismiss", json!({ "id": mention["id"] })).await;
    let after = d.call("inbox_list", json!({})).await;
    assert!(after.as_array().expect("a list").iter().all(|i| i["id"] != mention["id"] || i["status"] == "dismissed"), "{after}");
}

pub async fn analytics(d: Desk) {
    d.log_in().await;
    let text = "Numbers that I can follow beat numbers that I like.";
    let id = d.call("creator_create_blank", json!({ "formatId": null, "text": text })).await["id"].clone();
    let shown = d.call("creator_publish", json!({ "id": id, "expectedText": text, "expectedMedia": [] })).await;
    assert_eq!(shown["status"], "published", "{shown}");
    let post = d.x.sent_one_time(text).await;

    let state_of_x = d.x.state().await;
    let stranger = state_of_x["posts"].as_array().expect("the posts of the copy").iter().find(|p| p["handle"] == "dev_dario").expect("a post of a stranger").clone();
    d.x.set(json!({ "posts": [{ "handle": state_of_x["me"]["handle"], "text": "I use a small script for that.", "reply_to": stranger["id"], "metrics": { "replies": 0, "reposts": 0, "likes": 1, "bookmarks": 0, "views": 25 } }] })).await;
    let (state, sink) = (d.state(), TauriSink(d.handle().clone()));
    let env = TickEnv { db: &state.db, profile_id: &state.profile_id, fetcher: &*state.publish_browser, healer: None, sink: &sink };
    let mut done = vec![];
    for hours in [0, 2] {
        for minute in 0..8 {
            let outcome = run_tick(&env, now_epoch_secs() + hours * 3600 + minute * 60).await;
            done.push(outcome.clone());
            if outcome == TickOutcome::Idle {
                break;
            }
        }
    }
    assert!(done.contains(&TickOutcome::Synced) && !done.contains(&TickOutcome::Failed), "{done:?}");
    let db = state.db.lock().unwrap();
    let periods: Vec<(i64, Option<i64>)> = {
        let mut rows = db.prepare("SELECT DISTINCT period_days, impressions FROM analytics_period_snapshots ORDER BY period_days").expect("a query");
        let rows = rows.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).expect("rows");
        rows.collect::<Result<_, _>>().expect("periods")
    };
    assert_eq!(periods, [(7, Some(18_400)), (30, Some(61_200))]);
    let numbers = "SELECT MAX(impressions), MAX(profile_visits), MAX(link_clicks) FROM analytics_snapshots WHERE scope = 'post' AND platform_post_id = ?1";
    let numbers: [Option<i64>; 3] = db.query_row(numbers, [post["id"].as_str()], |r| Ok([r.get(0)?, r.get(1)?, r.get(2)?])).expect("numbers of the new post");
    let followers = "SELECT DISTINCT followers_total FROM analytics_snapshots WHERE scope = 'account' AND followers_total IS NOT NULL";
    let followers: Vec<i64> = {
        let mut rows = db.prepare(followers).expect("a query");
        let rows = rows.query_map([], |r| r.get(0)).expect("rows");
        rows.collect::<Result<_, _>>().expect("follower counts")
    };
    assert_eq!(numbers[0], Some(1), "impressions of the new post: {done:?}");
    if followers == [state_of_x["me"]["verified_followers"].as_i64().expect("a number")] {
        not_built("the follower count has only the verified followers, and the app does not read grid_metrics");
    }
    assert_eq!((numbers, followers), ([Some(1), Some(9), Some(4)], vec![1204]));
    let stored = |id: &Value| -> i64 { db.query_row("SELECT COUNT(*) FROM analytics_snapshots WHERE platform_post_id = ?1", [id.as_str()], |r| r.get(0)).expect("a count") };
    let own_reply: i64 = db.query_row("SELECT COUNT(*) FROM analytics_snapshots WHERE json_extract(raw_json, '$.text') = 'I use a small script for that.'", [], |r| r.get(0)).expect("a count");
    assert_eq!((own_reply, stored(&stranger["id"])), (1, 0), "the page of the replies also shows the post of the stranger");
}
