use crate::local_x::LocalX;
use crate::model::Model;
use crate::parts::Part;
use serde_json::{json, Value};
use social_growth_helper_lib::browser::x_login::NEED_X_LOGIN;
use social_growth_helper_lib::browser::BrowserDriver;
use social_growth_helper_lib::phase3::Phase3;
use social_growth_helper_lib::secrets::{MemoryBackend, Platform, SecretsService};
use social_growth_helper_lib::state::{AppPaths, AppState};
use social_growth_helper_lib::{onboarding, publish, scout, storage, with_commands};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tauri::ipc::{CallbackFn, InvokeBody, InvokeError, InvokeResponse};
use tauri::test::{mock_context, noop_assets};
use tauri::webview::InvokeRequest;
use tauri::{Manager, WebviewWindow, WebviewWindowBuilder, Wry};

pub const NOT_BUILT: i32 = 3;
const PATIENCE: Duration = Duration::from_secs(90);
const LIMIT: Duration = Duration::from_secs(600);

pub fn data_dir(home: &Path) -> PathBuf {
    home.join("data")
}

pub fn run(home: &Path, part: &Part) {
    let x = Arc::new(LocalX::start());
    let app = with_commands(tauri::Builder::default()).build(mock_context(noop_assets())).expect("the app starts");
    let paths = AppPaths::under(data_dir(home));
    std::fs::create_dir_all(&paths.data_dir).expect("the data folder");
    let (db, _) = storage::open(&paths.db_path, &paths.backup_dir).expect("a new database");
    let profile = storage::repo::ensure_default_profile(&db, &paths.browser_profile_dir.display().to_string()).expect("a profile");
    scout::repo::ensure_default_rubric(&db, &profile).expect("a rubric");
    let mut state = AppState::new(paths, db, profile);
    state.secrets = Arc::new(SecretsService::with_backend(Box::new(MemoryBackend::new()), Platform::current(), false));
    app.manage(state);
    let p3 = Phase3::new(false);
    p3.set_completion(Arc::new(Model { x: x.clone() }));
    app.manage(p3);
    publish::commands::spawn_worker(app.handle());
    let window = WebviewWindowBuilder::new(&app, "e2e", Default::default()).visible(false).focused(false).incognito(true).build().expect("a hidden window");
    let desk = Desk { x, window, home: home.to_path_buf() };
    tauri::async_runtime::block_on(async {
        desk.prepare().await;
        tokio::time::timeout(LIMIT, (part.run)(desk)).await.expect("the part ends in time");
    });
    std::process::exit(0);
}

pub struct Desk {
    pub x: Arc<LocalX>,
    pub home: PathBuf,
    window: WebviewWindow<Wry>,
}

pub async fn seen<T, F: Future<Output = Option<T>>>(mut look: impl FnMut() -> F) -> Option<T> {
    let mut clock = tokio::time::interval(Duration::from_millis(100));
    let search = async {
        loop {
            clock.tick().await;
            if let Some(found) = look().await {
                return found;
            }
        }
    };
    tokio::time::timeout(PATIENCE, search).await.ok()
}

pub async fn until<T, F: Future<Output = Option<T>>>(what: &str, look: impl FnMut() -> F) -> T {
    seen(look).await.unwrap_or_else(|| panic!("not seen in {} s: {what}", PATIENCE.as_secs()))
}

pub async fn place(page: &dyn BrowserDriver, testid: &str) -> Option<(f64, f64)> {
    let js = format!("(() => {{ const e = document.querySelector('[data-testid=\"{testid}\"]:not([aria-disabled=true])'); if (!e) return null; const r = e.getBoundingClientRect(); return [r.left + r.width / 2, r.top + r.height / 2]; }})()");
    let at = page.eval_json(&js).await.ok()?;
    Some((at[0].as_f64()?, at[1].as_f64()?))
}

pub fn not_built(why: &str) -> ! {
    println!("{why}");
    std::process::exit(NOT_BUILT)
}

impl Desk {
    pub fn state(&self) -> tauri::State<'_, AppState> {
        self.window.state::<AppState>()
    }

    pub fn handle(&self) -> &tauri::AppHandle {
        self.window.app_handle()
    }

    pub async fn try_call(&self, cmd: &str, args: Value) -> Result<Value, String> {
        let (tx, rx) = tokio::sync::oneshot::channel();
        let request = InvokeRequest {
            cmd: cmd.into(),
            callback: CallbackFn(0),
            error: CallbackFn(1),
            url: "tauri://localhost".parse().expect("the address of the app"),
            body: InvokeBody::Json(args),
            headers: Default::default(),
            invoke_key: self.handle().invoke_key().to_string(),
        };
        let view = AsRef::<tauri::Webview<Wry>>::as_ref(&self.window).clone();
        view.on_message(request, Box::new(move |_, _, answer, _, _| drop(tx.send(answer))));
        match rx.await.expect("the command answers") {
            InvokeResponse::Ok(body) => Ok(body.deserialize().expect("the answer is JSON")),
            InvokeResponse::Err(InvokeError(why)) => Err(why.as_str().map_or_else(|| why.to_string(), str::to_string)),
        }
    }

    pub async fn call(&self, cmd: &str, args: Value) -> Value {
        self.try_call(cmd, args).await.unwrap_or_else(|why| panic!("{cmd}: {why}"))
    }

    pub async fn call_if_built(&self, cmd: &str, args: Value) -> Value {
        match self.try_call(cmd, args).await {
            Err(why) if why == format!("Command {cmd} not found") => not_built(&why),
            answer => answer.unwrap_or_else(|why| panic!("{cmd}: {why}")),
        }
    }

    async fn prepare(&self) {
        let chrome = self.x.chrome(&self.home);
        self.call("set_browser_path", json!({ "path": chrome })).await;
        self.call("set_notifications", json!({ "settings": { "enabled": false, "scout_done": false, "publish_done": false, "publish_failed": false, "attention": false } })).await;
        self.call("acknowledge_rules", json!({ "version": onboarding::NOTICE_VERSION, "confirmed": true })).await;
    }

    pub async fn log_in(&self) {
        let refused = self.try_call("browser_launch_x", json!({})).await.expect_err("no login exists");
        assert_eq!(refused, NEED_X_LOGIN);
        let state = self.state();
        let button = until("the login button", || async { place(&*state.browser.lock().await, "LoginForm_Login_Button").await }).await;
        state.browser.lock().await.click_point(button.0, button.1).await.expect("the click on Log in");
        until("the home page after the login", || async { state.browser.lock().await.current_url().await.ok().filter(|url| url.ends_with("/home")) }).await;
        self.call("browser_close", json!({})).await;
        assert_eq!(self.call("browser_info", json!({})).await["x_logged_in"], true, "the login stays after the window is closed");
    }
}
