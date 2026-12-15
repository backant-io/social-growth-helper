//! Local app-data secret storage for API keys and OAuth tokens.
//!
//! Secrets live in `{data_dir}/secrets.json` (Application Support on macOS, XDG data on Linux).
//! That path survives ad-hoc `.app` reinstalls and never triggers Keychain ACL / passphrase prompts.
//!
//! If a value still exists only in the legacy OS keychain / Secret Service, the first successful
//! read copies it into app data and prefers the file thereafter. Keychain failures during that
//! optional migrate are treated as "missing" so Scout / draft / scoring keep working when the
//! file already has the key — or so the user can simply re-save in Settings.

mod guide;

pub use guide::{linux_setup_guide, SetupGuide};

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const SERVICE_NAME: &str = "io.backant.social-growth-helper";
pub const SECRETS_FILE_NAME: &str = "secrets.json";

#[derive(Debug, thiserror::Error)]
pub enum SecretError {
    #[error("secret storage is unavailable: {0}")]
    ServiceUnavailable(String),
    /// Legacy Keychain item exists but this binary cannot read it (typical after an ad-hoc Mac rebuild).
    /// With app-data primary storage this is mainly a migrate soft-fail; callers should re-save in Settings.
    #[error("saved API key could not be read; re-save it in Settings → AI models")]
    AccessDenied,
    #[error("secret storage error: {0}")]
    Backend(String),
}

fn looks_like_access_denied(msg: &str) -> bool {
    let l = msg.to_lowercase();
    l.contains("passphrase")
        || l.contains("user name")
        || l.contains("secure storage")
        || l.contains("errsecauthfailed")
        || l.contains("-25293")
        || l.contains("authorization denied")
        || l.contains("user denied")
}

impl SecretError {
    /// Calm, user-facing copy for LLM/provider callers (never dump raw OS text into the UI).
    pub fn user_message(&self) -> String {
        match self {
            SecretError::AccessDenied => self.to_string(),
            SecretError::ServiceUnavailable(_) => {
                "secret storage is unavailable; check Settings → Security".into()
            }
            SecretError::Backend(msg) if looks_like_access_denied(msg) => {
                SecretError::AccessDenied.to_string()
            }
            other => other.to_string(),
        }
    }

    pub fn is_access_denied(&self) -> bool {
        matches!(self, SecretError::AccessDenied)
            || matches!(self, SecretError::Backend(m) if looks_like_access_denied(m))
    }
}

pub trait SecretBackend: Send + Sync {
    fn set(&self, key: &str, value: &str) -> Result<(), SecretError>;
    fn get(&self, key: &str) -> Result<Option<String>, SecretError>;
    fn delete(&self, key: &str) -> Result<(), SecretError>;
}

/// Durable JSON file under the app data directory.
#[derive(Debug)]
pub struct FileBackend {
    path: PathBuf,
    lock: Mutex<()>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct SecretsFile {
    version: u32,
    #[serde(default)]
    secrets: HashMap<String, String>,
}

impl FileBackend {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            lock: Mutex::new(()),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn read_unlocked(&self) -> Result<SecretsFile, SecretError> {
        if !self.path.exists() {
            return Ok(SecretsFile {
                version: 1,
                secrets: HashMap::new(),
            });
        }
        let raw = std::fs::read_to_string(&self.path).map_err(|e| {
            SecretError::Backend(format!("could not read {}: {e}", self.path.display()))
        })?;
        if raw.trim().is_empty() {
            return Ok(SecretsFile {
                version: 1,
                secrets: HashMap::new(),
            });
        }
        serde_json::from_str(&raw).map_err(|e| {
            SecretError::Backend(format!("could not parse {}: {e}", self.path.display()))
        })
    }

    fn write_unlocked(&self, file: &SecretsFile) -> Result<(), SecretError> {
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| {
                SecretError::Backend(format!("could not create {}: {e}", parent.display()))
            })?;
        }
        let tmp = self.path.with_extension("json.tmp");
        let body = serde_json::to_string_pretty(file)
            .map_err(|e| SecretError::Backend(format!("could not serialize secrets: {e}")))?;
        std::fs::write(&tmp, body.as_bytes())
            .map_err(|e| SecretError::Backend(format!("could not write {}: {e}", tmp.display())))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
        }
        std::fs::rename(&tmp, &self.path).map_err(|e| {
            SecretError::Backend(format!(
                "could not finalize {}: {e}",
                self.path.display()
            ))
        })?;
        Ok(())
    }
}

