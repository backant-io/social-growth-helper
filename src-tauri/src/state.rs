use crate::browser::chrome_driver::ChromeCdpDriver;
use crate::browser::health::BrowserHealth;
use crate::browser::service::BrowserService;
use crate::formats::llm::StructuredLlm;
use crate::formats::router_llm::RouterLlm;
use crate::lifecycle::JobRegistry;
use crate::llm::catalog::RemoteModels;
use crate::llm::router::LlmRouter;
use crate::secrets::SecretsService;
use rusqlite::Connection;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

pub struct AppPaths {
    pub data_dir: PathBuf,
    pub db_path: PathBuf,
    pub backup_dir: PathBuf,
    pub browser_profile_dir: PathBuf,
    pub publish_browser_profile_dir: PathBuf,
    /// Invisible Chrome profile Scout reads the feed in by default, seeded from `x-default`.
    pub scout_browser_profile_dir: PathBuf,
    /// Legacy CfT install root (`managed-chrome/`). Unused by the system-Chrome launch path; kept so
    /// an existing tree on disk is not orphaned from path resolution helpers.
    pub managed_chrome_dir: PathBuf,
    pub log_dir: PathBuf,
}

impl AppPaths {
    /// `~/Library/Application Support/social-growth-helper` on macOS, `~/.local/share/social-growth-helper` on Linux.
    pub fn resolve() -> Self {
        let data_dir = dirs::data_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("social-growth-helper");
        Self::under(data_dir)
    }

    /// App-owned Chrome user-data dirs only. Never `~/…/Google/Chrome` (personal browsing).
    pub fn under(data_dir: PathBuf) -> Self {
        let profiles = data_dir.join("browser-profiles");
        Self {
            db_path: data_dir.join("app.db"),
            backup_dir: data_dir.join("backups"),
            log_dir: data_dir.join("logs"),
            // Dedicated --user-data-dir roots; cookies/locks stay here and never share with personal Chrome.
            browser_profile_dir: profiles.join("x-default"),
            publish_browser_profile_dir: profiles.join("x-publish"),
            scout_browser_profile_dir: profiles.join("x-scout"),
            managed_chrome_dir: data_dir.join("managed-chrome"),
            data_dir,
        }
    }

    pub fn managed_browser_profile_dirs(&self) -> [&PathBuf; 3] {
        [&self.browser_profile_dir, &self.scout_browser_profile_dir, &self.publish_browser_profile_dir]
    }
}

pub struct AppState {
    pub paths: AppPaths,
    pub db: Arc<Mutex<Connection>>,
    pub profile_id: String,
    pub secrets: Arc<SecretsService>,
    /// Visible X browser used for login and Scout feed browsing/scrolling.
    pub browser: Arc<BrowserService>,
    /// Separate invisible Chrome instance (`--headless=new`) used for publishing replies/actions,
    /// kept synced with cookies/profile state from `browser`.
    pub publish_browser: Arc<BrowserService>,
    /// Invisible Chrome instance Scout scrolls in by default, so the visible X window is only for login and
    /// "View on X" and hovering or using it never affects a running session.
    pub scout_browser: Arc<BrowserService>,
    pub browser_health: BrowserHealth,
    pub llm_router: Arc<LlmRouter>,
    pub http: reqwest::Client,
    pub jobs: JobRegistry,
    /// Phase 5 model seam, backed by the Phase 2 router (`LlmRouter::complete_json_for_task`).
    pub llm: Arc<dyn StructuredLlm>,
    pub quit_approved: AtomicBool,
    /// Model ids fetched live from each provider API (account id to ids). Merged into the catalogue.
    pub remote_models: Mutex<std::collections::HashMap<String, RemoteModels>>,
}

impl AppState {
    pub fn new(paths: AppPaths, db: Connection, profile_id: String) -> Self {
        let db = Arc::new(Mutex::new(db));
        let secrets = Arc::new(SecretsService::system(&paths.data_dir));
        let browser = Arc::new(BrowserService::new(Box::new(ChromeCdpDriver::new())));
        let publish_browser = Arc::new(BrowserService::new(Box::new(ChromeCdpDriver::new())));
        let scout_browser = Arc::new(BrowserService::new(Box::new(ChromeCdpDriver::new())));
        let llm_router = Arc::new(LlmRouter::new());
        {
            let conn = db.lock().unwrap();
            let _ = llm_router.sync_from_db(&conn, secrets.clone(), browser.clone());
        }
        let llm: Arc<dyn StructuredLlm> = Arc::new(RouterLlm::new(llm_router.clone(), db.clone()));
        Self {
            paths,
            db,
            profile_id,
            secrets,
            browser,
            publish_browser,
            scout_browser,
            browser_health: BrowserHealth::new(),
            llm_router,
            http: reqwest::Client::new(),
            jobs: JobRegistry::new(),
            llm,
            quit_approved: AtomicBool::new(false),
            remote_models: Mutex::new(std::collections::HashMap::new()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_layout_matches_the_architecture_plan() {
        let p = AppPaths::under(PathBuf::from("/d/social-growth-helper"));
        assert_eq!(p.db_path, PathBuf::from("/d/social-growth-helper/app.db"));
        assert_eq!(p.log_dir, PathBuf::from("/d/social-growth-helper/logs"));
        assert_eq!(p.browser_profile_dir, PathBuf::from("/d/social-growth-helper/browser-profiles/x-default"));
        assert_eq!(p.publish_browser_profile_dir, PathBuf::from("/d/social-growth-helper/browser-profiles/x-publish"));
        assert_eq!(p.scout_browser_profile_dir, PathBuf::from("/d/social-growth-helper/browser-profiles/x-scout"));
        assert_eq!(p.managed_chrome_dir, PathBuf::from("/d/social-growth-helper/managed-chrome"));
        let managed: Vec<_> = p.managed_browser_profile_dirs().into_iter().cloned().collect();
        assert_eq!(
            managed,
            vec![
                PathBuf::from("/d/social-growth-helper/browser-profiles/x-default"),
                PathBuf::from("/d/social-growth-helper/browser-profiles/x-scout"),
                PathBuf::from("/d/social-growth-helper/browser-profiles/x-publish"),
            ]
        );
    }
}
