//! Live checks against real Chrome and the real macOS Keychain. Ignored by default:
//! `cargo test --test live_chrome -- --ignored --nocapture --test-threads=1`

use social_growth_helper_lib::browser::chrome_driver::ChromeCdpDriver;
use social_growth_helper_lib::browser::discovery;
use social_growth_helper_lib::browser::{AnalyticsPageRequest, BrowserDriver, ChromeLaunchConfig};

#[tokio::test]
#[ignore = "opens a real Chrome window"]
async fn chrome_launches_clean_runs_script_and_closes_gracefully() {
    let install = discovery::discover_system(None).expect("Chrome installed");
    let profile = tempfile::tempdir().unwrap();
    let profile_dir = profile.path().join("x-test");
    let cfg = ChromeLaunchConfig {
        binary_path: install.path,
        profile_dir: profile_dir.clone(),
        start_url: "about:blank".into(),
        width: 480,
        height: 640,
        invisible: false,
    };
    let mut driver = ChromeCdpDriver::new();
    driver.launch(cfg).await.expect("launch");
    assert!(driver.is_running());

    let v = driver.eval_json("({ webdriver: navigator.webdriver === true, sum: 1 + 2 })").await.unwrap();
    assert_eq!(v["sum"], 3);
    assert_eq!(v["webdriver"], false, "navigator.webdriver must not be set (no --enable-automation)");

    let png = driver.screenshot_png().await.unwrap();
    assert_eq!(&png[1..4], b"PNG");

    let log = driver.protocol_log();
    assert!(!log.iter().any(|m| m == "Runtime.enable"), "Runtime.enable must never be sent: {log:?}");

    driver.close_gracefully().await.expect("graceful close");
    assert!(!driver.is_running());
    let leftover = std::process::Command::new("pgrep")
        .args(["-f", profile_dir.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(leftover.stdout.is_empty(), "no Chrome process may remain for the profile");
}

#[tokio::test]
#[ignore = "starts a real headless Chrome with an empty profile"]
async fn the_reply_field_of_a_post_is_not_taken_for_the_quote_window() {
    use social_growth_helper_lib::selectors::{composer_text_js, submit_rect_js};
    let on_the_internal_disk = "/tmp";
    let dir = tempfile::tempdir_in(on_the_internal_disk).unwrap();
    let cfg = ChromeLaunchConfig { binary_path: chrome_without_keychain(dir.path()), profile_dir: dir.path().join("x-test"), start_url: "about:blank".into(), width: 1280, height: 900, invisible: true };
    let mut driver = ChromeCdpDriver::new();
    driver.launch(cfg).await.expect("launch");
    let show = |inside: &str| format!("document.body.innerHTML = `{inside}`; true");
    let composer = |text: &str, button: &str| format!("<div data-testid=tweetTextarea_0 contenteditable>{text}</div><button data-testid={button} style='width:80px;height:30px'>Post</button>");

    let reply_field = composer("my words", "tweetButtonInline");
    driver.eval_json(&show(&reply_field)).await.unwrap();
    assert_eq!(driver.eval_json(&composer_text_js()).await.unwrap(), serde_json::Value::Null);
    assert_eq!(driver.eval_json(&submit_rect_js()).await.unwrap(), serde_json::Value::Null);

    let window = format!("{reply_field}<div role=dialog>{}</div>", composer("my quote", "tweetButton"));
    driver.eval_json(&show(&window)).await.unwrap();
    assert_eq!(driver.eval_json(&composer_text_js()).await.unwrap(), "my quote");
    assert!(driver.eval_json(&submit_rect_js()).await.unwrap()["y"].as_f64().unwrap() > 40.0, "the button of the window, not of the reply field");
    driver.close_gracefully().await.unwrap();
}

#[tokio::test]
#[ignore = "starts a real headless Chrome with an empty profile"]
async fn the_reply_field_gives_the_text_that_goes_out() {
    use social_growth_helper_lib::publish::shown::reply_field_js;
    let on_the_internal_disk = "/tmp";
    let dir = tempfile::tempdir_in(on_the_internal_disk).unwrap();
    let cfg = ChromeLaunchConfig { binary_path: chrome_without_keychain(dir.path()), profile_dir: dir.path().join("x-test"), start_url: "about:blank".into(), width: 1280, height: 900, invisible: true };
    let mut driver = ChromeCdpDriver::new();
    driver.launch(cfg).await.expect("launch");
    let field = |n: usize, inside: &str| format!("<div data-testid=tweetTextarea_{n}RichTextInputContainer><div data-testid=tweetTextarea_{n} contenteditable=true role=textbox style='white-space:pre-wrap'>{inside}</div></div>");
    let rocket = "<span><img alt='\u{1F680}' src='data:,'></span>";
    let in_window = |inside: &str| format!("<div role=dialog>{inside}</div>");
    for (page, expected) in [
        (field(0, "<div><span>hello there</span></div>"), Some("hello there")),
        (field(0, &format!("<div><span>one</span></div><div><span>two</span></div><div><span>Shipping </span>{rocket}<span> today</span></div><div>end</div>")), Some("one two Shipping \u{1F680} today end")),
        (field(0, "<div>first</div>") + &field(1, "<div>a second part</div>"), Some("first a second part")),
        (field(0, "<div>left on the page</div>") + &in_window(&field(0, "<div>in the window</div>")), Some("in the window")),
        (field(0, "<div><br></div>"), Some("")),
        ("<article><div data-testid=tweetText>hello there</div></article>".to_string(), None),
        (format!("<div style='display:none'>{}</div>", field(0, "<div>hello there</div>")), None),
    ] {
        driver.eval_json(&format!("document.body.innerHTML = `{page}`; true")).await.unwrap();
        let shown = driver.eval_json(&reply_field_js()).await.unwrap();
        let words = shown.as_str().map(|text| text.split_whitespace().collect::<Vec<_>>().join(" "));
        assert_eq!(words.as_deref(), expected, "{page}");
    }
    driver.close_gracefully().await.unwrap();
}

const INSTALL_WORKER: &str = "navigator.serviceWorker.register('/sw.js').then(r => new Promise(done => {
  const worker = r.installing || r.waiting || r.active;
  const look = () => worker.state === 'activated' && done(true);
  worker.addEventListener('statechange', look);
  look();
}))";

