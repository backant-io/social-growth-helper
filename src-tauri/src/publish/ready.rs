use crate::browser::service::{BrowserService, X_HOME_URL};
use crate::state::AppState;
use tauri::AppHandle;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PublishSurface {
    Publish,
    Scout,
    Visible,
}

pub async fn can_open_x(browser: &BrowserService) -> bool {
    browser.is_running().await && browser.navigate(X_HOME_URL).await.is_ok()
}

pub fn pick_surface(publish_ok: bool, scout_ok: bool, visible_ok: bool) -> Option<PublishSurface> {
    if publish_ok {
        Some(PublishSurface::Publish)
    } else if scout_ok {
        Some(PublishSurface::Scout)
    } else if visible_ok {
        Some(PublishSurface::Visible)
    } else {
        None
    }
}

pub async fn repair_publish_profile(state: &AppState) {
    let _ = state.publish_browser.close().await;
    crate::browser::launcher::force_reclaim_profile_owners(&state.paths.publish_browser_profile_dir).await;
    crate::browser::profile_net::clear_transient_site_data(&state.paths.publish_browser_profile_dir);
    let scout_cookies = state.paths.scout_browser_profile_dir.join("Default/Network/Cookies");
    let src = if scout_cookies.is_file() {
        &state.paths.scout_browser_profile_dir
    } else {
        &state.paths.browser_profile_dir
    };
    crate::browser::profile_net::force_copy_cookies(src, &state.paths.publish_browser_profile_dir);
}

pub async fn choose_surface(handle: &AppHandle, state: &AppState) -> Result<PublishSurface, String> {
    crate::commands::ensure_publish_browser_ready(state).await.map_err(|e| e.to_string())?;
    if can_open_x(&state.publish_browser).await {
        return Ok(PublishSurface::Publish);
    }
    log::warn!("publish: x-publish Chrome cannot open {X_HOME_URL}; repairing profile from the working Scout/login seed");
    repair_publish_profile(state).await;
    crate::commands::ensure_publish_browser_ready(state).await.map_err(|e| e.to_string())?;
    if can_open_x(&state.publish_browser).await {
        return Ok(PublishSurface::Publish);
    }
    if let Err(e) = crate::commands::ensure_scout_browser_ready(state).await {
        log::warn!("publish: scout browser not ready for fallback ({e})");
    }
    match state.scout_browser.export_cookies().await {
        Ok(cookies) if !cookies.is_empty() => {
            if let Err(e) = state.publish_browser.import_cookies(&cookies).await {
                log::warn!("publish: could not import Scout cookies into x-publish ({e})");
            } else if can_open_x(&state.publish_browser).await {
                return Ok(PublishSurface::Publish);
            }
        }
        Ok(_) => {}
        Err(e) => log::warn!("publish: could not export Scout cookies ({e})"),
    }
    let scout_ok = can_open_x(&state.scout_browser).await;
    if scout_ok {
        log::warn!("publish: falling back to the working x-scout Chrome");
        return Ok(PublishSurface::Scout);
    }
    if let Err(e) = crate::commands::ensure_x_browser_open(handle, state).await {
        log::warn!("publish: visible X window not ready for fallback ({e})");
    }
    let visible_ok = can_open_x(&state.browser).await;
    pick_surface(false, false, visible_ok).ok_or_else(|| "navigation failed: net::ERR_INVALID_RESPONSE".into())
}

pub fn browser_for(state: &AppState, surface: PublishSurface) -> &BrowserService {
    match surface {
        PublishSurface::Publish => &state.publish_browser,
        PublishSurface::Scout => &state.scout_browser,
        PublishSurface::Visible => &state.browser,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pick_surface_prefers_publish_then_scout_then_visible() {
        assert_eq!(pick_surface(true, true, true), Some(PublishSurface::Publish));
        assert_eq!(pick_surface(false, true, true), Some(PublishSurface::Scout));
        assert_eq!(pick_surface(false, false, true), Some(PublishSurface::Visible));
        assert_eq!(pick_surface(false, false, false), None);
    }
}
