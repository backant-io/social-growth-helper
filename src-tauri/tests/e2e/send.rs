use crate::desk::{not_built, until, Desk};
use crate::read::scout;
use serde_json::{json, Value};
use std::time::Duration;

pub async fn draft(d: &Desk, mode: &str, text: &str) -> (String, Value) {
    let queue = scout(d, "for_you", &[]).await;
    let view = d.call("draft_open", json!({ "evaluationId": queue[0]["evaluation_id"] })).await;
    let id = view["id"].as_str().expect("the id of the draft").to_string();
    d.call("draft_set_mode", json!({ "draftId": id, "mode": mode })).await;
    d.call("draft_save_edit", json!({ "draftId": id, "text": text })).await;
    (id, view["post"]["platform_post_id"].clone())
}

pub async fn finished(d: &Desk, id: &str) -> Value {
    until("the result of the draft", || async {
        let view = d.call("draft_get", json!({ "draftId": id })).await;
        (!["draft", "queued_for_publish", "publishing"].iter().any(|s| view["status"] == *s)).then_some(view)
    })
    .await
}

pub fn link(post: &Value) -> Value {
    json!(format!("https://x.com/{}/status/{}", post["handle"].as_str().expect("a handle"), post["id"].as_str().expect("an id")))
}

fn shows_posted(shown: &Value, post: &Value) {
    assert_eq!((&shown["status"], &shown["published_url"]), (&json!("published"), &link(post)), "{shown}");
}

pub async fn own_post(d: &Desk, text: &str) -> Value {
    let id = d.call("creator_create_blank", json!({ "formatId": null, "text": text })).await["id"].clone();
    d.call("creator_publish", json!({ "id": id, "expectedText": text, "expectedMedia": [] })).await
}

pub async fn reply_from_scout(d: Desk) {
    d.log_in().await;
    let text = &format!("We removed the queue and kept one table: example.com/{}", "one-table-".repeat(30));
    let (id, target) = draft(&d, "reply", text).await;
    d.call("publish_draft", json!({ "draftId": id, "confirmedText": text, "confirmedMode": "reply" })).await;
    let view = finished(&d, &id).await;
    let post = d.x.sent_one_time(text).await;
    assert_eq!(post["reply_to"], target);
    assert_eq!(d.x.clicks("like").await, 0, "the app likes a post only when the user asks for it");
    shows_posted(&view, &post);
}

pub async fn quote_in_german(d: Desk) {
    d.x.set(json!({ "lang": "de" })).await;
    d.log_in().await;
    let text = "This is the part that most teams skip.";
    let (id, target) = draft(&d, "quote", text).await;
    d.call("publish_draft", json!({ "draftId": id, "confirmedText": text, "confirmedMode": "quote" })).await;
    let view = finished(&d, &id).await;
    assert_eq!(view["status"], "published", "{view}");
    let post = d.x.sent_one_time(text).await;
    assert_eq!((&post["quote"], &post["reply_to"]), (&target, &Value::Null));
    shows_posted(&view, &post);
}

pub async fn post_with_media(d: Desk) {
    d.log_in().await;
    let text = &format!("I log every reply that I write. Here is week one: https://example.com/{}", "week-one-".repeat(30));
    let picture = d.home.join("week-one.png");
    std::fs::write(&picture, include_bytes!("../../icons/32x32.png")).expect("a picture");
    let id = d.call("creator_create_blank", json!({ "formatId": null, "text": text })).await["id"].clone();
    d.call("creator_set_media", json!({ "id": id, "paths": [picture] })).await;
    let refused = d.try_call("creator_publish", json!({ "id": id, "expectedText": text, "expectedMedia": [] })).await;
    assert!(refused.as_ref().is_err_and(|why| why.contains("media")), "the user did not confirm the picture: {refused:?}");
    assert!(d.x.posts_and_clicks(text).await.0.is_empty(), "nothing goes out without the picture in the confirmation");
    let shown = d.call("creator_publish", json!({ "id": id, "expectedText": text, "expectedMedia": [picture] })).await;
    assert_eq!(shown["status"], "published", "{shown}");
    let post = d.x.sent_one_time(text).await;
    assert_eq!(post["media"].as_array().map(Vec::len), Some(1));
    assert_eq!(d.x.state().await["uploads"], json!([{ "name": "week-one.png", "bytes": include_bytes!("../../icons/32x32.png").len() }]));
    shows_posted(&shown, &post);
}

const PARTS: [&str; 3] = ["Three things I learned in 30 days.", "First: answer people, not posts.", "Second: write down what worked."];

async fn thread_drafts(d: &Desk) -> Value {
    let mut settings = d.call("creator_get_settings", json!({})).await;
    settings["thread_delay_sec"] = json!(1);
    d.call("creator_save_settings", json!({ "settings": settings })).await;
    let mut ids = vec![];
    for text in PARTS {
        ids.push(d.call("creator_create_blank", json!({ "formatId": null, "text": text })).await["id"].clone());
    }
    json!({ "ids": ids, "expectedTexts": PARTS, "expectedMedia": PARTS.map(|_| [""; 0]) })
}

