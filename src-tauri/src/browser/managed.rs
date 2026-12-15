//! Legacy Chrome for Testing (CfT) installer under the app data directory.
//!
//! **Not used on the production Scout / View on X / Publish path.** CfT fingerprints as automation;
//! the app launches system Google Chrome (see [`super::discovery`]) with app-managed profiles instead.
//! This module remains for unit coverage of the old download/promote flow and for a manual Settings
//! override that still points at a leftover `managed-chrome/` tree.
//!
//! Download-on-first-run into Application Support / XDG data; prefer Stable channel builds
//! at or above [`super::compat::MIN_TESTED_CHROME_MAJOR`]. Updates download into `staging/`
//! and only replace `current/` when no managed browser session is running.

use super::compat::{self, ChromeVersion};
use super::discovery::{BrowserInstall, BrowserKind};
use super::BrowserError;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::{copy, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const CHANNEL: &str = "Stable";
pub const LAST_KNOWN_GOOD_URL: &str =
    "https://googlechromelabs.github.io/chrome-for-testing/last-known-good-versions-with-downloads.json";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ManagedManifest {
    pub version: String,
    pub channel: String,
    pub platform: String,
    pub binary_relative: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateDecision {
    /// Keep the installed build.
    Keep,
    /// No install yet — download required.
    NeedInstall,
    /// Staging/current should move to `available`.
    Upgrade { from: String, to: String },
    /// CDN candidate is below the app's minimum major — ignore.
    SkipTooOld { available: String },
}

#[derive(Debug, Deserialize)]
struct LastKnownGood {
    channels: Channels,
}

#[derive(Debug, Deserialize)]
struct Channels {
    #[serde(rename = "Stable")]
    stable: ChannelEntry,
}

#[derive(Debug, Deserialize)]
struct ChannelEntry {
    version: String,
    downloads: Downloads,
}

#[derive(Debug, Deserialize)]
struct Downloads {
    chrome: Vec<DownloadAsset>,
}

#[derive(Debug, Deserialize)]
struct DownloadAsset {
    platform: String,
    url: String,
}

/// Chrome for Testing platform id for this build (e.g. `linux64`, `mac-arm64`).
pub fn platform_id() -> Option<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86_64") => Some("linux64"),
        ("linux", "aarch64") => Some("linux-arm64"),
        ("macos", "aarch64") => Some("mac-arm64"),
        ("macos", "x86_64") => Some("mac-x64"),
        _ => None,
    }
}

/// Relative path of the Chrome binary inside an extracted CfT zip for `platform`.
pub fn binary_relative(platform: &str) -> Option<&'static str> {
    match platform {
        "linux64" => Some("chrome-linux64/chrome"),
        "linux-arm64" => Some("chrome-linux-arm64/chrome"),
        "mac-arm64" => {
            Some("chrome-mac-arm64/Google Chrome for Testing.app/Contents/MacOS/Google Chrome for Testing")
        }
        "mac-x64" => {
            Some("chrome-mac-x64/Google Chrome for Testing.app/Contents/MacOS/Google Chrome for Testing")
        }
        _ => None,
    }
}

pub fn root_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("managed-chrome")
}

pub fn current_dir(root: &Path) -> PathBuf {
    root.join("current")
}

pub fn staging_dir(root: &Path) -> PathBuf {
    root.join("staging")
}

pub fn manifest_path(dir: &Path) -> PathBuf {
    dir.join("install.json")
}

pub fn read_manifest(dir: &Path) -> Option<ManagedManifest> {
    let bytes = std::fs::read(manifest_path(dir)).ok()?;
    serde_json::from_slice(&bytes).ok()
}

pub fn write_manifest(dir: &Path, manifest: &ManagedManifest) -> Result<(), BrowserError> {
    std::fs::create_dir_all(dir)?;
    let tmp = dir.join("install.json.tmp");
    let json = serde_json::to_vec_pretty(manifest).map_err(|e| BrowserError::Other(e.to_string()))?;
    std::fs::write(&tmp, json)?;
    std::fs::rename(&tmp, manifest_path(dir))?;
    Ok(())
}