async fn local_site_with_a_bad_service_worker() -> String {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = format!("http://localhost:{}", listener.local_addr().unwrap().port());
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            tokio::spawn(async move {
                let mut request = vec![0u8; 8192];
                let n = socket.read(&mut request).await.unwrap_or(0);
                let path = String::from_utf8_lossy(&request[..n]).split_whitespace().nth(1).unwrap_or("/").to_string();
                let (kind, body) = match path.as_str() {
                    "/sw.js" => (
                        "text/javascript",
                        "self.addEventListener('install',()=>self.skipWaiting());self.addEventListener('activate',e=>e.waitUntil(clients.claim()));\
                         self.addEventListener('fetch',e=>{if(e.request.mode==='navigate')e.respondWith(Response.error())});"
                            .to_string(),
                    ),
                    "/me" => ("text/html", own_profile_like_x()),
                    "/data.json" => ("application/json", "{\"views\":42}".to_string()),
                    _ => ("text/html", format!("<title>{path}</title><script>fetch('/data.json')</script>")),
                };
                let head = format!("HTTP/1.1 200 OK\r\ncontent-type: {kind}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", body.len());
                let _ = socket.write_all(format!("{head}{body}").as_bytes()).await;
            });
        }
    });
    origin
}

const POSTS_AS_X_SHOWS_THEM: [(&str, &str); 4] = [
    ("Shipping today \u{1F680}", "<span>Shipping today </span><img alt='\u{1F680}' src='data:,'>"),
    (
        "I \u{2764}\u{FE0F} this, all of these words need more than one line \u{1F468}\u{200D}\u{1F4BB}\n\nRead https://www.example.com/blog/a-very-long-title.",
        "<span>I </span><img alt='\u{2764}' src='data:,'><span> this, all of these words need more than one line </span><img alt='\u{1F468}\u{200D}\u{1F4BB}' src='data:,'><span>\n\nRead </span>\
         <a href='/link'><span style='font-size:0'>https://www.</span>example.com/blog/a-very-lon<span style='font-size:0'>g-title</span><span>\u{2026}</span></a><span>.</span>",
    ),
    ("#Rust is good \u{1F980}", "<a href='/hashtag'>#Rust</a><img alt='Rust picture' src='data:,'><span> is good </span><img alt='\u{1F980}' src='data:,'>"),
    ("No picture here\nat all", "<span>No picture here<br>at all</span>"),
];

