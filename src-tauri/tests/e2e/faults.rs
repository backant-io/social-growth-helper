use crate::desk::{not_built, seen, until, Desk};
use crate::send::{draft, finished, link, own_post};
use serde_json::{json, Value};
use social_growth_helper_lib::publish::commands::reconfirm_now;
use social_growth_helper_lib::selectors::submit_rect_js;

pub async fn bad_answers_of_x(d: Desk) {
    d.log_in().await;
    d.x.fault("invalid_response", json!(1)).await;
    let text = "The first page load failed and nobody saw it.";
    let shown = own_post(&d, text).await;
    assert_eq!(shown["status"], "published", "{shown}");
    d.x.sent_one_time(text).await;
    assert_eq!(d.x.state().await["bad_answers"], 1);
    let loads = d.x.opened("/home").await + d.x.opened("/compose/post").await;
    assert!(loads <= 5, "one bad answer caused {loads} page loads");
}

pub async fn bad_service_worker(d: Desk) {
    d.log_in().await;
    d.x.fault("bad_worker", json!(true)).await;
    for text in ["The worker of the page was broken.", "It was still broken for the next post."] {
        let shown = own_post(&d, text).await;
        assert_eq!(shown["status"], "published", "{shown}");
        d.x.sent_one_time(text).await;
    }
    let bad = d.x.state().await["bad_answers"].as_u64().unwrap_or(0);
    assert!((1..=4).contains(&bad), "the worker gave {bad} bad answers for 2 posts");
}

pub async fn slow_page(d: Desk) {
    d.log_in().await;
    d.x.fault("slow_ms", json!(4000)).await;
    let text = "A slow page is not a broken page.";
    let shown = own_post(&d, text).await;
    let post = d.x.sent_one_time(text).await;
    assert_eq!((&shown["status"], &shown["published_url"]), (&json!("published"), &link(&post)), "{shown}");
}

pub async fn changed_selectors(d: Desk) {
    d.log_in().await;
    d.x.fault("selectors", json!(true)).await;
    let text = "This post must stay on this computer.";
    let shown = own_post(&d, text).await;
    assert_eq!(shown["status"], "failed", "{shown}");
    assert!(shown["error_message"].as_str().is_some_and(|m| m.contains("compose box")), "{shown}");
    let (posts, clicks) = d.x.posts_and_clicks(text).await;
    assert_eq!((posts.len(), clicks), (0, 0));
}

pub async fn no_confirmation(d: Desk) {
    d.log_in().await;
    let text = "Nobody told me that this is on X.";
    let (id, _) = draft(&d, "reply", text).await;
    d.x.fault("confirm", json!("none")).await;
    let publish = json!({ "draftId": id, "confirmedText": text, "confirmedMode": "reply" });
    d.call("publish_draft", publish.clone()).await;
    assert_eq!(finished(&d, &id).await["status"], "unconfirmed");
    assert!(d.try_call("publish_draft", publish).await.is_err(), "an unknown result must not go out again");
    d.x.sent_one_time(text).await;

    d.x.fault("confirm", json!("normal")).await;
    let view = until("the reply on X", 60, || async {
        reconfirm_now(d.handle()).await;
        Some(d.call("draft_get", json!({ "draftId": id })).await).filter(|v| v["status"] == "published")
    })
    .await;
    let post = d.x.sent_one_time(text).await;
    assert_eq!(view["published_url"], link(&post), "{view}");
}

pub async fn link_comes_later(d: Desk) {
    d.log_in().await;
    d.x.fault("confirm", json!("toast")).await;
    let text = "X said yes and did not show a link.";
    let shown = own_post(&d, text).await;
    assert_eq!((&shown["status"], &shown["published_url"]), (&json!("published"), &Value::Null), "{shown}");
    let post = d.x.sent_one_time(text).await;

    d.x.fault("confirm", json!("normal")).await;
    let loads = d.x.state().await["opened"].clone();
    let url = seen(30, || async {
        reconfirm_now(d.handle()).await;
        let drafts = d.call("creator_drafts", json!({})).await;
        drafts.as_array()?.iter().find(|x| x["id"] == shown["id"]).map(|x| x["published_url"].clone()).filter(Value::is_string)
    })
    .await;
    if url.is_none() && d.x.state().await["opened"] == loads {
        not_built("the app does not look for a missing link again");
    }
    assert_eq!(url, Some(link(&post)));
    d.x.sent_one_time(text).await;
}

pub async fn two_clicks_are_two_posts(d: Desk) {
    d.log_in().await;
    d.call("browser_launch_x", json!({})).await;
    let state = d.state();
    let page = state.browser.lock().await;
    page.navigate("https://x.com/compose/post").await.expect("the compose page");
    let text = "The test clicks two times.";
    until("the focus in the compose box", 10, || async { page.eval_json("document.activeElement.isContentEditable").await.ok().filter(|v| *v == true) }).await;
    page.insert_text(text).await.expect("the text");
    let button = until("the Post button", 10, || async {
        let at = page.eval_json(&submit_rect_js()).await.ok()?;
        Some((at["x"].as_f64()?, at["y"].as_f64()?))
    })
    .await;
    page.click_point(button.0, button.1).await.expect("the first click");
    page.click_point(button.0, button.1).await.expect("the second click");
    until("two posts on the copy", 10, || async { (d.x.posts_and_clicks(text).await.0.len() == 2).then_some(()) }).await;
    assert_eq!(d.x.clicks("send").await, 2, "the copy must show a double click, or no test can find one");
}

pub async fn only_the_copy_answers(d: Desk) {
    d.log_in().await;
    d.call("browser_launch_x", json!({})).await;
    let state = d.state();
    let page = state.browser.lock().await;
    let fetch = |url: &str| format!("fetch('{url}', {{ mode: 'no-cors' }}).then(() => 'answer', () => 'blocked')");
    assert_eq!(page.eval_json(&fetch("https://x.com/home")).await.expect("a result"), json!("answer"));
    for url in ["https://example.com/", "https://api.twitter.com/", "https://93.184.215.14/"] {
        assert_eq!(page.eval_json(&fetch(url)).await.expect("a result"), json!("blocked"), "{url}");
    }
    let refused = page.navigate("https://example.com/").await.expect_err("no other host opens").to_string();
    assert!(refused.contains("ERR_NAME_NOT_RESOLVED"), "{refused}");
    drop(page);
    let outside = d.state().http.get("https://example.com/").send().await;
    assert!(outside.is_err(), "the app itself has no network");
    assert_eq!(d.x.state().await["me"]["handle"], Value::from("tester_one"));
}