/// Resolves the executable inside `current/` when the install looks complete.
pub fn resolve_binary(root: &Path) -> Option<PathBuf> {
    let current = current_dir(root);
    let relative = read_manifest(&current)
        .map(|m| m.binary_relative)
        .or_else(|| platform_id().and_then(binary_relative).map(str::to_string))?;
    let bin = current.join(relative);
    bin.is_file().then_some(bin)
}

pub fn resolve_install(root: &Path) -> Option<BrowserInstall> {
    resolve_binary(root).map(|path| BrowserInstall {
        path,
        kind: BrowserKind::Managed,
        from_override: false,
    })
}

/// Pure update decision used by the installer and tests.
pub fn decide_update(installed: Option<&str>, available: &str, min_major: u32) -> UpdateDecision {
    let Some(avail_ver) = compat::parse_version(available).or_else(|| parse_plain_version(available)) else {
        return UpdateDecision::SkipTooOld {
            available: available.to_string(),
        };
    };
    if avail_ver.major < min_major {
        return UpdateDecision::SkipTooOld {
            available: avail_ver.full,
        };
    }
    let Some(installed) = installed else {
        return UpdateDecision::NeedInstall;
    };
    let Some(inst_ver) = compat::parse_version(installed).or_else(|| parse_plain_version(installed)) else {
        return UpdateDecision::Upgrade {
            from: installed.to_string(),
            to: avail_ver.full,
        };
    };
    if version_tuple(&avail_ver.full) > version_tuple(&inst_ver.full) {
        UpdateDecision::Upgrade {
            from: inst_ver.full,
            to: avail_ver.full,
        }
    } else {
        UpdateDecision::Keep
    }
}

fn parse_plain_version(s: &str) -> Option<ChromeVersion> {
    let trimmed = s.trim();
    if trimmed.split('.').count() >= 3 && trimmed.split('.').all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit())) {
        Some(ChromeVersion {
            major: trimmed.split('.').next()?.parse().ok()?,
            full: trimmed.to_string(),
        })
    } else {
        None
    }
}

fn version_tuple(v: &str) -> [u32; 4] {
    let mut out = [0u32; 4];
    for (i, part) in v.split('.').take(4).enumerate() {
        out[i] = part.parse().unwrap_or(0);
    }
    out
}

#[derive(Debug, Clone)]
pub struct AvailableBuild {
    pub version: String,
    pub platform: String,
    pub url: String,
    pub binary_relative: String,
}

/// Serialises every read-modify-write of `managed-chrome/` (download, extract, promote) across the
/// startup installer, the update loop and on-demand launches, so concurrent callers wait and then
/// reuse the finished `current/` instead of racing on the same directories.
static INSTALL_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

pub async fn fetch_stable_build(client: &Client) -> Result<AvailableBuild, BrowserError> {
    fetch_stable_build_from(client, LAST_KNOWN_GOOD_URL).await
}

async fn fetch_stable_build_from(client: &Client, catalog_url: &str) -> Result<AvailableBuild, BrowserError> {
    let platform = platform_id().ok_or_else(|| {
        BrowserError::BinaryNotFound(format!(
            "This OS/arch ({}/{}) has no Chrome for Testing build the app can manage.",
            std::env::consts::OS,
            std::env::consts::ARCH
        ))
    })?;
    let relative = binary_relative(platform).ok_or_else(|| {
        BrowserError::Other(format!("no binary layout mapped for platform {platform}"))
    })?;
    let body = client
        .get(catalog_url)
        .timeout(Duration::from_secs(30))
        .send()
        .await
        .map_err(|e| BrowserError::Other(format!("Chrome for Testing catalog: {e}")))?
        .error_for_status()
        .map_err(|e| BrowserError::Other(format!("Chrome for Testing catalog: {e}")))?
        .text()
        .await
        .map_err(|e| BrowserError::Other(format!("Chrome for Testing catalog: {e}")))?;
    let parsed: LastKnownGood = serde_json::from_str(&body)
        .map_err(|e| BrowserError::Other(format!("Chrome for Testing catalog JSON: {e}")))?;
    let url = parsed
        .channels
        .stable
        .downloads
        .chrome
        .into_iter()
        .find(|a| a.platform == platform)
        .map(|a| a.url)
        .ok_or_else(|| {
            BrowserError::BinaryNotFound(format!(
                "Chrome for Testing Stable has no chrome asset for {platform}."
            ))
        })?;
    Ok(AvailableBuild {
        version: parsed.channels.stable.version,
        platform: platform.to_string(),
        url,
        binary_relative: relative.to_string(),
    })
}