fn own_profile_like_x() -> String {
    let card = |(n, (_, shown)): (usize, &(&str, &str))| {
        format!(
            "<article data-testid='tweet'><a href='/me/status/{}'><time datetime='2023-11-14T22:13:21.000Z'>1m</time></a>\
             <div data-testid='tweetText' lang='en' dir='auto' style='white-space:pre-wrap;width:150px'>{shown}</div></article>",
            700 + n
        )
    };
    format!("<meta charset=utf-8><title>/me</title><a data-testid='AppTabBar_Profile_Link' href='/me'>Profile</a>{}", POSTS_AS_X_SHOWS_THEM.iter().enumerate().map(card).collect::<String>())
}

#[tokio::test]
#[ignore = "starts a real headless Chrome with an empty profile"]
async fn posts_with_emoji_and_long_links_are_found_on_the_page() {
    use social_growth_helper_lib::control::KillSwitch;
    use social_growth_helper_lib::drafts::attempts::{Attempt, Submission, TextKind};
    use social_growth_helper_lib::publish::{actions::Timing, evidence::Lookout};
    let on_the_internal_disk = "/tmp";
    let dir = tempfile::tempdir_in(on_the_internal_disk).unwrap();
    let origin = local_site_with_a_bad_service_worker().await;
    let cfg = ChromeLaunchConfig { binary_path: chrome_without_keychain(dir.path()), profile_dir: dir.path().join("x-test"), start_url: "about:blank".into(), width: 1280, height: 900, invisible: true };
    let mut driver = ChromeCdpDriver::new();
    driver.launch(cfg).await.expect("launch");
    let sent = |(n, (text, _)): (usize, &(&str, &str))| Attempt {
        id: n.to_string(),
        submission: Submission { draft_id: n.to_string(), kind: TextKind::Post, target_handle: String::new(), target_post_id: String::new(), text: text.to_string() },
        account: Some("me".into()),
        text_known: true,
        clicked_at: 1_700_000_000,
        url: None,
    };
    let attempts: Vec<Attempt> = POSTS_AS_X_SHOWS_THEM.iter().enumerate().map(sent).collect();
    let kill = KillSwitch::new(false);
    let found = Lookout { d: &driver, kill: &kill, t: Timing::LIVE }.links_on(&format!("{origin}/me"), &attempts, vec![]).await;
    driver.close_gracefully().await.unwrap();
    let mut links: Vec<_> = found.into_iter().map(|(attempt, url)| (attempt.id, url)).collect();
    links.sort();
    let expected: Vec<_> = (0..4).map(|n| (n.to_string(), format!("https://x.com/me/status/{}", 700 + n))).collect();
    assert_eq!(links, expected);
}

fn chrome_without_keychain(dir: &std::path::Path) -> std::path::PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let install = discovery::discover_system(None).expect("Chrome installed");
    let script = dir.join("chrome.sh");
    std::fs::write(&script, format!("#!/bin/sh\nexec '{}' --use-mock-keychain \"$@\"\n", install.path.display())).unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    script
}