impl SecretBackend for FileBackend {
    fn set(&self, key: &str, value: &str) -> Result<(), SecretError> {
        let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut file = self.read_unlocked()?;
        file.version = 1;
        file.secrets.insert(key.to_string(), value.to_string());
        self.write_unlocked(&file)
    }

    fn get(&self, key: &str) -> Result<Option<String>, SecretError> {
        let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        Ok(self.read_unlocked()?.secrets.get(key).cloned())
    }

    fn delete(&self, key: &str) -> Result<(), SecretError> {
        let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut file = self.read_unlocked()?;
        if file.secrets.remove(key).is_none() && !self.path.exists() {
            return Ok(());
        }
        file.version = 1;
        self.write_unlocked(&file)
    }
}

/// App-data primary store with optional one-time migrate from a legacy OS secret backend.
pub struct MigratingBackend {
    primary: FileBackend,
    legacy: Option<Box<dyn SecretBackend>>,
}

impl MigratingBackend {
    pub fn new(primary: FileBackend, legacy: Option<Box<dyn SecretBackend>>) -> Self {
        Self { primary, legacy }
    }

    pub fn primary_path(&self) -> &Path {
        self.primary.path()
    }
}

impl SecretBackend for MigratingBackend {
    fn set(&self, key: &str, value: &str) -> Result<(), SecretError> {
        // Never write new secrets to Keychain — that reintroduces ACL / rebuild failures.
        self.primary.set(key, value)
    }

    fn get(&self, key: &str) -> Result<Option<String>, SecretError> {
        if let Some(v) = self.primary.get(key)? {
            return Ok(Some(v));
        }
        let Some(legacy) = self.legacy.as_ref() else {
            return Ok(None);
        };
        match legacy.get(key) {
            Ok(Some(v)) => {
                // Copy once into app data; prefer the file on every subsequent read.
                if let Err(e) = self.primary.set(key, &v) {
                    log::warn!("migrated secret could not be written to app data: {e}");
                }
                // Best-effort cleanup of the legacy item; ignore ACL / missing service errors.
                let _ = legacy.delete(key);
                Ok(Some(v))
            }
            Ok(None) => Ok(None),
            // Missing Keychain / ACL / passphrase must not fail reads when app-data is empty —
            // the user can re-save; Scout must not hard-fail.
            Err(e) => {
                log::debug!("legacy secret migrate skipped for {key}: {e}");
                Ok(None)
            }
        }
    }

    fn delete(&self, key: &str) -> Result<(), SecretError> {
        self.primary.delete(key)?;
        if let Some(legacy) = self.legacy.as_ref() {
            let _ = legacy.delete(key);
        }
        Ok(())
    }
}

/// Legacy OS keychain via the `keyring` crate (migrate-only; not used for new writes).
pub struct KeyringBackend {
    service: String,
}

impl KeyringBackend {
    pub fn new() -> Self {
        Self {
            service: SERVICE_NAME.to_string(),
        }
    }

    fn entry(&self, key: &str) -> Result<keyring::Entry, SecretError> {
        keyring::Entry::new(&self.service, key).map_err(map_err)
    }
}

impl Default for KeyringBackend {
    fn default() -> Self {
        Self::new()
    }
}

fn map_err(e: keyring::Error) -> SecretError {
    match e {
        keyring::Error::NoStorageAccess(inner) => {
            SecretError::ServiceUnavailable(inner.to_string())
        }
        keyring::Error::PlatformFailure(inner) if cfg!(target_os = "linux") => {
            SecretError::ServiceUnavailable(inner.to_string())
        }
        keyring::Error::PlatformFailure(inner) => {
            let msg = inner.to_string();
            if looks_like_access_denied(&msg) {
                SecretError::AccessDenied
            } else {
                SecretError::Backend(format!("Platform secure storage failure: {msg}"))
            }
        }
        other => {
            let msg = other.to_string();
            if looks_like_access_denied(&msg) {
                SecretError::AccessDenied
            } else {
                SecretError::Backend(msg)
            }
        }
    }
}