/// Ensures `current/` holds a usable Stable CfT binary at or above the minimum major.
pub async fn ensure_installed(client: &Client, root: &Path) -> Result<BrowserInstall, BrowserError> {
    ensure_installed_from(client, root, LAST_KNOWN_GOOD_URL).await
}

async fn ensure_installed_from(client: &Client, root: &Path, catalog_url: &str) -> Result<BrowserInstall, BrowserError> {
    let _guard = INSTALL_LOCK.lock().await;
    activate_staging_unlocked(root)?;
    if let Some(install) = resolve_install(root) {
        match compat::detect(&install.path) {
            // Unreadable `--version` still launches; the version gate surfaces a repair hint.
            None => return Ok(install),
            Some(v) if v.major >= compat::MIN_TESTED_CHROME_MAJOR => return Ok(install),
            Some(_) => { /* too old — fall through to Stable download */ }
        }
    }
    let available = fetch_stable_build_from(client, catalog_url).await?;
    match decide_update(
        read_manifest(&current_dir(root)).as_ref().map(|m| m.version.as_str()),
        &available.version,
        compat::MIN_TESTED_CHROME_MAJOR,
    ) {
        UpdateDecision::Keep => resolve_install(root).ok_or_else(|| {
            BrowserError::BinaryNotFound("Managed Chrome is missing after install.".into())
        }),
        UpdateDecision::SkipTooOld { available } => Err(BrowserError::BinaryNotFound(format!(
            "Chrome for Testing Stable ({available}) is below the minimum tested major ({}).",
            compat::MIN_TESTED_CHROME_MAJOR
        ))),
        UpdateDecision::NeedInstall | UpdateDecision::Upgrade { .. } => {
            install_build(client, root, &available, true).await
        }
    }
}

/// Downloads and extracts into a fresh per-attempt directory, then moves it to `staging/`; when
/// `activate_now` is true (or current is empty), promotes it to `current/`. Callers hold [`INSTALL_LOCK`].
async fn install_build(
    client: &Client,
    root: &Path,
    build: &AvailableBuild,
    activate_now: bool,
) -> Result<BrowserInstall, BrowserError> {
    std::fs::create_dir_all(root)?;
    remove_abandoned_attempts(root);
    let attempt = root.join(format!("{ATTEMPT_PREFIX}{}", attempt_suffix()));
    let zip_path = attempt.with_extension("zip");
    let result = download_and_stage(client, root, build, &attempt, &zip_path).await;
    let _ = std::fs::remove_file(&zip_path);
    if result.is_err() {
        let _ = std::fs::remove_dir_all(&attempt);
    }
    result?;

    if activate_now || !resolve_binary(root).is_some_and(|p| p.is_file()) {
        promote_staging(root)?;
    }

    resolve_install(root).ok_or_else(|| {
        BrowserError::BinaryNotFound("Managed Chrome install finished but the binary was not found.".into())
    })
}

/// Download/extract leftovers from a run that crashed mid-install start with this prefix inside the root.
const ATTEMPT_PREFIX: &str = "attempt-";

fn attempt_suffix() -> String {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    format!("{}-{nanos}-{n}", std::process::id())
}

fn remove_abandoned_attempts(root: &Path) {
    let Ok(entries) = std::fs::read_dir(root) else { return };
    for entry in entries.flatten() {
        if !entry.file_name().to_string_lossy().starts_with(ATTEMPT_PREFIX) {
            continue;
        }
        let path = entry.path();
        if path.is_dir() {
            let _ = std::fs::remove_dir_all(&path);
        } else {
            let _ = std::fs::remove_file(&path);
        }
    }
}

