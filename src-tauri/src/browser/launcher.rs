//! Clean Chrome launch (BRW-01), loopback port allocation (SEC-03) and stale-process reclaim (BRW-16).

use super::{BrowserError, ChromeLaunchConfig};
use serde::{Deserialize, Serialize};
use std::io;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::time::Duration;

/// Flag prefixes that must never appear on the Chrome command line. Their absence keeps
/// `navigator.webdriver` naturally false and the fingerprint untouched.
pub const FORBIDDEN_FLAGS: &[&str] = &[
    "--enable-automation",
    "--headless",
    "--disable-blink-features",
    "--disable-web-security",
    "--user-agent",
    "--no-sandbox",
];

pub fn allocate_loopback_port() -> Result<u16, BrowserError> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    Ok(listener.local_addr()?.port())
}

/// Personal Google Chrome's default user-data directory (everyday browsing). The app must never
/// launch against this path or clear its Singleton* locks — that would seize Pavel's personal Chrome.
pub fn system_default_chrome_user_data_dir() -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        dirs::home_dir().map(|h| h.join("Library/Application Support/Google/Chrome"))
    }
    #[cfg(target_os = "linux")]
    {
        dirs::home_dir()
            .map(|h| h.join(".config/google-chrome"))
            .or_else(|| dirs::config_dir().map(|c| c.join("google-chrome")))
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        None
    }
}

fn paths_overlap(a: &Path, b: &Path) -> bool {
    a == b || a.starts_with(b) || b.starts_with(a)
}

/// True when `profile_dir` is (or lives under) the system Chrome default profile — forbidden for the app.
pub fn is_system_default_chrome_profile(profile_dir: &Path) -> bool {
    let Some(system) = system_default_chrome_user_data_dir() else {
        return false;
    };
    let profile = std::fs::canonicalize(profile_dir).unwrap_or_else(|_| profile_dir.to_path_buf());
    let system = std::fs::canonicalize(&system).unwrap_or(system);
    paths_overlap(&profile, &system)
}

/// Creates the app-owned profile directory, returns an absolute path, and refuses the system Chrome default.
pub fn prepare_app_profile_dir(profile_dir: &Path) -> Result<PathBuf, BrowserError> {
    if is_system_default_chrome_profile(profile_dir) {
        return Err(BrowserError::Other(format!(
            "Refusing to use the system Chrome profile ({}) — Social Growth Helper keeps a separate managed profile.",
            profile_dir.display()
        )));
    }
    std::fs::create_dir_all(profile_dir)?;
    let abs = if profile_dir.is_absolute() {
        profile_dir.to_path_buf()
    } else {
        std::env::current_dir()?.join(profile_dir)
    };
    let canonical = std::fs::canonicalize(&abs).unwrap_or(abs);
    if is_system_default_chrome_profile(&canonical) {
        return Err(BrowserError::Other(format!(
            "Refusing to use the system Chrome profile ({}) — Social Growth Helper keeps a separate managed profile.",
            canonical.display()
        )));
    }
    Ok(canonical)
}

