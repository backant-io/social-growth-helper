use super::ChromeLaunchConfig;

pub fn build_chrome_args(cfg: &ChromeLaunchConfig, debug_port: u16) -> Vec<String> {
    if cfg.invisible {
        return vec![
            format!("--user-data-dir={}", cfg.profile_dir.display()),
            "--profile-directory=Default".to_string(),
            "--headless=new".to_string(),
            "--disable-quic".to_string(),
            "--hide-scrollbars".to_string(),
            "--mute-audio".to_string(),
            format!("--remote-debugging-port={debug_port}"),
            "--remote-debugging-address=127.0.0.1".to_string(),
            "--no-first-run".to_string(),
            "--no-default-browser-check".to_string(),
            format!("--window-size={},{}", cfg.width, cfg.height),
            "about:blank".to_string(),
        ];
    }
    vec![
        format!("--user-data-dir={}", cfg.profile_dir.display()),
        "--profile-directory=Default".to_string(),
        format!("--app={}", cfg.start_url),
        format!("--remote-debugging-port={debug_port}"),
        "--remote-debugging-address=127.0.0.1".to_string(),
        "--no-first-run".to_string(),
        "--no-default-browser-check".to_string(),
        format!("--window-size={},{}", cfg.width, cfg.height),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::browser::launcher::FORBIDDEN_FLAGS;

    fn cfg() -> ChromeLaunchConfig {
        ChromeLaunchConfig {
            binary_path: "/x/chrome".into(),
            profile_dir: "/data/browser-profiles/x-default".into(),
            start_url: "https://x.com/home".into(),
            width: 1100,
            height: 900,
            invisible: false,
        }
    }

    #[test]
    fn invisible_args_use_new_headless_without_app_window() {
        let args = build_chrome_args(&ChromeLaunchConfig { invisible: true, ..cfg() }, 4242);
        assert!(args.contains(&"--headless=new".to_string()));
        assert!(args.contains(&"--disable-quic".to_string()));
        assert!(args.contains(&"--hide-scrollbars".to_string()));
        assert!(args.contains(&"--mute-audio".to_string()));
        assert!(!args.iter().any(|a| a.starts_with("--app=")));
        assert!(args.contains(&"about:blank".to_string()));
        assert!(!args.iter().any(|a| a.contains("x.com")), "the first request must not carry the headless user agent");
    }

    #[test]
    fn args_are_clean_and_loopback_only() {
        let args = build_chrome_args(&cfg(), 4242);
        for flag in FORBIDDEN_FLAGS {
            assert!(!args.iter().any(|a| a.starts_with(flag)), "forbidden flag {flag} present");
        }
        assert_eq!(args[0], "--user-data-dir=/data/browser-profiles/x-default");
        assert!(args.contains(&"--profile-directory=Default".to_string()));
        assert!(args.contains(&"--app=https://x.com/home".to_string()));
        assert!(args.contains(&"--remote-debugging-port=4242".to_string()));
        assert!(args.contains(&"--remote-debugging-address=127.0.0.1".to_string()));
        assert!(args.contains(&"--no-first-run".to_string()));
        assert!(args.contains(&"--no-default-browser-check".to_string()));
        assert!(!args.iter().any(|a| a == "--disable-quic"));
    }
}
