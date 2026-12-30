use std::path::Path;
use tokio::process::Command;

const NO_EXTERNAL_DISKS: &str = r#"(version 1)(allow default)(deny file* (subpath "/Volumes"))"#;

pub fn claude(bin: &Path) -> Command {
    let is_external = |path: &Path| path.canonicalize().is_ok_and(|real| real.starts_with("/Volumes"));
    if !cfg!(target_os = "macos") || is_external(bin) || dirs::home_dir().is_some_and(|home| is_external(&home)) {
        return Command::new(bin);
    }
    let mut command = Command::new("/usr/bin/sandbox-exec");
    command.args(["-p", NO_EXTERNAL_DISKS]).arg(bin);
    command
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    #[tokio::test]
    async fn claude_cannot_read_an_external_disk_so_macos_never_asks_for_it() {
        let list = |folder: &'static str| async move { claude(Path::new("/bin/ls")).arg(folder).output().await.unwrap().status.success() };
        assert!(list("/usr").await);
        assert!(!list("/Volumes").await);
    }
}
