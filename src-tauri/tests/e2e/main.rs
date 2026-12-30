#[cfg(target_os = "macos")]
mod data;
#[cfg(target_os = "macos")]
mod desk;
#[cfg(target_os = "macos")]
mod faults;
#[cfg(target_os = "macos")]
mod local_x;
#[cfg(target_os = "macos")]
mod model;
#[cfg(target_os = "macos")]
mod parts;
#[cfg(target_os = "macos")]
mod read;
#[cfg(target_os = "macos")]
mod runner;
#[cfg(target_os = "macos")]
mod send;

fn main() {
    #[cfg(target_os = "macos")]
    runner::main();
    #[cfg(not(target_os = "macos"))]
    println!("e2e: NOT RUN. These tests need macOS, because a Tauri app has no window server on this machine.");
}