async fn download_and_stage(
    client: &Client,
    root: &Path,
    build: &AvailableBuild,
    attempt: &Path,
    zip_path: &Path,
) -> Result<(), BrowserError> {
    std::fs::create_dir_all(attempt)?;
    download_file(client, &build.url, zip_path).await?;
    extract_zip(zip_path, attempt)?;

    let bin = attempt.join(&build.binary_relative);
    if !bin.is_file() {
        return Err(BrowserError::BinaryNotFound(format!(
            "Extracted Chrome for Testing is missing {}.",
            build.binary_relative
        )));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = std::fs::metadata(&bin)?.permissions();
        perms.set_mode(perms.mode() | 0o755);
        std::fs::set_permissions(&bin, perms)?;
    }
    clear_macos_quarantine(attempt);

    let manifest = ManagedManifest {
        version: build.version.clone(),
        channel: CHANNEL.to_string(),
        platform: build.platform.clone(),
        binary_relative: build.binary_relative.clone(),
    };
    write_manifest(attempt, &manifest)?;

    let staging = staging_dir(root);
    let _ = std::fs::remove_dir_all(&staging);
    std::fs::rename(attempt, &staging)?;
    Ok(())
}

async fn download_file(client: &Client, url: &str, dest: &Path) -> Result<(), BrowserError> {
    let response = client
        .get(url)
        .timeout(Duration::from_secs(600))
        .send()
        .await
        .map_err(|e| BrowserError::Other(format!("download Chrome for Testing: {e}")))?
        .error_for_status()
        .map_err(|e| BrowserError::Other(format!("download Chrome for Testing: {e}")))?;
    let mut file = File::create(dest)?;
    let bytes = response
        .bytes()
        .await
        .map_err(|e| BrowserError::Other(format!("download Chrome for Testing: {e}")))?;
    file.write_all(&bytes)?;
    file.flush()?;
    Ok(())
}

fn extract_zip(zip_path: &Path, dest: &Path) -> Result<(), BrowserError> {
    let file = File::open(zip_path)?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| BrowserError::Other(format!("Chrome zip: {e}")))?;
    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| BrowserError::Other(format!("Chrome zip entry: {e}")))?;
        let name = entry.name().map_err(|e| BrowserError::Other(format!("Chrome zip entry: {e}")))?.into_owned();
        if name.contains("..") {
            continue;
        }
        let out_path = dest.join(&name);
        if entry.is_dir() || name.ends_with('/') {
            std::fs::create_dir_all(&out_path)?;
            continue;
        }
        if let Some(parent) = out_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        // macOS app bundles depend on symlinks such as `Framework.framework/Versions/Current`; writing
        // them as regular files leaves a bundle that cannot load its framework.
        if entry.unix_mode().is_some_and(is_symlink_mode) {
            let mut target = String::new();
            std::io::Read::read_to_string(&mut entry, &mut target)?;
            if Path::new(&target).is_absolute() || escapes(&name, &target) {
                return Err(BrowserError::Other(format!("Chrome zip symlink {name} points outside the archive")));
            }
            make_symlink(&target, &out_path)?;
            continue;
        }
        let mut out = File::create(&out_path)?;
        copy(&mut entry, &mut out)?;
        #[cfg(unix)]
        if let Some(mode) = entry.unix_mode() {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&out_path, std::fs::Permissions::from_mode(mode & 0o7777))?;
        }
    }
    Ok(())
}

fn is_symlink_mode(mode: u32) -> bool {
    mode & 0o170000 == 0o120000
}

/// True when a relative symlink target climbs above the archive root from the link's own directory.
fn escapes(link_name: &str, target: &str) -> bool {
    let mut depth: i64 = link_name.trim_end_matches('/').split('/').filter(|c| !c.is_empty()).count() as i64 - 1;
    for c in target.split('/') {
        match c {
            "" | "." => {}
            ".." => {
                depth -= 1;
                if depth < 0 {
                    return true;
                }
            }
            _ => depth += 1,
        }
    }
    false
}

