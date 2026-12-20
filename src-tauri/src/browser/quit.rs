use super::launcher::{
    clear_record, clear_stale_profile_locks, find_processes_for_profile,
    is_system_default_chrome_profile, process_command_line,
};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

fn signal_pid(pid: u32, sig: &str) {
    if let Err(e) = Command::new("kill")
        .args([sig, &pid.to_string()])
        .stderr(Stdio::null())
        .status()
    {
        log::warn!("quit: could not signal Chrome pid {pid}: {e}");
    }
}

fn pid_gone(pid: u32, within: Duration) -> bool {
    let deadline = Instant::now() + within;
    while Instant::now() < deadline {
        if process_command_line(pid).is_none() {
            return true;
        }
        std::thread::yield_now();
    }
    process_command_line(pid).is_none()
}

fn close_profile_owners(profile_dir: &Path) {
    if is_system_default_chrome_profile(profile_dir) {
        log::warn!(
            "quit: refusing to close Chrome on the system profile {}",
            profile_dir.display()
        );
        return;
    }
    for (pid, _) in find_processes_for_profile(profile_dir) {
        signal_pid(pid, "-TERM");
        if !pid_gone(pid, Duration::from_secs(2)) {
            signal_pid(pid, "-KILL");
            pid_gone(pid, Duration::from_secs(1));
        }
    }
    clear_record(profile_dir);
    clear_stale_profile_locks(profile_dir);
}

pub fn close_app_owned_profiles_now(profile_dirs: &[&PathBuf]) {
    log::info!("closing X browser on quit");
    for dir in profile_dirs {
        close_profile_owners(dir);
    }
}

pub async fn close_app_owned_profiles(profile_dirs: &[&PathBuf]) {
    log::info!("closing X browser on quit");
    for dir in profile_dirs {
        if is_system_default_chrome_profile(dir) {
            log::warn!(
                "quit: refusing to close Chrome on the system profile {}",
                dir.display()
            );
            continue;
        }
        super::launcher::force_reclaim_profile_owners(dir).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Child;

    fn spawn_marker(profile: &Path) -> Child {
        Command::new("sh")
            .args([
                "-c",
                "read _",
                "chrome-test-marker",
                &format!("--user-data-dir={}", profile.display()),
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("marker process")
    }

    fn wait_until_owns(child: &Child, profile: &Path) {
        let marker = format!("--user-data-dir={}", profile.display());
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            if process_command_line(child.id())
                .map(|cmd| cmd.contains(&marker))
                .unwrap_or(false)
            {
                return;
            }
            std::thread::yield_now();
        }
        panic!(
            "marker process for {} never showed --user-data-dir",
            profile.display()
        );
    }

    fn assert_exited(child: &mut Child, msg: &str) {
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            if child.try_wait().expect("try_wait").is_some() {
                return;
            }
            std::thread::yield_now();
        }
        let _ = child.kill();
        let _ = child.wait();
        panic!("{msg}");
    }

    #[test]
    fn quit_closes_every_managed_profile_and_leaves_personal_chrome() {
        let dir = tempfile::tempdir().unwrap();
        let default = dir.path().join("x-default");
        let scout = dir.path().join("x-scout");
        let publish = dir.path().join("x-publish");
        let personal = dir.path().join("personal-chrome");
        for profile in [&default, &scout, &publish, &personal] {
            std::fs::create_dir_all(profile).unwrap();
        }
        let mut default_child = spawn_marker(&default);
        let mut scout_child = spawn_marker(&scout);
        let mut publish_child = spawn_marker(&publish);
        let mut personal_child = spawn_marker(&personal);
        wait_until_owns(&default_child, &default);
        wait_until_owns(&scout_child, &scout);
        wait_until_owns(&publish_child, &publish);
        wait_until_owns(&personal_child, &personal);

        close_app_owned_profiles_now(&[&default, &scout, &publish]);

        assert_exited(&mut default_child, "x-default must close on quit");
        assert_exited(&mut scout_child, "x-scout must close on quit");
        assert_exited(&mut publish_child, "x-publish must close on quit");
        assert!(
            personal_child.try_wait().unwrap().is_none(),
            "personal Chrome must stay open"
        );
        personal_child.kill().unwrap();
        let _ = personal_child.wait();
    }

    #[test]
    fn quit_refuses_the_system_chrome_profile() {
        let Some(system) = super::super::launcher::system_default_chrome_user_data_dir() else {
            return;
        };
        let mut other = Command::new("sleep").arg("30").spawn().unwrap();
        close_profile_owners(&system);
        assert!(
            other.try_wait().unwrap().is_none(),
            "refusing the system profile must not kill unrelated processes"
        );
        other.kill().unwrap();
        let _ = other.wait();
    }

    #[tokio::test]
    async fn async_quit_closes_managed_profiles_and_leaves_personal_chrome() {
        let dir = tempfile::tempdir().unwrap();
        let default = dir.path().join("x-default");
        let personal = dir.path().join("personal-chrome");
        std::fs::create_dir_all(&default).unwrap();
        std::fs::create_dir_all(&personal).unwrap();
        let mut default_child = spawn_marker(&default);
        let mut personal_child = spawn_marker(&personal);
        wait_until_owns(&default_child, &default);
        wait_until_owns(&personal_child, &personal);

        close_app_owned_profiles(&[&default]).await;

        assert_exited(&mut default_child, "x-default must close on async quit");
        assert!(
            personal_child.try_wait().unwrap().is_none(),
            "personal Chrome must stay open"
        );
        personal_child.kill().unwrap();
        let _ = personal_child.wait();
    }
}