impl SecretBackend for KeyringBackend {
    fn set(&self, key: &str, value: &str) -> Result<(), SecretError> {
        let entry = self.entry(key)?;
        #[cfg(target_os = "macos")]
        {
            let _ = entry.delete_credential();
        }
        entry.set_password(value).map_err(map_err)
    }

    fn get(&self, key: &str) -> Result<Option<String>, SecretError> {
        match self.entry(key)?.get_password() {
            Ok(v) => Ok(Some(v)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(map_err(e)),
        }
    }

    fn delete(&self, key: &str) -> Result<(), SecretError> {
        match self.entry(key)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(map_err(e)),
        }
    }
}

/// In-memory backend for tests; can simulate an unavailable store.
#[derive(Default)]
pub struct MemoryBackend {
    items: Mutex<HashMap<String, String>>,
    unavailable: Option<String>,
}

impl MemoryBackend {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn unavailable(reason: &str) -> Self {
        Self {
            items: Mutex::default(),
            unavailable: Some(reason.to_string()),
        }
    }

    pub fn contains(&self, key: &str) -> bool {
        self.items.lock().unwrap().contains_key(key)
    }

    fn check(&self) -> Result<(), SecretError> {
        match &self.unavailable {
            Some(r) => Err(SecretError::ServiceUnavailable(r.clone())),
            None => Ok(()),
        }
    }
}

impl SecretBackend for MemoryBackend {
    fn set(&self, key: &str, value: &str) -> Result<(), SecretError> {
        self.check()?;
        self.items.lock().unwrap().insert(key.into(), value.into());
        Ok(())
    }

    fn get(&self, key: &str) -> Result<Option<String>, SecretError> {
        self.check()?;
        Ok(self.items.lock().unwrap().get(key).cloned())
    }