#[tokio::test]
#[ignore = "starts a real headless Chrome with an empty profile"]
async fn a_closed_page_does_not_stop_the_background_browser() {
    use social_growth_helper_lib::browser::{cdp::CleanCdpSession, http::get_json, launcher::read_record};
    let on_the_internal_disk = "/tmp";
    let dir = tempfile::tempdir_in(on_the_internal_disk).unwrap();
    let origin = local_site_with_a_bad_service_worker().await;
    let profile_dir = dir.path().join("x-test");
    let cfg = ChromeLaunchConfig { binary_path: chrome_without_keychain(dir.path()), profile_dir: profile_dir.clone(), start_url: "about:blank".into(), width: 1280, height: 900, invisible: true };
    let mut driver = ChromeCdpDriver::new();
    driver.launch(cfg).await.expect("launch");
    driver.navigate(&format!("{origin}/seed")).await.unwrap();
    driver.eval_json(INSTALL_WORKER).await.unwrap();

    let port = read_record(&profile_dir).unwrap().port;
    let version = get_json(port, "/json/version", std::time::Duration::from_secs(2)).await.unwrap();
    let other = CleanCdpSession::connect(version["webSocketDebuggerUrl"].as_str().unwrap()).await.unwrap();
    let pages = other.send("Target.getTargets", serde_json::json!({}), None).await.unwrap()["targetInfos"].as_array().unwrap().clone();
    other.send("Target.createTarget", serde_json::json!({ "url": "about:blank" }), None).await.unwrap();
    for page in pages.iter().filter(|t| t["type"] == "page") {
        other.send("Target.closeTarget", serde_json::json!({ "targetId": page["targetId"] }), None).await.unwrap();
    }

    let opens = |d: &ChromeCdpDriver| d.protocol_log().iter().filter(|m| *m == "Page.navigate").count();
    let before = opens(&driver);
    driver.navigate(&format!("{origin}/home")).await.unwrap();
    assert_eq!(driver.eval_json("document.title").await.unwrap(), "/home");
    assert_eq!(opens(&driver) - before, 1, "one new session, and the bad worker does not answer in it");
    driver.close_gracefully().await.unwrap();
}

#[tokio::test]
#[ignore = "starts a real headless Chrome with an empty profile"]
async fn a_bad_service_worker_does_not_stop_the_background_browser() {
    let on_the_internal_disk = "/tmp";
    let dir = tempfile::tempdir_in(on_the_internal_disk).unwrap();
    let origin = local_site_with_a_bad_service_worker().await;
    let cfg = ChromeLaunchConfig {
        binary_path: chrome_without_keychain(dir.path()),
        profile_dir: dir.path().join("x-test"),
        start_url: "about:blank".into(),
        width: 1280,
        height: 900,
        invisible: true,
    };
    let mut driver = ChromeCdpDriver::new();
    driver.launch(cfg.clone()).await.expect("launch");
    driver.navigate(&format!("{origin}/seed")).await.unwrap();
    assert_eq!(driver.eval_json(INSTALL_WORKER).await.unwrap(), true);

    let opens = |d: &ChromeCdpDriver| d.protocol_log().iter().filter(|m| *m == "Page.navigate").count();
    let before = opens(&driver);
    driver.navigate(&format!("{origin}/home")).await.unwrap();
    assert_eq!(driver.eval_json("document.title").await.unwrap(), "/home");
    assert_eq!(opens(&driver) - before, 1, "the background browser opens the page at the first try");

    let capture = driver
        .capture_analytics_page(AnalyticsPageRequest {
            url: format!("{origin}/analytics"),
            network_url_filters: vec!["data.json".into()],
            dom_script: "document.title".into(),
            settle_ms: 700,
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(capture.dom_result, "/analytics");
    assert_eq!(capture.network_responses.iter().map(|r| r.body.as_str()).collect::<Vec<_>>(), ["{\"views\":42}"]);
    driver.close_gracefully().await.unwrap();
}

#[test]
#[ignore = "writes under the real app data directory"]
fn real_app_data_secrets_round_trip() {
    use social_growth_helper_lib::secrets::SecretsService;
    use social_growth_helper_lib::state::AppPaths;
    let paths = AppPaths::resolve();
    let svc = SecretsService::system(&paths.data_dir);
    let st = svc.status();
    assert!(st.available, "app-data secrets unavailable: {:?}", st.issue);
    assert_eq!(st.backend, "local app data");
    let key = format!("live-test-{}", std::process::id());
    svc.store(&key, "s3cret").unwrap();
    assert_eq!(svc.load(&key).unwrap().as_deref(), Some("s3cret"));
    svc.remove(&key).unwrap();
    assert_eq!(svc.load(&key).unwrap(), None);
}