pub fn build_chrome_args(cfg: &ChromeLaunchConfig, debug_port: u16) -> Vec<String> {
    // --user-data-dir first so Chrome binds the ProcessSingleton to the app profile before any other flag.
    if cfg.invisible {
        return vec![
            format!("--user-data-dir={}", cfg.profile_dir.display()),
            "--profile-directory=Default".to_string(),
            "--headless=new".to_string(),
            "--hide-scrollbars".to_string(),
            "--mute-audio".to_string(),
            format!("--remote-debugging-port={debug_port}"),
            "--remote-debugging-address=127.0.0.1".to_string(),
            "--no-first-run".to_string(),
            "--no-default-browser-check".to_string(),
            format!("--window-size={},{}", cfg.width, cfg.height),
            // x.com answers 403 to the `HeadlessChrome` user agent, so the driver applies a clean one before
            // navigating to `start_url`.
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

/// Handle to a spawned Chrome process.
///
/// On macOS:
/// - Visible `--app` windows are started through Launch Services (`open -n -a … --args`) so
///   WindowServer registers Chrome and physical keyboard input reaches the login window.
///   Direct `posix_spawn` of the binary leaves Chrome unregistered; clicks work, typing does not.
/// - Headless / invisible instances still use `posix_spawnp` with TCC responsibility disclaimed
///   (`responsibility_spawnattrs_setdisclaim`), so macOS attributes Chrome's own bundle/TCC checks
///   (such as App Management `kTCCServiceSystemPolicyAppBundles`) to Chrome instead of this app.
#[cfg(target_os = "macos")]
pub struct SpawnedChrome {
    pid: libc::pid_t,
    status: Option<ExitStatus>,
    /// `true` when Chrome was started via Launch Services and is not our `waitpid` child.
    adopted: bool,
}

#[cfg(not(target_os = "macos"))]
pub struct SpawnedChrome(std::process::Child);

#[cfg(target_os = "macos")]
impl SpawnedChrome {
    pub fn id(&self) -> u32 {
        self.pid as u32
    }

    fn process_alive(&self) -> bool {
        process_command_line(self.pid as u32).is_some()
    }

    pub fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        use std::os::unix::process::ExitStatusExt;

        if let Some(status) = self.status {
            return Ok(Some(status));
        }
        if self.adopted {
            if self.process_alive() {
                return Ok(None);
            }
            let status = ExitStatus::from_raw(0);
            self.status = Some(status);
            return Ok(Some(status));
        }
        let mut raw: libc::c_int = 0;
        loop {
            let rc = unsafe { libc::waitpid(self.pid, &mut raw, libc::WNOHANG) };
            if rc == 0 {
                return Ok(None);
            }
            if rc == self.pid {
                let status = ExitStatus::from_raw(raw);
                self.status = Some(status);
                return Ok(Some(status));
            }
            let err = io::Error::last_os_error();
            if err.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            // Not our child any more (reparented / already reaped): fall back to liveness.
            if err.raw_os_error() == Some(libc::ECHILD) {
                if self.process_alive() {
                    return Ok(None);
                }
                let status = ExitStatus::from_raw(0);
                self.status = Some(status);
                return Ok(Some(status));
            }
            return Err(err);
        }
    }

    pub fn kill(&mut self) -> io::Result<()> {
        if self.status.is_some() {
            return Ok(());
        }
        let rc = unsafe { libc::kill(self.pid, libc::SIGKILL) };
        if rc == 0 {
            return Ok(());
        }
        let err = io::Error::last_os_error();
        if err.raw_os_error() == Some(libc::ESRCH) {
            return Ok(());
        }
        Err(err)
    }

    pub fn wait(&mut self) -> io::Result<ExitStatus> {
        use std::os::unix::process::ExitStatusExt;

        if let Some(status) = self.status {
            return Ok(status);
        }
        if self.adopted {
            loop {
                if let Some(status) = self.try_wait()? {
                    return Ok(status);
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        }
        let mut raw: libc::c_int = 0;
        loop {
            let rc = unsafe { libc::waitpid(self.pid, &mut raw, 0) };
            if rc == self.pid {
                let status = ExitStatus::from_raw(raw);
                self.status = Some(status);
                return Ok(status);
            }
            let err = io::Error::last_os_error();
            if err.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            if err.raw_os_error() == Some(libc::ECHILD) {
                loop {
                    if let Some(status) = self.try_wait()? {
                        return Ok(status);
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
            return Err(err);
        }
    }
}

#[cfg(not(target_os = "macos"))]
impl SpawnedChrome {
    pub fn id(&self) -> u32 {
        self.0.id()
    }

    pub fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        self.0.try_wait()
    }

    pub fn kill(&mut self) -> io::Result<()> {
        self.0.kill()
    }

    pub fn wait(&mut self) -> io::Result<ExitStatus> {
        self.0.wait()
    }
}

/// `.app` bundle containing a `…/Contents/MacOS/…` binary, if any.
pub fn app_bundle_from_binary(binary: &Path) -> Option<PathBuf> {
    let s = binary.to_string_lossy();
    let idx = s.find(".app/Contents/MacOS/")?;
    Some(PathBuf::from(format!("{}{}", &s[..idx], ".app")))
}

#[cfg(target_os = "macos")]
mod macos {
    use super::SpawnedChrome;
    use crate::browser::BrowserError;
    use std::ffi::{CString, OsStr};
    use std::io;
    use std::os::unix::ffi::OsStrExt;
    use std::path::Path;
    use std::process::{Command, Stdio};
    use std::time::Duration;

    struct SpawnAttr(libc::posix_spawnattr_t);

    impl SpawnAttr {
        fn new() -> io::Result<Self> {
            let mut raw: libc::posix_spawnattr_t = std::ptr::null_mut();
            let rc = unsafe { libc::posix_spawnattr_init(&mut raw) };
            if rc != 0 {
                return Err(io::Error::from_raw_os_error(rc));
            }
            Ok(Self(raw))
        }

        fn as_mut_ptr(&mut self) -> *mut libc::posix_spawnattr_t {
            &mut self.0
        }

        fn as_ptr(&self) -> *const libc::posix_spawnattr_t {
            &self.0
        }
    }

    impl Drop for SpawnAttr {
        fn drop(&mut self) {
            unsafe {
                libc::posix_spawnattr_destroy(&mut self.0);
            }
        }
    }

    struct FileActions(libc::posix_spawn_file_actions_t);

    impl FileActions {
        fn new() -> io::Result<Self> {
            let mut raw: libc::posix_spawn_file_actions_t = std::ptr::null_mut();
            let rc = unsafe { libc::posix_spawn_file_actions_init(&mut raw) };
            if rc != 0 {
                return Err(io::Error::from_raw_os_error(rc));
            }
            Ok(Self(raw))
        }

        fn as_mut_ptr(&mut self) -> *mut libc::posix_spawn_file_actions_t {
            &mut self.0
        }

        fn as_ptr(&self) -> *const libc::posix_spawn_file_actions_t {
            &self.0
        }
    }

    impl Drop for FileActions {
        fn drop(&mut self) {
            unsafe {
                libc::posix_spawn_file_actions_destroy(&mut self.0);
            }
        }
    }

    fn os_to_cstring(s: &OsStr) -> io::Result<CString> {
        CString::new(s.as_bytes()).map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "argument contains interior NUL"))
    }

    pub(super) fn disclaim_responsibility(attr: *mut libc::posix_spawnattr_t) -> Result<(), String> {
        type DisclaimFn = unsafe extern "C" fn(*mut libc::posix_spawnattr_t, libc::c_int) -> libc::c_int;
        let sym = unsafe { libc::dlsym(libc::RTLD_DEFAULT, c"responsibility_spawnattrs_setdisclaim".as_ptr()) };
        if sym.is_null() {
            return Err("responsibility_spawnattrs_setdisclaim symbol not found".to_string());
        }
        let f: DisclaimFn = unsafe { std::mem::transmute(sym) };
        let rc = unsafe { f(attr, 1) };
        if rc != 0 {
            return Err(format!("responsibility_spawnattrs_setdisclaim failed with status {rc}"));
        }
        Ok(())
    }

    pub(super) fn spawn_disclaimed(program: &Path, args: &[String]) -> io::Result<SpawnedChrome> {
        let c_program = os_to_cstring(program.as_os_str())?;
        let mut argv: Vec<CString> = Vec::with_capacity(args.len() + 1);
        argv.push(c_program.clone());
        for arg in args {
            argv.push(os_to_cstring(OsStr::new(arg))?);
        }
        let argv_ptrs: Vec<*mut libc::c_char> = argv
            .iter()
            .map(|s| s.as_ptr() as *mut libc::c_char)
            .chain(std::iter::once(std::ptr::null_mut()))
            .collect();

        let envp: Vec<CString> = std::env::vars_os()
            .filter_map(|(k, v)| {
                let mut entry = Vec::with_capacity(k.len() + 1 + v.len());
                entry.extend_from_slice(k.as_bytes());
                entry.push(b'=');
                entry.extend_from_slice(v.as_bytes());
                CString::new(entry).ok()
            })
            .collect();
        let envp_ptrs: Vec<*mut libc::c_char> = envp
            .iter()
            .map(|s| s.as_ptr() as *mut libc::c_char)
            .chain(std::iter::once(std::ptr::null_mut()))
            .collect();

        let mut attr = SpawnAttr::new()?;
        let flags = (libc::POSIX_SPAWN_CLOEXEC_DEFAULT | libc::POSIX_SPAWN_SETSIGDEF | libc::POSIX_SPAWN_SETSIGMASK) as libc::c_short;
        let rc = unsafe { libc::posix_spawnattr_setflags(attr.as_mut_ptr(), flags) };
        if rc != 0 {
            return Err(io::Error::from_raw_os_error(rc));
        }

        let mut empty_mask: libc::sigset_t = 0;
        unsafe { libc::sigemptyset(&mut empty_mask) };
        let rc = unsafe { libc::posix_spawnattr_setsigmask(attr.as_mut_ptr(), &empty_mask) };
        if rc != 0 {
            return Err(io::Error::from_raw_os_error(rc));
        }

        let mut sigdef: libc::sigset_t = 0;
        unsafe {
            libc::sigemptyset(&mut sigdef);
            libc::sigaddset(&mut sigdef, libc::SIGPIPE);
        }
        let rc = unsafe { libc::posix_spawnattr_setsigdefault(attr.as_mut_ptr(), &sigdef) };
        if rc != 0 {
            return Err(io::Error::from_raw_os_error(rc));
        }

        if let Err(err) = disclaim_responsibility(attr.as_mut_ptr()) {
            log::warn!("unable to disclaim macOS TCC responsibility for Chrome: {err}");
        }

        let mut actions = FileActions::new()?;
        for (fd, oflag) in [(0, libc::O_RDONLY), (1, libc::O_WRONLY), (2, libc::O_WRONLY)] {
            let rc = unsafe {
                libc::posix_spawn_file_actions_addopen(actions.as_mut_ptr(), fd, c"/dev/null".as_ptr(), oflag, 0)
            };
            if rc != 0 {
                return Err(io::Error::from_raw_os_error(rc));
            }
        }

        let mut pid: libc::pid_t = 0;
        let rc = unsafe {
            libc::posix_spawnp(
                &mut pid,
                c_program.as_ptr(),
                actions.as_ptr(),
                attr.as_ptr(),
                argv_ptrs.as_ptr(),
                envp_ptrs.as_ptr(),
            )
        };
        if rc != 0 {
            return Err(io::Error::from_raw_os_error(rc));
        }
        Ok(SpawnedChrome { pid, status: None, adopted: false })
    }

    /// PID of a running Chrome whose command line matches this profile and debug port.
    pub(super) fn find_pid_for_profile(profile_dir: &Path, debug_port: u16) -> Option<u32> {
        let marker = format!("--user-data-dir={}", profile_dir.display());
        let port = format!("--remote-debugging-port={debug_port}");
        let out = Command::new("ps")
            .args(["-axww", "-o", "pid=,command="])
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        String::from_utf8_lossy(&out.stdout).lines().find_map(|line| {
            let line = line.trim();
            let (pid_s, cmd) = line.split_once(char::is_whitespace)?;
            if cmd.contains(&marker) && cmd.contains(&port) {
                pid_s.parse().ok()
            } else {
                None
            }
        })
    }

    /// Visible Chrome must go through Launch Services so WindowServer routes keyboard input.
    /// Never attach that process to a controlling TTY (tmux/agent shells steal OS keys).
    pub(super) fn spawn_via_launch_services(
        bundle: &Path,
        args: &[String],
        profile_dir: &Path,
        debug_port: u16,
    ) -> Result<SpawnedChrome, BrowserError> {
        let status = Command::new("open")
            .arg("-n")
            .arg("-a")
            .arg(bundle)
            .arg("--args")
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map_err(|e| BrowserError::Other(format!("Launch Services open failed: {e}")))?;
        if !status.success() {
            return Err(BrowserError::Other(format!(
                "Launch Services open exited with {status} for {}",
                bundle.display()
            )));
        }

        let deadline = std::time::Instant::now() + Duration::from_secs(20);
        while std::time::Instant::now() < deadline {
            if let Some(pid) = find_pid_for_profile(profile_dir, debug_port) {
                return Ok(SpawnedChrome {
                    pid: pid as libc::pid_t,
                    status: None,
                    adopted: true,
                });
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        Err(BrowserError::Timeout(
            "Chrome did not appear after Launch Services open".into(),
        ))
    }

    /// Bring a Chrome pid to the front so physical keyboard reaches its window after a direct spawn.
    pub(super) fn activate_process(pid: u32) {
        let script = format!(
            "tell application \"System Events\" to set frontmost of (first process whose unix id is {pid}) to true"
        );
        let _ = Command::new("osascript")
            .args(["-e", &script])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

/// Spawns genuine Chrome with zero automation flags against an app-owned `--user-data-dir` only.
pub fn spawn_clean_chrome(cfg: &ChromeLaunchConfig, debug_port: u16) -> Result<SpawnedChrome, BrowserError> {
    let profile_dir = prepare_app_profile_dir(&cfg.profile_dir)?;
    let mut cfg = cfg.clone();
    cfg.profile_dir = profile_dir;
    let args = build_chrome_args(&cfg, debug_port);
    #[cfg(target_os = "macos")]
    {
        // Interactive login / Scout window: Launch Services so keyboard focus works.
        // When personal Chrome is already open, `open -n` sometimes never yields a process on our
        // profile (args swallowed by the existing com.google.Chrome instance) → fall back to a
        // direct disclaimed spawn that always respects --user-data-dir, then activate for typing.
        // Headless keep posix_spawn (no WindowServer keyboard needed).
        if !cfg.invisible {
            if let Some(bundle) = app_bundle_from_binary(&cfg.binary_path) {
                match macos::spawn_via_launch_services(&bundle, &args, &cfg.profile_dir, debug_port) {
                    Ok(child) => return Ok(child),
                    Err(e) => {
                        log::warn!(
                            "Launch Services did not start managed Chrome on {} ({e}); spawning the binary directly so personal Chrome cannot share locks",
                            cfg.profile_dir.display()
                        );
                        let child = macos::spawn_disclaimed(&cfg.binary_path, &args)?;
                        macos::activate_process(child.id());
                        return Ok(child);
                    }
                }
            }
            log::warn!(
                "Chrome binary {} is not inside an .app bundle; falling back to direct spawn (macOS keyboard input may fail)",
                cfg.binary_path.display()
            );
        }
        Ok(macos::spawn_disclaimed(&cfg.binary_path, &args)?)
    }
    #[cfg(not(target_os = "macos"))]
    {
        Ok(SpawnedChrome(
            Command::new(&cfg.binary_path)
                .args(args)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()?,
        ))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct StaleRecord {
    pub pid: u32,
    pub port: u16,
    pub profile_dir: String,
}

/// Sibling file next to the profile directory; it never lives inside Chrome's own profile.
pub fn record_path(profile_dir: &Path) -> PathBuf {
    let name = profile_dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "profile".into());
    profile_dir.with_file_name(format!("{name}.chrome.json"))
}

pub fn write_record(rec: &StaleRecord) -> Result<(), BrowserError> {
    let path = record_path(Path::new(&rec.profile_dir));
    if let Some(p) = path.parent() {
        std::fs::create_dir_all(p)?;
    }
    std::fs::write(path, serde_json::to_vec(rec).expect("record serializes"))?;
    Ok(())
}

pub fn read_record(profile_dir: &Path) -> Option<StaleRecord> {
    serde_json::from_slice(&std::fs::read(record_path(profile_dir)).ok()?).ok()
}

pub fn clear_record(profile_dir: &Path) {
    let _ = std::fs::remove_file(record_path(profile_dir));
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReclaimOutcome {
    NothingToReclaim,
    ClosedGracefully,
    Killed,
}

#[cfg(unix)]
pub fn process_command_line(pid: u32) -> Option<String> {
    let out = Command::new("ps")
        .args(["-ww", "-p", &pid.to_string(), "-o", "state=,command="])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&out.stdout);
    let (state, cmd) = s.trim().split_once(char::is_whitespace)?;
    if state.starts_with('Z') {
        return None;
    }
    let cmd = cmd.trim();
    (!cmd.is_empty()).then(|| cmd.to_string())
}

#[cfg(not(unix))]
pub fn process_command_line(_pid: u32) -> Option<String> {
    None
}

#[cfg(unix)]
fn signal(pid: u32, sig: &str) {
    let _ = Command::new("kill").args([sig, &pid.to_string()]).stderr(Stdio::null()).status();
}

#[cfg(not(unix))]
fn signal(_pid: u32, _sig: &str) {}

async fn wait_for_exit(pid: u32, within: Duration) -> bool {
    let deadline = tokio::time::Instant::now() + within;
    while tokio::time::Instant::now() < deadline {
        if process_command_line(pid).is_none() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(150)).await;
    }
    process_command_line(pid).is_none()
}

/// Whether `cmd` looks like a Chrome/Chromium process started with this exact `--user-data-dir`.
/// Requires a path boundary after the marker so `…/x-default` does not match `…/x-default-extra`.
pub fn command_owns_profile(cmd: &str, profile_dir: &Path) -> bool {
    let marker = format!("--user-data-dir={}", profile_dir.display());
    for (idx, _) in cmd.match_indices(&marker) {
        let after = &cmd[idx + marker.len()..];
        if after.is_empty() || after.starts_with(|c: char| c.is_whitespace()) {
            return true;
        }
    }
    false
}

/// Parses `--remote-debugging-port=N` from a Chrome command line.
pub fn debug_port_from_command(cmd: &str) -> Option<u16> {
    let key = "--remote-debugging-port=";
    let rest = cmd.split(key).nth(1)?;
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse().ok().filter(|p| *p > 0)
}

/// Live processes whose argv includes this profile's `--user-data-dir`, with an optional debug port.
pub fn find_processes_for_profile(profile_dir: &Path) -> Vec<(u32, Option<u16>)> {
    #[cfg(unix)]
    {
        let out = match Command::new("ps").args(["-axww", "-o", "pid=,command="]).output() {
            Ok(o) if o.status.success() => o,
            _ => return Vec::new(),
        };
        let mut found = Vec::new();
        for line in String::from_utf8_lossy(&out.stdout).lines() {
            let line = line.trim();
            let Some((pid_s, cmd)) = line.split_once(char::is_whitespace) else { continue };
            let cmd = cmd.trim();
            if !command_owns_profile(cmd, profile_dir) {
                continue;
            }
            let Ok(pid) = pid_s.parse::<u32>() else { continue };
            found.push((pid, debug_port_from_command(cmd)));
        }
        found
    }
    #[cfg(not(unix))]
    {
        let _ = profile_dir;
        Vec::new()
    }
}

/// Port Chrome wrote into `{profile}/DevToolsActivePort` (first line), when present.
pub fn read_devtools_active_port(profile_dir: &Path) -> Option<u16> {
    let text = std::fs::read_to_string(profile_dir.join("DevToolsActivePort")).ok()?;
    let first = text.lines().next()?.trim();
    first.parse().ok().filter(|p| *p > 0)
}

/// Profile-root lock files Chrome uses to refuse a second process on the same user-data-dir.
pub const PROFILE_LOCK_NAMES: &[&str] = &["SingletonLock", "SingletonCookie", "SingletonSocket"];

/// Removes stale Singleton* locks when **no** live process still owns this profile.
/// Never touches locks while a Chrome with this `--user-data-dir` is running.
/// Never touches the system Chrome default profile (personal browsing).
pub fn clear_stale_profile_locks(profile_dir: &Path) -> usize {
    if is_system_default_chrome_profile(profile_dir) {
        log::warn!(
            "refusing to clear locks under system Chrome profile {}",
            profile_dir.display()
        );
        return 0;
    }
    if !find_processes_for_profile(profile_dir).is_empty() {
        return 0;
    }
    let mut removed = 0;
    for name in PROFILE_LOCK_NAMES {
        let path = profile_dir.join(name);
        if path.exists() && std::fs::remove_file(&path).is_ok() {
            removed += 1;
        }
    }
    removed
}

/// A Chrome that already holds this profile and answers on loopback CDP — attach instead of spawning.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AttachableChrome {
    pub pid: u32,
    pub port: u16,
}

async fn cdp_port_is_alive(port: u16) -> bool {
    matches!(
        super::http::get_json(port, "/json/version", Duration::from_secs(2)).await,
        Ok(v) if v["webSocketDebuggerUrl"].as_str().is_some()
    )
}

/// Finds a live debugging endpoint for a Chrome that already owns `profile_dir`.
/// Prefers the sidecar record, then processes with `--remote-debugging-port`, then `DevToolsActivePort`.
pub async fn discover_attachable_chrome(profile_dir: &Path) -> Option<AttachableChrome> {
    let mut candidates: Vec<(u32, u16)> = Vec::new();

    if let Some(rec) = read_record(profile_dir) {
        let owns = process_command_line(rec.pid)
            .map(|cmd| command_owns_profile(&cmd, profile_dir) || cmd.contains(&rec.profile_dir))
            .unwrap_or(false);
        if owns && rec.port > 0 {
            candidates.push((rec.pid, rec.port));
        }
    }

    for (pid, port) in find_processes_for_profile(profile_dir) {
        if let Some(port) = port {
            if !candidates.iter().any(|(_, p)| *p == port) {
                candidates.push((pid, port));
            }
        }
    }

    if let Some(port) = read_devtools_active_port(profile_dir) {
        if !candidates.iter().any(|(_, p)| *p == port) {
            let pid = find_processes_for_profile(profile_dir)
                .into_iter()
                .find_map(|(pid, p)| if p == Some(port) { Some(pid) } else { None })
                .or_else(|| find_processes_for_profile(profile_dir).into_iter().next().map(|(pid, _)| pid))
                .unwrap_or(0);
            candidates.push((pid, port));
        }
    }

    for (pid, port) in candidates {
        if cdp_port_is_alive(port).await {
            return Some(AttachableChrome { pid, port });
        }
    }
    None
}

/// Adopt an already-running Chrome (CDP attach path) so close/wait still track the process on macOS.
#[cfg(target_os = "macos")]
pub fn adopt_running_chrome(pid: u32) -> Option<SpawnedChrome> {
    if pid == 0 || process_command_line(pid).is_none() {
        return None;
    }
    Some(SpawnedChrome {
        pid: pid as libc::pid_t,
        status: None,
        adopted: true,
    })
}

#[cfg(not(target_os = "macos"))]
pub fn adopt_running_chrome(_pid: u32) -> Option<SpawnedChrome> {
    // Non-macOS `SpawnedChrome` owns a `Child`; we cannot adopt a foreign pid without killing it on Drop.
    None
}

async fn terminate_profile_owner(pid: u32, port: Option<u16>) -> ReclaimOutcome {
    if let Some(port) = port {
        if let Ok(v) = super::http::get_json(port, "/json/version", Duration::from_secs(2)).await {
            if let Some(url) = v["webSocketDebuggerUrl"].as_str() {
                if let Ok(session) = super::cdp::CleanCdpSession::connect(url).await {
                    let _ = session.send("Browser.close", serde_json::json!({}), None).await;
                }
            }
            if wait_for_exit(pid, Duration::from_secs(8)).await {
                return ReclaimOutcome::ClosedGracefully;
            }
        }
    }
    signal(pid, "-TERM");
    if !wait_for_exit(pid, Duration::from_secs(4)).await {
        signal(pid, "-KILL");
        wait_for_exit(pid, Duration::from_secs(2)).await;
    }
    ReclaimOutcome::Killed
}

/// Closes a Chrome left behind by a crashed or force-killed app, but only if the recorded pid still
/// belongs to a process running with this exact `--user-data-dir` (never an unrelated process).
/// Skips reclaim when that process still answers CDP — callers should attach/reuse instead.
/// Never reclaims against the system Chrome default profile.
pub async fn reclaim_stale_chrome(profile_dir: &Path) -> ReclaimOutcome {
    if is_system_default_chrome_profile(profile_dir) {
        return ReclaimOutcome::NothingToReclaim;
    }
    let Some(rec) = read_record(profile_dir) else {
        return ReclaimOutcome::NothingToReclaim;
    };
    let owns = process_command_line(rec.pid)
        .map(|cmd| command_owns_profile(&cmd, profile_dir) || cmd.contains(&rec.profile_dir))
        .unwrap_or(false);
    if !owns {
        clear_record(profile_dir);
        return ReclaimOutcome::NothingToReclaim;
    }

    // Healthy CDP → leave it for attach/reuse (do not close a live managed window).
    if cdp_port_is_alive(rec.port).await {
        return ReclaimOutcome::NothingToReclaim;
    }

    let outcome = terminate_profile_owner(rec.pid, Some(rec.port)).await;
    clear_record(profile_dir);
    outcome
}

/// After attach failed: stop any Chrome still holding this profile **without** a usable CDP endpoint,
/// so a fresh spawn is not blocked by SingletonLock. Never kills a process whose debugging port answers.
/// Never reclaims against the system Chrome default profile.
pub async fn reclaim_unattachable_chrome(profile_dir: &Path) -> ReclaimOutcome {
    if is_system_default_chrome_profile(profile_dir) {
        return ReclaimOutcome::NothingToReclaim;
    }
    let owners = find_processes_for_profile(profile_dir);
    if owners.is_empty() {
        return ReclaimOutcome::NothingToReclaim;
    }
    let mut last = ReclaimOutcome::NothingToReclaim;
    for (pid, port) in owners {
        if let Some(port) = port {
            if cdp_port_is_alive(port).await {
                continue;
            }
        }
        last = terminate_profile_owner(pid, port).await;
    }
    if last != ReclaimOutcome::NothingToReclaim {
        clear_record(profile_dir);
    }
    last
}

/// Last resort after CDP attach failed: terminate every process still holding this profile, even if
/// `/json/version` answers (empty target list / stuck login window that refused `createTarget`).
/// Never reclaims against the system Chrome default profile.
pub async fn force_reclaim_profile_owners(profile_dir: &Path) -> ReclaimOutcome {
    if is_system_default_chrome_profile(profile_dir) {
        return ReclaimOutcome::NothingToReclaim;
    }
    let owners = find_processes_for_profile(profile_dir);
    if owners.is_empty() {
        clear_record(profile_dir);
        return ReclaimOutcome::NothingToReclaim;
    }
    let mut last = ReclaimOutcome::NothingToReclaim;
    for (pid, port) in owners {
        last = terminate_profile_owner(pid, port).await;
    }
    clear_record(profile_dir);
    last
}

#[cfg(test)]
mod tests {
    use super::*;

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
    }

    #[test]
    fn prepare_app_profile_refuses_system_default_chrome_dir() {
        let Some(system) = system_default_chrome_user_data_dir() else {
            return;
        };
        let err = prepare_app_profile_dir(&system).unwrap_err();
        assert!(err.to_string().contains("system Chrome profile"), "{err}");
        assert!(is_system_default_chrome_profile(&system));
    }

    #[test]
    fn app_bundle_is_derived_from_macos_chrome_binary() {
        let chrome = Path::new("/Applications/Google Chrome.app/Contents/MacOS/Google Chrome");
        assert_eq!(
            app_bundle_from_binary(chrome).as_deref(),
            Some(Path::new("/Applications/Google Chrome.app"))
        );
        let brave = Path::new("/Applications/Brave Browser.app/Contents/MacOS/Brave Browser");
        assert_eq!(
            app_bundle_from_binary(brave).as_deref(),
            Some(Path::new("/Applications/Brave Browser.app"))
        );
        assert!(app_bundle_from_binary(Path::new("/usr/bin/google-chrome")).is_none());
        assert!(app_bundle_from_binary(Path::new("/opt/managed-chrome/chrome")).is_none());
    }

    #[test]
    fn allocated_port_is_free_and_nonzero() {
        let p = allocate_loopback_port().unwrap();
        assert!(p > 0);
        TcpListener::bind(("127.0.0.1", p)).unwrap();
    }

    #[test]
    fn record_lives_beside_not_inside_the_profile() {
        let p = Path::new("/data/browser-profiles/x-default");
        let r = record_path(p);
        assert_eq!(r, PathBuf::from("/data/browser-profiles/x-default.chrome.json"));
        assert!(!r.starts_with(p));
    }

    #[test]
    fn debug_port_is_parsed_from_chrome_argv() {
        assert_eq!(
            debug_port_from_command("/x/chrome --user-data-dir=/p --remote-debugging-port=56123 --app=https://x.com"),
            Some(56123)
        );
        assert_eq!(debug_port_from_command("/x/chrome --user-data-dir=/p"), None);
        assert_eq!(debug_port_from_command("--remote-debugging-port=0"), None);
    }

    #[test]
    fn profile_ownership_matches_exact_user_data_dir() {
        let p = Path::new("/data/browser-profiles/x-scout");
        assert!(command_owns_profile(
            "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome --user-data-dir=/data/browser-profiles/x-scout --remote-debugging-port=9",
            p
        ));
        assert!(!command_owns_profile(
            "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome --user-data-dir=/data/browser-profiles/x-default --remote-debugging-port=9",
            p
        ));
        // Prefix paths must not collide (`x-scout` vs `x-scout-extra`).
        assert!(!command_owns_profile(
            "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome --user-data-dir=/data/browser-profiles/x-scout-extra --remote-debugging-port=9",
            p
        ));
        assert!(command_owns_profile(
            "/x/chrome --user-data-dir=/data/browser-profiles/x-scout",
            p
        ));
    }

    #[test]
    fn stale_singleton_locks_are_cleared_only_without_a_live_owner() {
        let dir = tempfile::tempdir().unwrap();
        let profile = dir.path().join("x-scout");
        std::fs::create_dir_all(&profile).unwrap();
        for name in PROFILE_LOCK_NAMES {
            std::fs::write(profile.join(name), b"stale").unwrap();
        }
        assert_eq!(clear_stale_profile_locks(&profile), 3);
        for name in PROFILE_LOCK_NAMES {
            assert!(!profile.join(name).exists(), "{name} should be gone");
        }
        // Idempotent when already clean.
        assert_eq!(clear_stale_profile_locks(&profile), 0);
    }

    #[test]
    fn devtools_active_port_reads_first_line() {
        let dir = tempfile::tempdir().unwrap();
        let profile = dir.path().join("x-scout");
        std::fs::create_dir_all(&profile).unwrap();
        std::fs::write(profile.join("DevToolsActivePort"), "45567\n/devtools/browser/abc\n").unwrap();
        assert_eq!(read_devtools_active_port(&profile), Some(45567));
        assert_eq!(read_devtools_active_port(&dir.path().join("missing")), None);
    }

    #[cfg(unix)]
    mod unix {
        use super::*;
        use std::process::Child;

        fn spawn_marker(profile: &Path) -> Child {
            // Use the POSIX `read` builtin with a piped stdin rather than `sleep`: on macOS,
            // `/bin/sh` (bash) tail-call `exec`s a single external command like `sleep 120`,
            // replacing argv and dropping `--user-data-dir=...` before `ps` observes it.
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
                .unwrap()
        }

        #[tokio::test]
        async fn stale_process_owning_the_profile_is_killed() {
            let dir = tempfile::tempdir().unwrap();
            let profile = dir.path().join("x-default");
            std::fs::create_dir_all(&profile).unwrap();
            let mut child = spawn_marker(&profile);
            let marker = format!("--user-data-dir={}", profile.display());
            let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
            while tokio::time::Instant::now() < deadline {
                if process_command_line(child.id())
                    .map(|cmd| cmd.contains(&marker))
                    .unwrap_or(false)
                {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
            write_record(&StaleRecord { pid: child.id(), port: 1, profile_dir: profile.display().to_string() }).unwrap();

            assert_eq!(reclaim_stale_chrome(&profile).await, ReclaimOutcome::Killed);
            let status = tokio::task::spawn_blocking(move || child.wait()).await.unwrap().unwrap();
            assert!(!status.success(), "process was terminated by a signal");
            assert!(read_record(&profile).is_none());
        }

        #[tokio::test]
        async fn unrelated_process_is_left_alone() {
            let dir = tempfile::tempdir().unwrap();
            let profile = dir.path().join("x-default");
            let mut other = Command::new("sleep").arg("30").spawn().unwrap();
            write_record(&StaleRecord { pid: other.id(), port: 1, profile_dir: profile.display().to_string() }).unwrap();

            assert_eq!(reclaim_stale_chrome(&profile).await, ReclaimOutcome::NothingToReclaim);
            assert!(other.try_wait().unwrap().is_none(), "unrelated process must survive");
            assert!(read_record(&profile).is_none(), "stale record is cleared");
            other.kill().unwrap();
            let _ = other.wait();
        }

        #[tokio::test]
        async fn no_record_means_nothing_to_do() {
            let dir = tempfile::tempdir().unwrap();
            assert_eq!(reclaim_stale_chrome(&dir.path().join("p")).await, ReclaimOutcome::NothingToReclaim);
        }

        #[test]
        fn live_profile_owner_keeps_singleton_locks() {
            let dir = tempfile::tempdir().unwrap();
            let profile = dir.path().join("x-scout");
            std::fs::create_dir_all(&profile).unwrap();
            for name in PROFILE_LOCK_NAMES {
                std::fs::write(profile.join(name), b"held").unwrap();
            }
            let mut child = spawn_marker(&profile);
            let marker = format!("--user-data-dir={}", profile.display());
            let deadline = std::time::Instant::now() + Duration::from_secs(2);
            while std::time::Instant::now() < deadline {
                if process_command_line(child.id())
                    .map(|cmd| cmd.contains(&marker))
                    .unwrap_or(false)
                {
                    break;
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            assert_eq!(clear_stale_profile_locks(&profile), 0, "must not remove locks while a process owns the profile");
            assert!(profile.join("SingletonLock").exists());
            child.kill().unwrap();
            let _ = child.wait();
        }

        #[tokio::test]
        async fn healthy_cdp_record_is_left_for_attach_reuse() {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            use tokio::net::TcpListener;

            let dir = tempfile::tempdir().unwrap();
            let profile = dir.path().join("x-scout");
            std::fs::create_dir_all(&profile).unwrap();
            let mut child = spawn_marker(&profile);
            let marker = format!("--user-data-dir={}", profile.display());
            let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
            while tokio::time::Instant::now() < deadline {
                if process_command_line(child.id())
                    .map(|cmd| cmd.contains(&marker))
                    .unwrap_or(false)
                {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(25)).await;
            }

            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let port = listener.local_addr().unwrap().port();
            tokio::spawn(async move {
                loop {
                    let Ok((mut s, _)) = listener.accept().await else { break };
                    let mut b = [0u8; 512];
                    let _ = s.read(&mut b).await;
                    let body = format!(
                        r#"{{"Browser":"Chrome/120","webSocketDebuggerUrl":"ws://127.0.0.1:{port}/devtools/browser/x"}}"#
                    );
                    let resp = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}", body.len());
                    let _ = s.write_all(resp.as_bytes()).await;
                }
            });

            write_record(&StaleRecord {
                pid: child.id(),
                port,
                profile_dir: profile.display().to_string(),
            })
            .unwrap();

            assert_eq!(
                reclaim_stale_chrome(&profile).await,
                ReclaimOutcome::NothingToReclaim,
                "live CDP must not be reclaimed so launch can attach"
            );
            assert!(read_record(&profile).is_some(), "record stays for attach");
            assert!(
                discover_attachable_chrome(&profile).await.is_some(),
                "discover should find the live debugging port"
            );

            child.kill().unwrap();
            let _ = child.wait();
        }
    }

    #[cfg(target_os = "macos")]
    mod macos_tests {
        use super::*;

        #[test]
        fn responsibility_disclaim_succeeds_on_macos() {
            let mut raw: libc::posix_spawnattr_t = std::ptr::null_mut();
            assert_eq!(unsafe { libc::posix_spawnattr_init(&mut raw) }, 0);
            let res = macos::disclaim_responsibility(&mut raw);
            unsafe { libc::posix_spawnattr_destroy(&mut raw) };
            assert!(res.is_ok(), "expected macOS disclaim symbol to succeed: {res:?}");
        }

        #[test]
        fn disclaimed_spawn_passes_args_and_handles_lifecycle() {
            let dir = tempfile::tempdir().unwrap();
            let marker_file = dir.path().join("args.txt");
            let script = format!("printf '%s|%s' \"$1\" \"$2\" > \"{}\"", marker_file.display());
            let mut child = macos::spawn_disclaimed(
                Path::new("/bin/sh"),
                &["-c".into(), script, "arg0".into(), "first".into(), "second".into()],
            )
            .unwrap();
            assert!(child.id() > 0);
            let status = child.wait().unwrap();
            assert!(status.success(), "expected clean exit: {status}");
            assert_eq!(child.try_wait().unwrap(), Some(status), "cached exit status must be idempotent");
            assert_eq!(child.wait().unwrap(), status);
            child.kill().unwrap();
            assert_eq!(std::fs::read_to_string(&marker_file).unwrap(), "first|second");
        }

        #[test]
        fn disclaimed_spawn_try_wait_and_kill_running_process() {
            let mut child = macos::spawn_disclaimed(Path::new("/bin/sleep"), &["30".into()]).unwrap();
            assert!(child.try_wait().unwrap().is_none(), "running process should not have exited yet");
            child.kill().unwrap();
            let status = child.wait().unwrap();
            assert!(!status.success(), "killed process must not report success");
            assert_eq!(child.try_wait().unwrap(), Some(status));
        }

        #[test]
        fn disclaimed_spawn_missing_binary_errors() {
            let err = macos::spawn_disclaimed(Path::new("/definitely/missing/chrome-bin"), &[])
                .err()
                .expect("missing binary should fail");
            assert_eq!(err.kind(), io::ErrorKind::NotFound);
        }
    }
}
