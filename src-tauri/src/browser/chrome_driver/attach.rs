use super::headless::{arm_headless_identity, headless_user_agent_override};
use super::ChromeCdpDriver;
use super::Live;
use super::TARGET_WAIT;
use crate::browser::cdp::CleanCdpSession;
use crate::browser::launcher::{self, StaleRecord};
use crate::browser::{BrowserError, ChromeLaunchConfig};
use serde_json::{json, Value};
use std::sync::Arc;
use std::sync::Mutex as StdMutex;
use std::time::Duration;

impl ChromeCdpDriver {
    pub(super) async fn find_page_target(
        session: &CleanCdpSession,
        start_url: &str,
    ) -> Result<String, BrowserError> {
        let host = start_url
            .split("//")
            .nth(1)
            .and_then(|r| r.split('/').next())
            .unwrap_or("");
        let deadline = tokio::time::Instant::now() + TARGET_WAIT;
        let mut created = false;
        loop {
            let r = session.send("Target.getTargets", json!({}), None).await?;
            let pages: Vec<&Value> = r["targetInfos"]
                .as_array()
                .map(|a| a.iter().filter(|t| t["type"] == "page").collect())
                .unwrap_or_default();
            let pick = pages
                .iter()
                .find(|t| {
                    !host.is_empty() && t["url"].as_str().map(|u| u.contains(host)).unwrap_or(false)
                })
                .or_else(|| pages.first());
            if let Some(t) = pick {
                if let Some(id) = t["targetId"].as_str() {
                    return Ok(id.to_string());
                }
            }
            if pages.is_empty() && !created {
                created = true;
                match session
                    .send("Target.createTarget", json!({ "url": start_url }), None)
                    .await
                {
                    Ok(created_target) => {
                        if let Some(id) = created_target["targetId"].as_str() {
                            log::info!("Chrome had no page targets; created {id} at {start_url}");
                            return Ok(id.to_string());
                        }
                    }
                    Err(e) => log::warn!("Target.createTarget after empty target list failed: {e}"),
                }
            }
            if tokio::time::Instant::now() >= deadline {
                return Err(BrowserError::NoPageTarget);
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    }

    pub(super) async fn connect_live(
        cfg: &ChromeLaunchConfig,
        port: u16,
    ) -> Result<Live, BrowserError> {
        let version =
            crate::browser::http::get_json(port, "/json/version", Duration::from_secs(2)).await?;
        let ws = version["webSocketDebuggerUrl"].as_str().ok_or_else(|| {
            BrowserError::Other("Chrome debugging endpoint had no webSocketDebuggerUrl".into())
        })?;
        let session = Arc::new(CleanCdpSession::connect(ws).await?);
        let target_id = Self::find_page_target(&session, &cfg.start_url).await?;
        let attached = session
            .send(
                "Target.attachToTarget",
                json!({ "targetId": target_id, "flatten": true }),
                None,
            )
            .await?;
        let page_session = attached["sessionId"]
            .as_str()
            .ok_or_else(|| BrowserError::Other("attachToTarget returned no sessionId".into()))?
            .to_string();
        let mut ua_override = None;
        if cfg.invisible {
            let v = session.send("Browser.getVersion", json!({}), None).await?;
            ua_override = v["userAgent"]
                .as_str()
                .and_then(headless_user_agent_override);
            if let Some(over) = &ua_override {
                session
                    .send(
                        "Emulation.setUserAgentOverride",
                        over.clone(),
                        Some(&page_session),
                    )
                    .await?;
                arm_headless_identity(&session, over.clone()).await;
            }
        }
        let nav = session
            .send(
                "Page.navigate",
                json!({ "url": cfg.start_url }),
                Some(&page_session),
            )
            .await?;
        if let Some(err) = nav["errorText"].as_str() {
            log::warn!("attach navigate to {} failed ({err})", cfg.start_url);
            let (fresh_id, fresh_sid) = Self::replace_page_after_attach_nav_error(
                &session,
                &target_id,
                &cfg.start_url,
                ua_override.as_ref(),
            )
            .await?;
            return Ok(Live {
                session,
                target_id: StdMutex::new(fresh_id),
                page_session: StdMutex::new(fresh_sid),
                profile_dir: cfg.profile_dir.clone(),
                ua_override,
            });
        }
        Ok(Live {
            session,
            target_id: StdMutex::new(target_id),
            page_session: StdMutex::new(page_session),
            profile_dir: cfg.profile_dir.clone(),
            ua_override,
        })
    }

    pub(super) async fn try_attach_existing(
        &mut self,
        cfg: &ChromeLaunchConfig,
    ) -> Result<bool, BrowserError> {
        let Some(found) = launcher::discover_attachable_chrome(&cfg.profile_dir).await else {
            return Ok(false);
        };
        log::info!(
            "reusing Chrome already on profile {} (pid={}, port={})",
            cfg.profile_dir.display(),
            found.pid,
            found.port
        );
        match Self::connect_live(cfg, found.port).await {
            Ok(live) => {
                let pid = if found.pid > 0 {
                    found.pid
                } else {
                    launcher::find_processes_for_profile(&cfg.profile_dir)
                        .into_iter()
                        .next()
                        .map(|(p, _)| p)
                        .unwrap_or(0)
                };
                if pid > 0 {
                    if let Err(e) = launcher::write_record(&StaleRecord {
                        pid,
                        port: found.port,
                        profile_dir: cfg.profile_dir.display().to_string(),
                    }) {
                        log::warn!("could not write Chrome sidecar record ({e})");
                    }
                    if let Some(child) = launcher::adopt_running_chrome(pid) {
                        *self.child.lock().unwrap() = Some(child);
                    } else {
                        *self.child.lock().unwrap() = None;
                    }
                } else {
                    *self.child.lock().unwrap() = None;
                }
                self.live = Some(live);
                Ok(true)
            }
            Err(e) => {
                log::warn!(
                    "attach to existing Chrome on port {} failed ({e}); will spawn if possible",
                    found.port
                );
                Ok(false)
            }
        }
    }
}
