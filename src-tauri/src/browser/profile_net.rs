use std::path::Path;

const TRANSIENT_SITE_DATA: &[&str] = &[
    "Default/Cache",
    "Default/Code Cache",
    "Default/GPUCache",
    "Default/Service Worker",
    "Default/Shared Dictionary",
    "Default/Storage",
    "Default/Sessions",
    "Default/Sessions_Encrypted",
    "Default/blob_storage",
    "Default/Network/Network Persistent State",
    "Default/Network/Reporting and NEL",
    "Default/Network/TransportSecurity",
    "Default/Network Persistent State",
    "Default/Reporting and NEL",
    "Default/TransportSecurity",
];

pub fn force_copy_cookies(src_profile: &Path, dst_profile: &Path) {
    let rels = [
        Path::new("Default/Network/Cookies"),
        Path::new("Default/Network/Cookies-journal"),
        Path::new("Default/Network/Cookies-wal"),
        Path::new("Default/Network/Cookies-shm"),
        Path::new("Default/Cookies"),
        Path::new("Default/Cookies-journal"),
        Path::new("Default/Cookies-wal"),
        Path::new("Default/Cookies-shm"),
    ];
    for rel in rels {
        let src = src_profile.join(rel);
        if !src.is_file() {
            continue;
        }
        let dst = dst_profile.join(rel);
        if let Some(dir) = dst.parent() {
            if let Err(e) = std::fs::create_dir_all(dir) {
                log::warn!("cookie seed mkdir {}: {e}", dir.display());
                continue;
            }
        }
        if let Err(e) = std::fs::copy(&src, &dst) {
            log::warn!("cookie seed copy {} -> {}: {e}", src.display(), dst.display());
        }
    }
}

fn remove_profile_paths(profile_dir: &Path, rels: &[&str]) {
    for rel in rels {
        let path = profile_dir.join(rel);
        let outcome = if path.is_dir() {
            std::fs::remove_dir_all(&path)
        } else if path.is_file() {
            std::fs::remove_file(&path)
        } else {
            Ok(())
        };
        if let Err(e) = outcome {
            log::warn!("clearing profile data {}: {e}", path.display());
        }
    }
}

pub fn clear_transient_site_data(profile_dir: &Path) {
    remove_profile_paths(profile_dir, TRANSIENT_SITE_DATA);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clear_transient_site_data_drops_service_worker_and_keeps_login() {
        let dir = tempfile::tempdir().unwrap();
        let cookies = dir.path().join("Default/Network/Cookies");
        let local_storage = dir.path().join("Default/Local Storage/leveldb/CURRENT");
        std::fs::create_dir_all(cookies.parent().unwrap()).unwrap();
        std::fs::create_dir_all(local_storage.parent().unwrap()).unwrap();
        std::fs::write(&cookies, b"cookie-db").unwrap();
        std::fs::write(&local_storage, b"login-storage").unwrap();
        std::fs::create_dir_all(dir.path().join("Default/Service Worker/ScriptCache")).unwrap();
        std::fs::write(dir.path().join("Default/Service Worker/ScriptCache/sw"), b"poison").unwrap();
        std::fs::create_dir_all(dir.path().join("Default/Shared Dictionary/cache")).unwrap();
        std::fs::write(dir.path().join("Default/Shared Dictionary/cache/dict"), b"dict").unwrap();
        std::fs::create_dir_all(dir.path().join("Default/Cache")).unwrap();
        std::fs::write(dir.path().join("Default/Network/Network Persistent State"), b"alt-svc").unwrap();
        clear_transient_site_data(dir.path());
        assert_eq!(std::fs::read(&cookies).unwrap(), b"cookie-db");
        assert_eq!(std::fs::read(&local_storage).unwrap(), b"login-storage");
        assert!(!dir.path().join("Default/Service Worker").exists());
        assert!(!dir.path().join("Default/Shared Dictionary").exists());
        assert!(!dir.path().join("Default/Cache").exists());
        assert!(!dir.path().join("Default/Network/Network Persistent State").exists());
    }

    #[test]
    fn force_copy_cookies_overwrites_destination() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("x-scout");
        let dst = dir.path().join("x-publish");
        std::fs::create_dir_all(src.join("Default/Network")).unwrap();
        std::fs::create_dir_all(dst.join("Default/Network")).unwrap();
        std::fs::write(src.join("Default/Network/Cookies"), b"scout-cookies").unwrap();
        std::fs::write(src.join("Default/Network/Cookies-wal"), b"scout-wal").unwrap();
        std::fs::write(dst.join("Default/Network/Cookies"), b"stale-publish").unwrap();
        force_copy_cookies(&src, &dst);
        assert_eq!(std::fs::read(dst.join("Default/Network/Cookies")).unwrap(), b"scout-cookies");
        assert_eq!(std::fs::read(dst.join("Default/Network/Cookies-wal")).unwrap(), b"scout-wal");
    }
}