#[cfg(unix)]
fn make_symlink(target: &str, link: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(target, link)
}

#[cfg(not(unix))]
fn make_symlink(target: &str, link: &Path) -> std::io::Result<()> {
    std::fs::write(link, target)
}

fn clear_macos_quarantine(dir: &Path) {
    if !cfg!(target_os = "macos") {
        return;
    }
    let _ = std::process::Command::new("xattr")
        .args(["-dr", "com.apple.quarantine"])
        .arg(dir)
        .status();
}

/// Promotes `staging/` to `current/` (replacing any previous current).
fn promote_staging(root: &Path) -> Result<(), BrowserError> {
    let staging = staging_dir(root);
    let current = current_dir(root);
    if !manifest_path(&staging).is_file() {
        return Err(BrowserError::Other("no staged Chrome for Testing build to activate".into()));
    }
    let backup = root.join("current.bak");
    let _ = std::fs::remove_dir_all(&backup);
    if current.exists() {
        std::fs::rename(&current, &backup)?;
    }
    match std::fs::rename(&staging, &current) {
        Ok(()) => {
            let _ = std::fs::remove_dir_all(&backup);
            Ok(())
        }
        Err(e) => {
            if backup.exists() && !current.exists() {
                let _ = std::fs::rename(&backup, &current);
            }
            Err(BrowserError::Io(e))
        }
    }
}

/// If staging has a complete newer install, promote it. Safe to call when browsers are idle.
pub async fn activate_staging_if_ready(root: &Path) -> Result<bool, BrowserError> {
    let _guard = INSTALL_LOCK.lock().await;
    activate_staging_unlocked(root)
}

fn activate_staging_unlocked(root: &Path) -> Result<bool, BrowserError> {
    let staging = staging_dir(root);
    let Some(staged) = read_manifest(&staging) else {
        return Ok(false);
    };
    let current_ver = read_manifest(&current_dir(root)).map(|m| m.version);
    match decide_update(
        current_ver.as_deref(),
        &staged.version,
        compat::MIN_TESTED_CHROME_MAJOR,
    ) {
        UpdateDecision::NeedInstall | UpdateDecision::Upgrade { .. } => {
            promote_staging(root)?;
            Ok(true)
        }
        UpdateDecision::Keep | UpdateDecision::SkipTooOld { .. } => Ok(false),
    }
}