async fn is_one_thread(d: &Desk) -> Vec<Value> {
    let mut thread: Vec<Value> = vec![];
    for (i, text) in PARTS.iter().enumerate() {
        let (posts, clicks) = d.x.posts_and_clicks(text).await;
        assert_eq!(posts.len(), 1, "part {} is on X {} times", i + 1, posts.len());
        let again: Vec<&Value> = clicks.iter().skip(1).filter(|c| c["page"] == clicks[0]["page"]).collect();
        assert!(again.is_empty(), "the app clicked again on the page after it sent part {}: {again:?}", i + 1);
        assert_eq!(posts[0]["reply_to"], thread.last().map_or(Value::Null, |above| above["id"].clone()), "part {} answers the part before it", i + 1);
        thread.push(posts[0].clone());
    }
    thread
}

pub async fn thread(d: Desk) {
    d.log_in().await;
    let drafts = thread_drafts(&d).await;
    let shown = d.call_if_built("creator_publish_thread", drafts).await;
    for (i, post) in is_one_thread(&d).await.iter().enumerate() {
        shows_posted(&shown[i], post);
    }
    assert!(d.x.clicks("send").await <= PARTS.len(), "more clicks than parts");
}

pub async fn thread_continues_after_a_failed_part(d: Desk) {
    d.log_in().await;
    let drafts = thread_drafts(&d).await;
    d.x.fault("refuse", json!("First:")).await;
    let shown = d.call_if_built("creator_publish_thread", drafts.clone()).await;
    let first = d.x.posts_and_clicks(PARTS[0]).await.0;
    shows_posted(&shown[0], first.first().expect("part 1 stays on X"));
    assert!(shown[1]["status"] != "published" && shown[2]["status"] != "published", "{shown}");
    assert!(d.x.posts_and_clicks(PARTS[2]).await.0.is_empty(), "part 3 waits for part 2");

    d.x.fault("refuse", json!("")).await;
    if shown[1]["status"] == "unconfirmed" {
        d.call("publish_is_not_on_x", json!({ "draftId": drafts["ids"][1] })).await;
    }
    d.call("creator_publish_thread", drafts).await;
    is_one_thread(&d).await;
}

pub async fn direct_message(d: Desk) {
    d.log_in().await;
    let text = "Here is the checklist that you asked for.";
    d.call("auto_dm_save_settings", json!({ "settings": { "enabled": true, "daily_cap": 5 } })).await;
    let draft = d.call("auto_dm_suggest", json!({ "input": { "recipient_handle": "cleo_ships", "trigger_kind": "prior_ask", "trigger_note": "asked for the checklist", "text": text } })).await;
    let shown = d.call("auto_dm_send", json!({ "id": draft["id"], "expectedText": text })).await;
    let state = d.x.state().await;
    if shown["status"] == "confirmed" && state["dms"] == json!([]) && d.x.opened("/messages").await == 0 {
        not_built("auto_dm_send does not send the message to X");
    }
    let messages: Vec<(&Value, &Value)> = state["dms"].as_array().expect("a list").iter().map(|m| (&m["with"], &m["text"])).collect();
    assert_eq!(messages, [(&json!("cleo_ships"), &json!(text))], "{shown}");
    assert_eq!((&shown["status"], d.x.clicks_since("dm").await.len()), (&json!("sent"), 1), "{shown}");
    let again = d.try_call("auto_dm_send", json!({ "id": draft["id"], "expectedText": text })).await;
    assert_eq!((again.is_err(), d.x.clicks_since("dm").await.len()), (true, 1), "a second click sends nothing");
}

pub async fn buttons(d: Desk) {
    d.log_in().await;
    let post = scout(&d, "for_you", &[]).await[0]["post"].clone();
    let press = |action: &'static str, undo: bool| {
        let id = post["observed_id"].clone();
        let d = &d;
        async move { d.call("engage_action", json!({ "observedPostId": id, "action": action, "undo": undo })).await }
    };
    for (action, control, undo) in [("like", "like", "unlike"), ("bookmark", "bookmark", "removeBookmark"), ("repost", "retweetConfirm", "unretweetConfirm")] {
        for (undone, what) in [(false, control), (true, undo)] {
            let result = press(action, undone).await;
            assert_eq!((&result["ok"], d.x.clicks_since(what).await.len()), (&json!(true), 1), "{action} undo={undone}: {result}");
            let state = d.x.state().await;
            let mine = state["posts"].as_array().expect("posts").iter().find(|p| p["id"] == post["platform_post_id"]).expect("the post")["mine"][action].clone();
            assert_eq!(mine, json!(!undone), "{action} on X");
        }
    }
}