    fn delete(&self, key: &str) -> Result<(), SecretError> {
        self.check()?;
        self.items.lock().unwrap().remove(key);
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Platform {
    Macos,
    Linux,
    Other,
}

impl Platform {
    pub fn current() -> Self {
        if cfg!(target_os = "macos") {
            Platform::Macos
        } else if cfg!(target_os = "linux") {
            Platform::Linux
        } else {
            Platform::Other
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct SecretsStatus {
    pub platform: Platform,
    pub available: bool,
    pub backend: String,
    pub issue: Option<String>,
    pub guide: Option<SetupGuide>,
}

/// App-data storage needs no OS secure-storage probe and never shows the Linux Secret Service guide.
pub fn detect_status(platform: Platform, _backend: &dyn SecretBackend, _has_session_bus: bool) -> SecretsStatus {
    match platform {
        Platform::Macos | Platform::Linux => SecretsStatus {
            platform,
            available: true,
            backend: "local app data".into(),
            issue: None,
            guide: None,
        },
        Platform::Other => SecretsStatus {
            platform,
            available: false,
            backend: "unsupported platform".into(),
            issue: Some("only macOS and Linux are supported".into()),
            guide: None,
        },
    }
}

pub fn session_bus_present() -> bool {
    if std::env::var_os("DBUS_SESSION_BUS_ADDRESS")
        .map(|v| !v.is_empty())
        .unwrap_or(false)
    {
        return true;
    }
    #[cfg(unix)]
    {
        if let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR") {
            return Path::new(&dir).join("bus").exists();
        }
    }
    false
}

/// Caches secrets in-process after the first read or write. Primary storage is local app data;
/// legacy Keychain is only consulted for one-time migrate.
pub struct SecretsService {
    backend: Box<dyn SecretBackend>,
    platform: Platform,
    has_session_bus: bool,
    cache: Mutex<HashMap<String, String>>,
    denied: Mutex<HashMap<String, ()>>,
}

impl SecretsService {
    /// Production constructor: file under `data_dir`, with optional Keychain migrate.
    pub fn system(data_dir: &Path) -> Self {
        let primary = FileBackend::new(data_dir.join(SECRETS_FILE_NAME));
        let legacy: Option<Box<dyn SecretBackend>> = Some(Box::new(KeyringBackend::new()));
        Self {
            backend: Box::new(MigratingBackend::new(primary, legacy)),
            platform: Platform::current(),
            has_session_bus: session_bus_present(),
            cache: Mutex::default(),
            denied: Mutex::default(),
        }
    }

    pub fn with_backend(backend: Box<dyn SecretBackend>, platform: Platform, has_session_bus: bool) -> Self {
        Self {
            backend,
            platform,
            has_session_bus,
            cache: Mutex::default(),
            denied: Mutex::default(),
        }
    }

    /// Test/helper: file primary + an in-memory legacy store for migrate coverage.
    pub fn with_file_and_legacy(
        data_dir: &Path,
        legacy: Box<dyn SecretBackend>,
        platform: Platform,
    ) -> Self {
        let primary = FileBackend::new(data_dir.join(SECRETS_FILE_NAME));
        Self::with_backend(
            Box::new(MigratingBackend::new(primary, Some(legacy))),
            platform,
            true,
        )
    }

    pub fn status(&self) -> SecretsStatus {
        detect_status(self.platform, self.backend.as_ref(), self.has_session_bus)
    }

    fn require_platform_ready(&self) -> Result<(), SecretError> {
        match self.platform {
            Platform::Other => Err(SecretError::ServiceUnavailable(
                "only macOS and Linux are supported".into(),
            )),
            Platform::Macos | Platform::Linux => Ok(()),
        }
    }

    /// `key` is an opaque keychain_ref (for example `provider:anthropic_api`); SQLite stores only the ref.
    pub fn store(&self, key: &str, value: &str) -> Result<(), SecretError> {
        self.require_platform_ready()?;
        let mut guard = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        let mut denied = self.denied.lock().unwrap_or_else(|e| e.into_inner());
        self.backend.set(key, value)?;
        denied.remove(key);
        guard.insert(key.to_string(), value.to_string());
        Ok(())
    }

    pub fn load(&self, key: &str) -> Result<Option<String>, SecretError> {
        self.require_platform_ready()?;
        let mut guard = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(cached) = guard.get(key) {
            return Ok(Some(cached.clone()));
        }
        {
            let denied = self.denied.lock().unwrap_or_else(|e| e.into_inner());
            if denied.contains_key(key) {
                return Err(SecretError::AccessDenied);
            }
        }
        match self.backend.get(key) {
            Ok(value) => {
                if let Some(ref secret) = value {
                    guard.insert(key.to_string(), secret.clone());
                }
                Ok(value)
            }
            Err(SecretError::AccessDenied) => {
                self.denied
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .insert(key.to_string(), ());
                Err(SecretError::AccessDenied)
            }
            Err(e) => Err(e),
        }
    }

    pub fn remove(&self, key: &str) -> Result<(), SecretError> {
        self.require_platform_ready()?;
        let mut guard = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        let mut denied = self.denied.lock().unwrap_or_else(|e| e.into_inner());
        self.backend.delete(key)?;
        guard.remove(key);
        denied.remove(key);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use tempfile::tempdir;

    struct CountingBackend {
        inner: MemoryBackend,
        sets: AtomicUsize,
        gets: AtomicUsize,
        deletes: AtomicUsize,
    }

    impl CountingBackend {
        fn new() -> Arc<Self> {
            Arc::new(Self {
                inner: MemoryBackend::new(),
                sets: AtomicUsize::new(0),
                gets: AtomicUsize::new(0),
                deletes: AtomicUsize::new(0),
            })
        }

        fn total_ops(&self) -> usize {
            self.sets.load(Ordering::SeqCst)
                + self.gets.load(Ordering::SeqCst)
                + self.deletes.load(Ordering::SeqCst)
        }
    }

    struct SharedCounting(Arc<CountingBackend>);

    impl SecretBackend for SharedCounting {
        fn set(&self, k: &str, v: &str) -> Result<(), SecretError> {
            self.0.sets.fetch_add(1, Ordering::SeqCst);
            self.0.inner.set(k, v)
        }

        fn get(&self, k: &str) -> Result<Option<String>, SecretError> {
            self.0.gets.fetch_add(1, Ordering::SeqCst);
            self.0.inner.get(k)
        }

        fn delete(&self, k: &str) -> Result<(), SecretError> {
            self.0.deletes.fetch_add(1, Ordering::SeqCst);
            self.0.inner.delete(k)
        }
    }

    #[test]
    fn available_service_stores_and_loads() {
        let svc = SecretsService::with_backend(Box::new(MemoryBackend::new()), Platform::Macos, true);
        assert!(svc.status().available);
        assert_eq!(svc.status().backend, "local app data");
        svc.store("provider:abc", "tok").unwrap();
        assert_eq!(svc.load("provider:abc").unwrap().as_deref(), Some("tok"));
        svc.remove("provider:abc").unwrap();
        assert_eq!(svc.load("provider:abc").unwrap(), None);
    }

    #[test]
    fn file_backend_round_trips_and_persists() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("secrets.json");
        let backend = FileBackend::new(&path);
        backend.set("provider:a", "sk-1").unwrap();
        assert_eq!(backend.get("provider:a").unwrap().as_deref(), Some("sk-1"));
        drop(backend);
        let backend2 = FileBackend::new(&path);
        assert_eq!(backend2.get("provider:a").unwrap().as_deref(), Some("sk-1"));
        backend2.set("provider:b", "sk-2").unwrap();
        backend2.delete("provider:a").unwrap();
        assert_eq!(backend2.get("provider:a").unwrap(), None);
        assert_eq!(backend2.get("provider:b").unwrap().as_deref(), Some("sk-2"));
        let raw = std::fs::read_to_string(&path).unwrap();
        assert!(raw.contains("provider:b"));
        assert!(!raw.contains("provider:a"));
    }

    #[test]
    fn migrate_copies_legacy_into_app_data_once() {
        let dir = tempdir().unwrap();
        let legacy = CountingBackend::new();
        legacy.inner.set("provider:anthropic_api", "sk-legacy").unwrap();
        let svc = SecretsService::with_file_and_legacy(
            dir.path(),
            Box::new(SharedCounting(legacy.clone())),
            Platform::Macos,
        );

        assert_eq!(
            svc.load("provider:anthropic_api").unwrap().as_deref(),
            Some("sk-legacy")
        );
        assert_eq!(legacy.gets.load(Ordering::SeqCst), 1);
        assert_eq!(legacy.deletes.load(Ordering::SeqCst), 1, "legacy item cleaned after migrate");

        // Second load must hit cache / file only — never re-touch legacy.
        assert_eq!(
            svc.load("provider:anthropic_api").unwrap().as_deref(),
            Some("sk-legacy")
        );
        assert_eq!(legacy.gets.load(Ordering::SeqCst), 1);

        let on_disk = FileBackend::new(dir.path().join(SECRETS_FILE_NAME));
        assert_eq!(
            on_disk.get("provider:anthropic_api").unwrap().as_deref(),
            Some("sk-legacy")
        );
    }

    #[test]
    fn app_data_wins_over_legacy_and_skips_keychain() {
        let dir = tempdir().unwrap();
        FileBackend::new(dir.path().join(SECRETS_FILE_NAME))
            .set("provider:x", "from-file")
            .unwrap();
        let legacy = CountingBackend::new();
        legacy.inner.set("provider:x", "from-keychain").unwrap();
        let svc = SecretsService::with_file_and_legacy(
            dir.path(),
            Box::new(SharedCounting(legacy.clone())),
            Platform::Linux,
        );
        assert_eq!(svc.load("provider:x").unwrap().as_deref(), Some("from-file"));
        assert_eq!(legacy.gets.load(Ordering::SeqCst), 0, "must not read Keychain when file has the key");
    }

    #[test]
    fn legacy_access_denied_does_not_fail_load() {
        struct DenyLegacy;
        impl SecretBackend for DenyLegacy {
            fn set(&self, _k: &str, _v: &str) -> Result<(), SecretError> {
                Ok(())
            }
            fn get(&self, _k: &str) -> Result<Option<String>, SecretError> {
                Err(SecretError::AccessDenied)
            }
            fn delete(&self, _k: &str) -> Result<(), SecretError> {
                Ok(())
            }
        }
        let dir = tempdir().unwrap();
        let svc = SecretsService::with_file_and_legacy(dir.path(), Box::new(DenyLegacy), Platform::Macos);
        assert_eq!(svc.load("provider:missing").unwrap(), None);
    }

    #[test]
    fn store_writes_only_to_app_data_not_legacy() {
        let dir = tempdir().unwrap();
        let legacy = CountingBackend::new();
        let svc = SecretsService::with_file_and_legacy(
            dir.path(),
            Box::new(SharedCounting(legacy.clone())),
            Platform::Macos,
        );
        svc.store("provider:new", "sk-new").unwrap();
        assert_eq!(legacy.sets.load(Ordering::SeqCst), 0);
        assert_eq!(svc.load("provider:new").unwrap().as_deref(), Some("sk-new"));
        let on_disk = FileBackend::new(dir.path().join(SECRETS_FILE_NAME));
        assert_eq!(on_disk.get("provider:new").unwrap().as_deref(), Some("sk-new"));
    }

    #[test]
    fn status_is_always_ready_on_supported_platforms() {
        let counter = CountingBackend::new();
        let st = detect_status(Platform::Macos, &SharedCounting(counter.clone()), true);
        assert!(st.available);
        assert_eq!(st.backend, "local app data");
        assert!(st.guide.is_none());
        assert_eq!(counter.total_ops(), 0);

        let st_linux = detect_status(Platform::Linux, &SharedCounting(counter.clone()), false);
        assert!(st_linux.available);
        assert!(st_linux.guide.is_none());
        assert_eq!(counter.total_ops(), 0, "Linux status must not probe Secret Service");
    }

    #[test]
    fn linux_works_without_session_bus_or_secret_service() {
        let dir = tempdir().unwrap();
        let primary = FileBackend::new(dir.path().join(SECRETS_FILE_NAME));
        let svc = SecretsService::with_backend(
            Box::new(MigratingBackend::new(
                primary,
                Some(Box::new(MemoryBackend::unavailable("no secret service"))),
            )),
            Platform::Linux,
            false,
        );
        assert!(svc.status().available);
        svc.store("k", "v").unwrap();
        assert_eq!(svc.load("k").unwrap().as_deref(), Some("v"));
    }

    #[test]
    fn load_caches_in_process() {
        let counter = CountingBackend::new();
        counter.inner.set("provider:anthropic_api", "sk-ant-123").unwrap();
        let svc = SecretsService::with_backend(Box::new(SharedCounting(counter.clone())), Platform::Macos, true);

        assert_eq!(svc.load("provider:anthropic_api").unwrap().as_deref(), Some("sk-ant-123"));
        assert_eq!(svc.load("provider:anthropic_api").unwrap().as_deref(), Some("sk-ant-123"));
        assert_eq!(counter.gets.load(Ordering::SeqCst), 1);
        assert_eq!(counter.sets.load(Ordering::SeqCst), 0);
        assert_eq!(counter.deletes.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn store_populates_cache_and_remove_evicts_it() {
        let counter = CountingBackend::new();
        let svc = SecretsService::with_backend(Box::new(SharedCounting(counter.clone())), Platform::Macos, true);

        svc.store("provider:xai_api", "xai-key-1").unwrap();
        assert_eq!(svc.load("provider:xai_api").unwrap().as_deref(), Some("xai-key-1"));
        assert_eq!(counter.sets.load(Ordering::SeqCst), 1);
        assert_eq!(counter.gets.load(Ordering::SeqCst), 0);

        svc.store("provider:xai_api", "xai-key-2").unwrap();
        assert_eq!(svc.load("provider:xai_api").unwrap().as_deref(), Some("xai-key-2"));
        assert_eq!(counter.gets.load(Ordering::SeqCst), 0);

        svc.remove("provider:xai_api").unwrap();
        assert_eq!(svc.load("provider:xai_api").unwrap(), None);
        assert_eq!(counter.deletes.load(Ordering::SeqCst), 1);
        assert_eq!(counter.gets.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn failed_load_is_not_cached() {
        struct FlakyBackend {
            fail_first: std::sync::atomic::AtomicBool,
        }
        impl SecretBackend for FlakyBackend {
            fn set(&self, _k: &str, _v: &str) -> Result<(), SecretError> {
                Ok(())
            }
            fn get(&self, _k: &str) -> Result<Option<String>, SecretError> {
                if self.fail_first.swap(false, Ordering::SeqCst) {
                    Err(SecretError::Backend("disk full".into()))
                } else {
                    Ok(Some("sk-ok".into()))
                }
            }
            fn delete(&self, _k: &str) -> Result<(), SecretError> {
                Ok(())
            }
        }
        let svc = SecretsService::with_backend(
            Box::new(FlakyBackend {
                fail_first: std::sync::atomic::AtomicBool::new(true),
            }),
            Platform::Macos,
            true,
        );
        assert!(svc.load("provider:anthropic_api").is_err());
        assert_eq!(svc.load("provider:anthropic_api").unwrap().as_deref(), Some("sk-ok"));
    }

    #[test]
    fn concurrent_first_loads_only_touch_backend_once() {
        use std::sync::Barrier;
        use std::time::Duration;

        struct SlowCountingBackend {
            gets: AtomicUsize,
        }
        impl SecretBackend for SlowCountingBackend {
            fn set(&self, _k: &str, _v: &str) -> Result<(), SecretError> {
                Ok(())
            }
            fn get(&self, _k: &str) -> Result<Option<String>, SecretError> {
                self.gets.fetch_add(1, Ordering::SeqCst);
                std::thread::sleep(Duration::from_millis(25));
                Ok(Some("sk-shared".into()))
            }
            fn delete(&self, _k: &str) -> Result<(), SecretError> {
                Ok(())
            }
        }
        struct SharedSlow(Arc<SlowCountingBackend>);
        impl SecretBackend for SharedSlow {
            fn set(&self, k: &str, v: &str) -> Result<(), SecretError> {
                self.0.set(k, v)
            }
            fn get(&self, k: &str) -> Result<Option<String>, SecretError> {
                self.0.get(k)
            }
            fn delete(&self, k: &str) -> Result<(), SecretError> {
                self.0.delete(k)
            }
        }

        let backend = Arc::new(SlowCountingBackend {
            gets: AtomicUsize::new(0),
        });
        let svc = Arc::new(SecretsService::with_backend(
            Box::new(SharedSlow(backend.clone())),
            Platform::Macos,
            true,
        ));
        let barrier = Arc::new(Barrier::new(4));
        let handles: Vec<_> = (0..4)
            .map(|_| {
                let svc = svc.clone();
                let barrier = barrier.clone();
                std::thread::spawn(move || {
                    barrier.wait();
                    svc.load("provider:anthropic_api").unwrap()
                })
            })
            .collect();

        for h in handles {
            assert_eq!(h.join().unwrap().as_deref(), Some("sk-shared"));
        }
        assert_eq!(backend.gets.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn access_denied_is_cached_and_cleared_on_store() {
        struct DenyOnce {
            gets: AtomicUsize,
        }
        impl SecretBackend for DenyOnce {
            fn set(&self, _k: &str, _v: &str) -> Result<(), SecretError> {
                Ok(())
            }
            fn get(&self, _k: &str) -> Result<Option<String>, SecretError> {
                self.gets.fetch_add(1, Ordering::SeqCst);
                Err(SecretError::AccessDenied)
            }
            fn delete(&self, _k: &str) -> Result<(), SecretError> {
                Ok(())
            }
        }
        let backend = Arc::new(DenyOnce {
            gets: AtomicUsize::new(0),
        });
        struct SharedDeny(Arc<DenyOnce>);
        impl SecretBackend for SharedDeny {
            fn set(&self, k: &str, v: &str) -> Result<(), SecretError> {
                self.0.set(k, v)
            }
            fn get(&self, k: &str) -> Result<Option<String>, SecretError> {
                self.0.get(k)
            }
            fn delete(&self, k: &str) -> Result<(), SecretError> {
                self.0.delete(k)
            }
        }
        let svc = SecretsService::with_backend(Box::new(SharedDeny(backend.clone())), Platform::Macos, true);
        assert!(matches!(svc.load("provider:x").unwrap_err(), SecretError::AccessDenied));
        assert!(matches!(svc.load("provider:x").unwrap_err(), SecretError::AccessDenied));
        assert_eq!(backend.gets.load(Ordering::SeqCst), 1);
        svc.store("provider:x", "sk-new").unwrap();
        assert_eq!(svc.load("provider:x").unwrap().as_deref(), Some("sk-new"));
        assert_eq!(backend.gets.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn passphrase_style_messages_map_to_access_denied() {
        assert!(looks_like_access_denied(
            "Platform secure storage failure: The user name or passphrase you entered is not correct."
        ));
        assert_eq!(
            SecretError::AccessDenied.user_message(),
            "saved API key could not be read; re-save it in Settings → AI models"
        );
        assert!(!looks_like_access_denied("disk full"));
    }

    #[test]
    fn unsupported_platform_is_unavailable() {
        let st = detect_status(Platform::Other, &MemoryBackend::new(), true);
        assert!(!st.available);
        assert!(st.guide.is_none());
    }
}
