use super::super::cdp::CleanCdpSession;
use serde_json::{json, Value};
use std::sync::Arc;

pub(super) fn is_worker_target(target_type: &str) -> bool {
    matches!(target_type, "service_worker" | "shared_worker" | "worker")
}

pub(super) async fn arm_headless_identity(session: &Arc<CleanCdpSession>, over: Value) {
    let mut events = session.subscribe_events();
    let listener_session = Arc::clone(session);
    let listener_over = over.clone();
    tokio::spawn(async move {
        loop {
            match events.recv().await {
                Ok(ev) if ev["method"] == "Target.attachedToTarget" => {
                    apply_override_and_resume(&listener_session, &listener_over, &ev).await;
                }
                Ok(_) => {}
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                Err(_) => break,
            }
        }
    });
    if let Err(e) = session
        .send(
            "Target.setAutoAttach",
            json!({ "autoAttach": true, "waitForDebuggerOnStart": true, "flatten": true }),
            None,
        )
        .await
    {
        log::warn!("could not auto-attach headless workers for user-agent override ({e})");
    }
    apply_override_to_existing_workers(session, &over).await;
}

async fn apply_override_and_resume(session: &CleanCdpSession, over: &Value, ev: &Value) {
    let sid = ev["params"]["sessionId"].as_str().unwrap_or("");
    if sid.is_empty() {
        return;
    }
    let target_type = ev["params"]["targetInfo"]["type"].as_str().unwrap_or("");
    if is_worker_target(target_type) || target_type == "page" || target_type == "iframe" {
        if let Err(e) = session
            .send("Emulation.setUserAgentOverride", over.clone(), Some(sid))
            .await
        {
            log::warn!("headless user-agent override on {target_type} failed ({e})");
        }
    }
    if ev["params"]["waitingForDebugger"]
        .as_bool()
        .unwrap_or(false)
    {
        if let Err(e) = session
            .send("Runtime.runIfWaitingForDebugger", json!({}), Some(sid))
            .await
        {
            log::warn!("resume after headless attach failed ({e})");
        }
    }
}

async fn apply_override_to_existing_workers(session: &CleanCdpSession, over: &Value) {
    let Ok(targets) = session.send("Target.getTargets", json!({}), None).await else {
        return;
    };
    let Some(infos) = targets["targetInfos"].as_array() else {
        return;
    };
    for info in infos {
        let target_type = info["type"].as_str().unwrap_or("");
        if !is_worker_target(target_type) {
            continue;
        }
        let Some(target_id) = info["targetId"].as_str() else {
            continue;
        };
        let Ok(attached) = session
            .send(
                "Target.attachToTarget",
                json!({ "targetId": target_id, "flatten": true }),
                None,
            )
            .await
        else {
            continue;
        };
        let Some(sid) = attached["sessionId"].as_str() else {
            continue;
        };
        if let Err(e) = session
            .send("Emulation.setUserAgentOverride", over.clone(), Some(sid))
            .await
        {
            log::warn!("headless user-agent override on existing {target_type} failed ({e})");
        }
        if let Err(e) = session
            .send("Runtime.runIfWaitingForDebugger", json!({}), Some(sid))
            .await
        {
            log::warn!("resume existing {target_type} failed ({e})");
        }
    }
}

pub(super) fn headless_user_agent_override(ua: &str) -> Option<Value> {
    if !ua.contains("HeadlessChrome/") {
        return None;
    }
    let clean = ua.replace("HeadlessChrome/", "Chrome/");
    let full = clean
        .split("Chrome/")
        .nth(1)
        .and_then(|r| r.split_whitespace().next())
        .unwrap_or("")
        .to_string();
    let major = full.split('.').next().unwrap_or("").to_string();
    let (platform, platform_version, architecture) = if cfg!(target_os = "macos") {
        (
            "macOS",
            "15.0.0",
            if cfg!(target_arch = "aarch64") {
                "arm"
            } else {
                "x86"
            },
        )
    } else if cfg!(target_os = "windows") {
        ("Windows", "10.0.0", "x86")
    } else {
        ("Linux", "", "x86")
    };
    Some(json!({
        "userAgent": clean,
        "userAgentMetadata": {
            "brands": [
                { "brand": "Chromium", "version": major },
                { "brand": "Google Chrome", "version": major },
                { "brand": "Not_A Brand", "version": "24" },
            ],
            "fullVersion": full,
            "platform": platform,
            "platformVersion": platform_version,
            "architecture": architecture,
            "model": "",
            "mobile": false,
        },
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::browser::cdp::test_server;

    #[test]
    fn worker_targets_need_the_clean_user_agent() {
        assert!(is_worker_target("service_worker"));
        assert!(is_worker_target("shared_worker"));
        assert!(is_worker_target("worker"));
        assert!(!is_worker_target("page"));
    }

    #[test]
    fn headless_user_agent_is_replaced_in_header_and_client_hints() {
        let ua = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) HeadlessChrome/159.0.8154.59 Safari/537.36";
        let over = headless_user_agent_override(ua).unwrap();
        let clean = over["userAgent"].as_str().unwrap();
        assert!(!clean.contains("Headless") && clean.contains("Chrome/159.0.8154.59"));
        assert_eq!(over["userAgentMetadata"]["fullVersion"], "159.0.8154.59");
        let brands = over["userAgentMetadata"]["brands"].as_array().unwrap();
        assert!(brands
            .iter()
            .all(|b| !b["brand"].as_str().unwrap().contains("Headless")));
        assert!(brands
            .iter()
            .any(|b| b["brand"] == "Google Chrome" && b["version"] == "159"));
        assert!(headless_user_agent_override(clean).is_none());
    }

    #[tokio::test]
    async fn arm_headless_identity_overrides_existing_workers() {
        let fake = test_server::spawn(|req| match req["method"].as_str().unwrap() {
            "Target.getTargets" => json!({ "result": { "targetInfos": [
                { "targetId": "SW1", "type": "service_worker", "url": "https://x.com/sw.js" },
                { "targetId": "P1", "type": "page", "url": "https://x.com/home" }
            ] } }),
            "Target.attachToTarget" => json!({ "result": { "sessionId": "S_SW" } }),
            _ => json!({ "result": {} }),
        })
        .await;
        let session = Arc::new(CleanCdpSession::connect(&fake.url).await.unwrap());
        let over =
            headless_user_agent_override("Mozilla/5.0 HeadlessChrome/159.0.8154.59 Safari/537.36")
                .unwrap();
        arm_headless_identity(&session, over.clone()).await;
        let sent = fake.received.lock().unwrap().clone();
        let methods: Vec<_> = sent
            .iter()
            .map(|r| r["method"].as_str().unwrap().to_string())
            .collect();
        assert!(
            methods.contains(&"Target.setAutoAttach".to_string()),
            "{methods:?}"
        );
        let ua = sent
            .iter()
            .find(|r| r["method"] == "Emulation.setUserAgentOverride" && r["sessionId"] == "S_SW");
        assert!(
            ua.is_some(),
            "existing service worker must get the clean user agent: {sent:?}"
        );
        assert_eq!(ua.unwrap()["params"], over);
        assert!(
            !sent
                .iter()
                .any(|r| r["method"] == "Target.attachToTarget" && r["params"]["targetId"] == "P1"),
            "page targets are overridden on attach, not by the worker sweep: {sent:?}"
        );
    }
}
