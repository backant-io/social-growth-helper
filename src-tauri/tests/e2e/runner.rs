use crate::desk;
use crate::parts::{NOT_BUILT_YET, PARTS};
use social_growth_helper_lib::browser::quit::close_app_owned_profiles_now;
use social_growth_helper_lib::state::AppPaths;
use std::collections::VecDeque;
use std::path::Path;
use std::process::Command;
use std::sync::Mutex;
use std::time::Instant;

const PART: &str = "E2E_PART";
const INTERNAL_DISK: &str = "/private/tmp";
const NO_NETWORK: &str = "http://127.0.0.1:9";

pub fn main() {
    if let Ok(name) = std::env::var(PART) {
        let part = PARTS.iter().find(|p| p.name == name).expect("a part with this name");
        let home = std::env::var("HOME").expect("the folder of the part");
        return desk::run(Path::new(&home), part);
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    let wanted: Vec<&str> = args.iter().filter(|a| !a.starts_with('-')).map(String::as_str).collect();
    let names: VecDeque<&str> = PARTS.iter().map(|p| p.name).filter(|n| wanted.is_empty() || wanted.iter().any(|w| n.contains(w))).collect();
    if args.iter().any(|a| a == "--list") {
        names.iter().for_each(|n| println!("{n}: test"));
        return;
    }
    let at_once = std::thread::available_parallelism().map_or(2, |cores| cores.get() / 2).clamp(2, 6);
    let (total, start) = (names.len(), Instant::now());
    let (waiting, failed) = (Mutex::new(names), Mutex::new(vec![]));
    std::thread::scope(|scope| {
        for _ in 0..at_once {
            scope.spawn(|| loop {
                let Some(name) = waiting.lock().unwrap().pop_front() else { return };
                if !passes(name) {
                    failed.lock().unwrap().push(name);
                }
            });
        }
    });
    let failed = failed.into_inner().unwrap();
    println!("e2e: {} of {total} parts passed in {} s", total - failed.len(), start.elapsed().as_secs());
    if !failed.is_empty() {
        println!("e2e: failed: {}", failed.join(", "));
        std::process::exit(1);
    }
}

fn passes(name: &str) -> bool {
    let start = Instant::now();
    let home = tempfile::Builder::new().prefix("sgh-e2e-").tempdir_in(INTERNAL_DISK).expect("a temporary folder");
    let done = Command::new(std::env::current_exe().expect("this program"))
        .env(PART, name)
        .env("HOME", home.path())
        .env("CFFIXED_USER_HOME", home.path())
        .envs(["HTTPS_PROXY", "HTTP_PROXY", "ALL_PROXY"].map(|key| (key, NO_NETWORK)))
        .output()
        .expect("the part starts");
    close_app_owned_profiles_now(&AppPaths::under(desk::data_dir(home.path())).managed_browser_profile_dirs());
    let text = [done.stdout, done.stderr].map(|bytes| String::from_utf8_lossy(&bytes).into_owned()).concat();
    let (passed, word) = match (done.status.code(), NOT_BUILT_YET.contains(&name)) {
        (Some(0), false) => (true, "ok"),
        (Some(0), true) => (false, "FAILED: it is built now, so delete it from NOT_BUILT_YET in parts.rs"),
        (Some(desk::NOT_BUILT), true) => (true, "NOT BUILT YET"),
        (Some(desk::NOT_BUILT), false) => (false, "FAILED: a command is missing"),
        _ => (false, "FAILED"),
    };
    println!("test {name} ... {word} ({} s)", start.elapsed().as_secs());
    if word != "ok" {
        text.lines().for_each(|line| println!("    {line}"));
    }
    passed
}
