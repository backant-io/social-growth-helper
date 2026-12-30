use crate::desk::{not_built, place, seen, until, Desk};
use crate::send::{draft, finished, link, own_post};
use serde_json::{json, Value};
use social_growth_helper_lib::publish::commands::reconfirm_now;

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
    let state = d.x.state().await;
    assert_eq!(state["bad_workers"], 1, "the browser profile has the broken worker");
    assert!(state["bad_answers"].as_u64().is_some_and(|n| n <= 4), "the worker gave {} bad answers for 2 posts", state["bad_answers"]);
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
    assert_eq!((posts.len(), clicks.len()), (0, 0));
}

pub async fn no_confirmation(d: Desk) {
    d.log_in().await;
    let text = "Nobody told me that this is on X.";
    let (id, _) = draft(&d, "reply", text).await;
    d.x.fault("confirm", json!("none")).await;
    let publish = json!({ "draftId": id, "confirmedText": text, "confirmedMode": "reply" });
    d.call("publish_draft", publish.clone()).await;
    let shown = finished(&d, &id).await;
    assert_eq!((&shown["status"], &shown["published_url"]), (&json!("published"), &Value::Null), "{shown}");
    assert!(d.try_call("publish_draft", publish).await.is_err(), "the same reply must not go out again");
    d.x.sent_one_time(text).await;

    d.x.fault("confirm", json!("normal")).await;
    let view = until("the link of the reply", || async {
        reconfirm_now(d.handle()).await;
        Some(d.call("draft_get", json!({ "draftId": id })).await).filter(|v| v["published_url"].is_string())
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
    let url = seen(|| async {
        reconfirm_now(d.handle()).await;
        let drafts = d.call("creator_drafts", json!({ "ids": [shown["id"]] })).await;
        Some(drafts[0]["published_url"].clone()).filter(Value::is_string)
    })
    .await;
    if url.is_none() && d.x.state().await["opened"] == loads {
        not_built("the app does not look for a missing link again");
    }
    assert_eq!(url, Some(link(&post)));
    d.x.sent_one_time(text).await;
}

pub async fn copy_shows_each_click(d: Desk) {
    d.log_in().await;
    d.call("browser_launch_x", json!({})).await;
    let state = d.state();
    let page = state.browser.lock().await;
    page.navigate("https://x.com/compose/post").await.expect("the compose page");
    let text = "The test clicks two times.";
    until("the focus in the compose box", || async { page.eval_json("document.activeElement.isContentEditable").await.ok().filter(|v| *v == true) }).await;
    page.insert_text(text).await.expect("the text");
    let button = until("the Post button", || async { place(&*page, "tweetButton").await }).await;
    d.x.fault("hold", json!(true)).await;
    page.click_point(button.0, button.1).await.expect("the first click");
    page.click_point(button.0, button.1).await.expect("the second click");
    until("two clicks on the copy", || async { (d.x.clicks("send").await == 2).then_some(()) }).await;
    d.x.fault("hold", json!(false)).await;
    until("two posts on the copy", || async { (d.x.posts_and_clicks(text).await.0.len() == 2).then_some(()) }).await;
    assert_eq!(d.x.clicks("send").await, 2, "the copy must show a double click, or no test can find one");

    until("the end of the compose window", || async { page.eval_json("!document.querySelector('[role=dialog]')").await.ok().filter(|v| *v == true) }).await;
    let before = d.x.posts_and_clicks(text).await.1.len();
    page.click_point(button.0, button.1).await.expect("a late click on the page behind the window");
    until("the late click in the list of the copy", || async { (d.x.posts_and_clicks(text).await.1.len() > before).then_some(()) }).await;
}

pub async fn options_of_cargo_test(_: Desk) {
    let run = |args: &[&str]| {
        let program = std::env::current_exe().expect("this program");
        std::process::Command::new(program).env_remove(crate::runner::PART).arg("--list").args(args).output().expect("the list of the parts")
    };
    let list = |args: &[&str]| String::from_utf8(run(args).stdout).expect("text").lines().map(|l| l.trim_end_matches(": test").to_string()).collect::<Vec<_>>();
    let all: Vec<&str> = crate::parts::PARTS.iter().map(|p| p.name).collect();
    for args in [&["--skip", "publish::"][..], &["--test-threads", "1"], &["--test-threads=1", "--nocapture"], &["--format", "terse", "--color", "never"]] {
        assert_eq!(list(args), all, "{args:?} must not take a part away");
    }
    let without = |word: &str| all.iter().copied().filter(|n| !n.contains(word)).collect::<Vec<_>>();
    assert_eq!(list(&["--skip", "scout"]), without("scout"));
    assert_eq!(list(&["--skip=scout"]), without("scout"));
    assert_eq!(list(&["thread"]), ["thread_continues_after_a_failed_part", "thread"]);
    assert_eq!(list(&["thread", "--exact"]), ["thread"]);
    assert!(list(&["--ignored"]).is_empty(), "no end-to-end test has the ignore mark");
    for args in [&["--skpi", "scout"][..], &["--skip"], &["--test-threads", "many"]] {
        assert!(!run(args).status.success(), "{args:?} must stop the run, not run nothing and be green");
    }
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
