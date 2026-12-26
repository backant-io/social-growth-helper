use reqwest::Client;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader};
use std::net::SocketAddr;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

const CHROME: &str = "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome";

pub struct LocalX {
    port: u16,
    client: Client,
    _server: Child,
}

impl LocalX {
    pub fn start() -> Self {
        let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../e2e/x.mjs");
        let mut server = Command::new("node").arg(script).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().expect("node starts the copy of X");
        let mut line = String::new();
        BufReader::new(server.stdout.take().expect("the output of the copy")).read_line(&mut line).expect("the port of the copy");
        let port = line.trim().parse().expect("the port is a number");
        let client = Client::builder().no_proxy().danger_accept_invalid_certs(true).resolve("x.com", SocketAddr::from(([127, 0, 0, 1], port))).timeout(Duration::from_secs(60)).build().expect("a client for the copy");
        Self { port, client, _server: server }
    }

    pub fn chrome(&self, dir: &Path) -> PathBuf {
        assert!(Path::new(CHROME).is_file(), "the e2e tests need Google Chrome in {CHROME}");
        let port = self.port;
        let path = dir.join("chrome-to-local-x");
        let script = format!(
            "#!/bin/sh\nexec '{CHROME}' --headless=new --use-mock-keychain --ignore-certificate-errors --disable-background-networking --disable-updater-scheduler \
             --disable-features=MacAppCodeSignClone \
             '--host-resolver-rules=MAP x.com 127.0.0.1:{port}, MAP *.x.com 127.0.0.1:{port}, MAP *.twimg.com 127.0.0.1:{port}, MAP * ~NOTFOUND, EXCLUDE 127.0.0.1' \"$@\"\n"
        );
        std::fs::write(&path, script).expect("the start script of Chrome");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("the script can run");
        path
    }

    fn url(&self, path: &str) -> String {
        format!("https://x.com:{}{path}", self.port)
    }

    pub async fn state(&self) -> Value {
        self.client.get(self.url("/__test/state")).send().await.expect("the copy answers").json().await.expect("the state is JSON")
    }

    pub async fn set(&self, change: Value) -> Value {
        self.client.post(self.url("/__test/set")).json(&change).send().await.expect("the copy answers").json().await.expect("the state is JSON")
    }

    pub async fn fault(&self, name: &str, value: Value) {
        self.set(json!({ "faults": { name: value } })).await;
    }

    pub async fn clicks(&self, what: &str) -> usize {
        self.state().await["clicks"].as_array().expect("a list of clicks").iter().filter(|c| c["what"] == what).count()
    }

    pub async fn opened(&self, path: &str) -> u64 {
        self.state().await["opened"][path].as_u64().unwrap_or(0)
    }

    pub async fn clicks_since(&self, what: &str) -> Vec<Value> {
        since(&self.state().await, |c| c["what"] == what)
    }

    pub async fn posts_and_clicks(&self, text: &str) -> (Vec<Value>, Vec<Value>) {
        let state = self.state().await;
        let posts = state["sent"].as_array().expect("a list").iter().filter(|p| p["text"] == text).cloned().collect();
        (posts, since(&state, |c| c["what"] == "send" && c["text"] == text))
    }

    pub async fn sent_one_time(&self, text: &str) -> Value {
        let (posts, clicks) = self.posts_and_clicks(text).await;
        assert_eq!((posts.len(), clicks.len()), (1, 1), "posts, and clicks from the click on Post to the end, for {text:?}: {posts:?} {clicks:?}");
        posts[0].clone()
    }
}

fn since(state: &Value, first: impl Fn(&Value) -> bool) -> Vec<Value> {
    state["clicks"].as_array().expect("a list of clicks").iter().skip_while(|c| !first(c)).cloned().collect()
}
