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
    let (waiting, ended) = (Mutex::new(names), Mutex::new(vec![]));
    std::thread::scope(|scope| {
        for _ in 0..at_once {
            scope.spawn(|| loop {
                let Some(name) = waiting.lock().unwrap().pop_front() else { return };
                let end = run_alone(name);
                ended.lock().unwrap().push((name, end));
            });
        }
    });
    let ended = ended.into_inner().unwrap();
    let of = |end: End| ended.iter().filter(|(_, e)| *e == end).map(|(name, _)| *name).collect::<Vec<_>>();
    let (passed, not_built, failed) = (of(End::Passed), of(End::NotBuilt), of(End::Failed));
    println!("e2e: {total} parts in {} s: {} passed, {} not built yet, {} failed", start.elapsed().as_secs(), passed.len(), not_built.len(), failed.len());
    if passed.len() + not_built.len() != total {
        println!("e2e: failed: {}", failed.join(", "));
        std::process::exit(1);
    }
}

#[derive(Clone, Copy, PartialEq)]
enum End {
    Passed,
    NotBuilt,
    Failed,
}

fn run_alone(name: &str) -> End {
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
    let (end, word) = match (done.status.code(), NOT_BUILT_YET.contains(&name)) {
        (Some(0), false) => (End::Passed, "ok"),
        (Some(0), true) => (End::Failed, "FAILED: it is built now, so delete it from NOT_BUILT_YET in parts.rs"),
        (Some(desk::NOT_BUILT), true) => (End::NotBuilt, "NOT BUILT YET"),
        (Some(desk::NOT_BUILT), false) => (End::Failed, "FAILED: it is not built"),
        _ => (End::Failed, "FAILED"),
    };
    println!("test {name} ... {word} ({} s)", start.elapsed().as_secs());
    if end != End::Passed {
        text.lines().for_each(|line| println!("    {line}"));
    }
    end
}