/// Background: check Stable CfT, download into staging, promote only when `browsers_idle`.
pub async fn check_and_stage_update(
    client: &Client,
    root: &Path,
    browsers_idle: bool,
) -> Result<UpdateDecision, BrowserError> {
    let _guard = INSTALL_LOCK.lock().await;
    let available = fetch_stable_build(client).await?;
    let installed = read_manifest(&current_dir(root)).map(|m| m.version);
    let decision = decide_update(
        installed.as_deref(),
        &available.version,
        compat::MIN_TESTED_CHROME_MAJOR,
    );
    match &decision {
        UpdateDecision::Keep | UpdateDecision::SkipTooOld { .. } => Ok(decision),
        UpdateDecision::NeedInstall => {
            install_build(client, root, &available, true).await?;
            Ok(decision)
        }
        UpdateDecision::Upgrade { to, .. } => {
            let staging_ver = read_manifest(&staging_dir(root)).map(|m| m.version);
            if staging_ver.as_deref() != Some(to.as_str()) {
                install_build(client, root, &available, false).await?;
            }
            if browsers_idle {
                let _ = activate_staging_unlocked(root)?;
            }
            Ok(decision)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn binary_relative_paths_match_cft_layout() {
        assert_eq!(binary_relative("linux64"), Some("chrome-linux64/chrome"));
        assert_eq!(
            binary_relative("mac-arm64"),
            Some("chrome-mac-arm64/Google Chrome for Testing.app/Contents/MacOS/Google Chrome for Testing")
        );
        assert!(binary_relative("win64").is_none());
    }

    #[test]
    fn resolve_binary_reads_manifest_path() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("managed-chrome");
        let current = current_dir(&root);
        let rel = "chrome-linux64/chrome";
        let bin = current.join(rel);
        fs::create_dir_all(bin.parent().unwrap()).unwrap();
        fs::write(&bin, b"#!/bin/sh\necho hi\n").unwrap();
        write_manifest(
            &current,
            &ManagedManifest {
                version: "158.0.8127.107".into(),
                channel: CHANNEL.into(),
                platform: "linux64".into(),
                binary_relative: rel.into(),
            },
        )
        .unwrap();
        assert_eq!(resolve_binary(&root).as_deref(), Some(bin.as_path()));
        let install = resolve_install(&root).unwrap();
        assert_eq!(install.kind, BrowserKind::Managed);
        assert!(!install.from_override);
    }

    #[test]
    fn update_decision_matrix() {
        assert_eq!(
            decide_update(None, "158.0.8127.107", 140),
            UpdateDecision::NeedInstall
        );
        assert_eq!(
            decide_update(Some("158.0.8127.107"), "158.0.8127.107", 140),
            UpdateDecision::Keep
        );
        assert_eq!(
            decide_update(Some("157.0.1.2"), "158.0.8127.107", 140),
            UpdateDecision::Upgrade {
                from: "157.0.1.2".into(),
                to: "158.0.8127.107".into()
            }
        );
        assert_eq!(
            decide_update(Some("158.0.8127.107"), "120.0.1.2", 140),
            UpdateDecision::SkipTooOld {
                available: "120.0.1.2".into()
            }
        );
        assert_eq!(
            decide_update(Some("158.0.9000.0"), "158.0.8127.107", 140),
            UpdateDecision::Keep
        );
    }

    #[tokio::test]
    async fn promote_staging_replaces_current() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("managed-chrome");
        let staging = staging_dir(&root);
        let current = current_dir(&root);
        fs::create_dir_all(staging.join("chrome-linux64")).unwrap();
        fs::write(staging.join("chrome-linux64/chrome"), b"new").unwrap();
        write_manifest(
            &staging,
            &ManagedManifest {
                version: "158.0.1.1".into(),
                channel: CHANNEL.into(),
                platform: "linux64".into(),
                binary_relative: "chrome-linux64/chrome".into(),
            },
        )
        .unwrap();
        fs::create_dir_all(current.join("chrome-linux64")).unwrap();
        fs::write(current.join("chrome-linux64/chrome"), b"old").unwrap();
        write_manifest(
            &current,
            &ManagedManifest {
                version: "157.0.1.1".into(),
                channel: CHANNEL.into(),
                platform: "linux64".into(),
                binary_relative: "chrome-linux64/chrome".into(),
            },
        )
        .unwrap();
        assert!(activate_staging_if_ready(&root).await.unwrap());
        assert_eq!(read_manifest(&current_dir(&root)).unwrap().version, "158.0.1.1");
        assert_eq!(fs::read(current_dir(&root).join("chrome-linux64/chrome")).unwrap(), b"new");
        assert!(!staging_dir(&root).exists());
    }

    fn zip_bytes(build: impl FnOnce(&mut zip::ZipWriter<&mut std::io::Cursor<Vec<u8>>>)) -> Vec<u8> {
        let mut buf = std::io::Cursor::new(Vec::new());
        {
            let mut z = zip::ZipWriter::new(&mut buf);
            build(&mut z);
            z.finish().unwrap();
        }
        buf.into_inner()
    }

    fn file_opts() -> zip::write::SimpleFileOptions {
        zip::write::SimpleFileOptions::default().unix_permissions(0o755)
    }

    #[test]
    fn symlink_escape_detection() {
        assert!(!escapes("A.framework/Versions/Current", "158.0.1.1"));
        assert!(!escapes("A.framework/Resources", "Versions/Current/Resources"));
        assert!(!escapes("a/b/link", "../c"));
        assert!(escapes("link", "../outside"));
        assert!(escapes("a/link", "../../outside"));
    }

    #[cfg(unix)]
    #[test]
    fn extract_zip_preserves_symlinks() {
        let bytes = zip_bytes(|z| {
            z.add_directory("A.framework/Versions/158.0.1.1/", file_opts()).unwrap();
            z.start_file("A.framework/Versions/158.0.1.1/A", file_opts()).unwrap();
            z.write_all(b"framework").unwrap();
            z.add_symlink("A.framework/Versions/Current", "158.0.1.1", file_opts()).unwrap();
            z.add_symlink("A.framework/A", "Versions/Current/A", file_opts()).unwrap();
        });
        let dir = tempfile::tempdir().unwrap();
        let zip_path = dir.path().join("c.zip");
        fs::write(&zip_path, bytes).unwrap();
        let out = dir.path().join("out");
        extract_zip(&zip_path, &out).unwrap();
        let current = out.join("A.framework/Versions/Current");
        assert!(fs::symlink_metadata(&current).unwrap().file_type().is_symlink());
        assert_eq!(fs::read_link(&current).unwrap(), PathBuf::from("158.0.1.1"));
        assert_eq!(fs::read(out.join("A.framework/A")).unwrap(), b"framework");
    }

    #[cfg(unix)]
    #[test]
    fn extract_zip_rejects_symlinks_leaving_the_archive() {
        let bytes = zip_bytes(|z| {
            z.add_symlink("evil", "/etc/passwd", file_opts()).unwrap();
        });
        let dir = tempfile::tempdir().unwrap();
        let zip_path = dir.path().join("c.zip");
        fs::write(&zip_path, bytes).unwrap();
        assert!(extract_zip(&zip_path, &dir.path().join("out")).is_err());
    }

    /// First launch: the startup installer, Scout Start and View on X all find no `current/` at once.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn concurrent_first_installs_share_one_download() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let Some(platform) = platform_id() else { return };
        let relative = binary_relative(platform).unwrap();
        let zip = Arc::new(zip_bytes(|z| {
            z.start_file(relative, file_opts()).unwrap();
            z.write_all(b"#!/bin/sh\necho 'Google Chrome for Testing 158.0.8127.107'\n").unwrap();
            for i in 0..50 {
                z.start_file(format!("pad/f{i}.bin"), file_opts()).unwrap();
                z.write_all(&vec![i as u8; 32 * 1024]).unwrap();
            }
        }));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let catalog = serde_json::json!({
            "channels": { "Stable": { "version": "158.0.8127.107", "downloads": { "chrome": [
                { "platform": platform, "url": format!("http://127.0.0.1:{port}/chrome.zip") }
            ] } } }
        })
        .to_string();
        let downloads = Arc::new(AtomicUsize::new(0));
        let counter = downloads.clone();
        tokio::spawn(async move {
            loop {
                let (mut sock, _) = listener.accept().await.unwrap();
                let (zip, catalog, counter) = (zip.clone(), catalog.clone(), counter.clone());
                tokio::spawn(async move {
                    let mut req = [0u8; 4096];
                    let n = sock.read(&mut req).await.unwrap_or(0);
                    let body: Vec<u8> = if String::from_utf8_lossy(&req[..n]).starts_with("GET /chrome.zip") {
                        counter.fetch_add(1, Ordering::SeqCst);
                        tokio::time::sleep(Duration::from_millis(200)).await;
                        zip.to_vec()
                    } else {
                        catalog.into_bytes()
                    };
                    let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                    let _ = sock.write_all(head.as_bytes()).await;
                    let _ = sock.write_all(&body).await;
                });
            }
        });

        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("managed-chrome");
        let client = Client::new();
        let url = format!("http://127.0.0.1:{port}/catalog.json");
        let (a, b, c) = tokio::join!(
            ensure_installed_from(&client, &root, &url),
            ensure_installed_from(&client, &root, &url),
            ensure_installed_from(&client, &root, &url),
        );
        let expected = current_dir(&root).join(relative);
        for r in [a, b, c] {
            assert_eq!(r.unwrap().path, expected);
        }
        assert_eq!(downloads.load(Ordering::SeqCst), 1, "later callers reuse the finished current/");
        let leftovers: Vec<String> = fs::read_dir(&root)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n != "current")
            .collect();
        assert!(leftovers.is_empty(), "no staging or attempt leftovers: {leftovers:?}");
    }
}