pub async fn live_action_check(d: Desk) {
    d.log_in().await;
    let before = d.x.state().await;
    let post = before["posts"].as_array().expect("posts").iter().find(|p| p["handle"] == "dev_dario").expect("a post").clone();
    let report = d.call("checklist_run", json!({ "postUrl": link(&post) })).await;
    let results: Vec<(&Value, &Value)> = report["items"].as_array().expect("results").iter().map(|i| (&i["action"], &i["status"])).collect();
    let expected = [("like", "pass"), ("bookmark", "pass"), ("repost", "pass"), ("follow", "skipped"), ("reply", "manual"), ("quote", "manual")];
    assert_eq!(results, expected.map(|(action, status)| (json!(action), json!(status))).iter().map(|(a, s)| (a, s)).collect::<Vec<_>>(), "{report}");
    let after = d.x.state().await;
    let clicks = |what: &str| after["clicks"].as_array().expect("clicks").iter().filter(|c| c["what"] == what).count();
    assert_eq!(["like", "unlike", "bookmark", "removeBookmark", "retweetConfirm", "unretweetConfirm", "follow", "send"].map(clicks), [1, 1, 1, 1, 1, 1, 0, 0]);
    let metrics = |state: &Value| state["posts"].as_array().expect("posts").iter().find(|p| p["id"] == post["id"]).expect("the post")["metrics"].clone();
    assert_eq!((metrics(&after), &after["sent"]), (metrics(&before), &json!([])), "the check leaves nothing on X");
}

pub async fn follow(d: Desk) {
    d.x.set(json!({ "following": [] })).await;
    d.log_in().await;
    let handle = scout(&d, "for_you", &[]).await[0]["post"]["handle"].clone();
    let off = d.call("growth_profile_follow", json!({ "handle": handle, "undo": false })).await;
    assert_eq!((&off["ok"], d.x.clicks("follow").await), (&json!(false), 0), "follow is off until the user turns it on: {off}");
    let mut settings = d.call("growth_get_settings", json!({})).await;
    settings["follow_enabled"] = json!(true);
    d.call("growth_save_settings", json!({ "settings": settings })).await;
    for (undo, click, followed) in [(false, "follow", json!([handle])), (true, "unfollow", json!([]))] {
        let result = d.call("growth_profile_follow", json!({ "handle": handle, "undo": undo })).await;
        assert_eq!((&result["ok"], d.x.clicks_since(click).await.len()), (&json!(true), 1), "{click}: {result}");
        assert_eq!(d.x.state().await["following"], followed, "{click} on X");
    }
    let again = d.call("growth_profile_follow", json!({ "handle": handle, "undo": false })).await;
    assert_eq!((&again["ok"], d.x.clicks("follow").await), (&json!(false), 1), "the next follow waits: {again}");
}

pub async fn discard_while_replies_wait(d: Desk) {
    d.log_in().await;
    let queue = scout(&d, "for_you", &[]).await;
    let texts = ["Nobody may read this reply.", "This one stays here also."];
    let mut replies = vec![];
    for (item, text) in queue.iter().zip(texts) {
        let id = d.call("draft_open", json!({ "evaluationId": item["evaluation_id"] })).await["id"].clone();
        d.call("draft_save_edit", json!({ "draftId": id, "text": text })).await;
        replies.push(json!({ "draftId": id, "confirmedText": text, "confirmedMode": "reply" }));
    }
    let own = "This post goes out before the replies.";
    let own_id = d.call("creator_create_blank", json!({ "formatId": null, "text": own })).await["id"].clone();
    d.x.fault("hold", json!(true)).await;

    let send = d.call("creator_publish", json!({ "id": own_id, "expectedText": own, "expectedMedia": [] }));
    let wait = async {
        until("the click on Post", || async { (d.x.clicks("send").await == 1).then_some(()) }).await;
        let mut waiting = std::pin::pin!(futures_util::future::join_all(replies.iter().map(|reply| d.try_call("publish_draft", reply.clone()))));
        assert!(tokio::time::timeout(Duration::from_secs(1), &mut waiting).await.is_err(), "the replies wait for the post");
        d.call("draft_discard", json!({ "draftId": replies[0]["draftId"], "reason": null })).await;
        d.call("scout_dismiss", json!({ "evaluationId": queue[1]["evaluation_id"], "reason": "off_topic" })).await;
        assert!(d.try_call("creator_discard", json!({ "id": own_id })).await.is_err(), "the post is on its way, so nothing can say that it is discarded");
        d.x.fault("hold", json!(false)).await;
        waiting.await
    };
    let (shown, refused) = tokio::join!(send, wait);

    shows_posted(&shown, &d.x.sent_one_time(own).await);
    for (text, result) in texts.iter().zip(refused) {
        assert!(result.as_ref().is_err_and(|why| why.contains("discarded")), "{text}: {result:?}");
        assert!(d.x.posts_and_clicks(text).await.0.is_empty(), "a discarded reply is on X: {text}");
    }
    assert_eq!(d.x.state().await["sent"].as_array().map(Vec::len), Some(1));
}
