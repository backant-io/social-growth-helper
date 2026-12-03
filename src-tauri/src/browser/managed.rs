//! App-owned Chrome for Testing (CfT) install under the app data directory.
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

pub async fn fetch_stable_build(client: &Client) -> Result<AvailableBuild, BrowserError> {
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
        .get(LAST_KNOWN_GOOD_URL)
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
    activate_staging_if_ready(root)?;
    if let Some(install) = resolve_install(root) {
        match compat::detect(&install.path) {
            // Unreadable `--version` still launches; the version gate surfaces a repair hint.
            None => return Ok(install),
            Some(v) if v.major >= compat::MIN_TESTED_CHROME_MAJOR => return Ok(install),
            Some(_) => { /* too old — fall through to Stable download */ }
        }
    }
    let available = fetch_stable_build(client).await?;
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

/// Downloads into staging; when `activate_now` is true (or current is empty), promotes to current.
pub async fn install_build(
    client: &Client,
    root: &Path,
    build: &AvailableBuild,
    activate_now: bool,
) -> Result<BrowserInstall, BrowserError> {
    std::fs::create_dir_all(root)?;
    let staging = staging_dir(root);
    let _ = std::fs::remove_dir_all(&staging);
    std::fs::create_dir_all(&staging)?;

    let zip_path = root.join(format!("chrome-{}.zip", build.version));
    download_file(client, &build.url, &zip_path).await?;
    extract_zip(&zip_path, &staging)?;
    let _ = std::fs::remove_file(&zip_path);

    let bin = staging.join(&build.binary_relative);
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
    clear_macos_quarantine(&staging);

    let manifest = ManagedManifest {
        version: build.version.clone(),
        channel: CHANNEL.to_string(),
        platform: build.platform.clone(),
        binary_relative: build.binary_relative.clone(),
    };
    write_manifest(&staging, &manifest)?;

    let current = current_dir(root);
    if activate_now || !resolve_binary(root).is_some_and(|p| p.is_file()) {
        promote_staging(root)?;
    }

    resolve_install(root).ok_or_else(|| {
        let _ = current;
        BrowserError::BinaryNotFound("Managed Chrome install finished but the binary was not found.".into())
    })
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
        let name = entry.name().to_string();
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
        let mut out = File::create(&out_path)?;
        copy(&mut entry, &mut out)?;
        #[cfg(unix)]
        if let Some(mode) = entry.unix_mode() {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&out_path, std::fs::Permissions::from_mode(mode))?;
        }
    }
    Ok(())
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
pub fn promote_staging(root: &Path) -> Result<(), BrowserError> {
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
pub fn activate_staging_if_ready(root: &Path) -> Result<bool, BrowserError> {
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
                let _ = activate_staging_if_ready(root)?;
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

    #[test]
    fn promote_staging_replaces_current() {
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
        assert!(activate_staging_if_ready(&root).unwrap());
        assert_eq!(read_manifest(&current_dir(&root)).unwrap().version, "158.0.1.1");
        assert_eq!(fs::read(current_dir(&root).join("chrome-linux64/chrome")).unwrap(), b"new");
        assert!(!staging_dir(&root).exists());
    }
}
