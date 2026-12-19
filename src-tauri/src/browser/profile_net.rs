use std::path::Path;

const NETWORK_STATE: &[&str] = &[
    "Default/Cache",
    "Default/Code Cache",
    "Default/GPUCache",
    "Default/Network/Network Persistent State",
    "Default/Network/Reporting and NEL",
    "Default/Network/TransportSecurity",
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

pub fn clear_http_cache(profile_dir: &Path) {
    for rel in NETWORK_STATE {
        let path = profile_dir.join(rel);
        let outcome = if path.is_dir() {
            std::fs::remove_dir_all(&path)
        } else if path.is_file() {
            std::fs::remove_file(&path)
        } else {
            Ok(())
        };
        if let Err(e) = outcome {
            log::warn!("clearing HTTP cache {}: {e}", path.display());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clear_http_cache_keeps_cookies() {
        let dir = tempfile::tempdir().unwrap();
        let cookies = dir.path().join("Default/Network/Cookies");
        std::fs::create_dir_all(cookies.parent().unwrap()).unwrap();
        std::fs::write(&cookies, b"cookie-db").unwrap();
        std::fs::write(dir.path().join("Default/Network/Network Persistent State"), b"alt-svc").unwrap();
        std::fs::create_dir_all(dir.path().join("Default/Cache")).unwrap();
        std::fs::write(dir.path().join("Default/Cache/data"), b"x").unwrap();
        clear_http_cache(dir.path());
        assert!(cookies.is_file());
        assert!(!dir.path().join("Default/Network/Network Persistent State").exists());
        assert!(!dir.path().join("Default/Cache").exists());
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
