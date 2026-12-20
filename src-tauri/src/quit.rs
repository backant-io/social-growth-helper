use crate::state::AppState;
use std::sync::atomic::Ordering;
use tauri::{AppHandle, Manager};

pub fn begin_shutdown(app: &AppHandle) {
    let state = app.state::<AppState>();
    if state.quit_approved.swap(true, Ordering::SeqCst) {
        return;
    }
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        let st = handle.state::<AppState>();
        st.browser.shutdown().await;
        st.publish_browser.shutdown().await;
        st.scout_browser.shutdown().await;
        crate::browser::quit::close_app_owned_profiles(&st.paths.managed_browser_profile_dirs())
            .await;
        handle.exit(0);
    });
}
