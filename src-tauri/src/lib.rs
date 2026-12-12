pub mod analytics;
pub mod auto_dm;
pub mod browser;
mod commands;
pub mod activity;
pub mod completion;
pub mod control;
pub mod drafts;
pub mod error;
pub mod learning;
pub mod guard;
pub mod diagnostics;
pub mod layout;
pub mod creator;
pub mod formats;
pub mod growth;
pub mod lifecycle;
pub mod llm;
pub mod logging;
#[cfg(target_os = "macos")]
mod menu;
pub mod onboarding;
pub mod phase3;
pub mod publish;
pub mod replyvoice;
pub mod research;
pub mod scout;
pub mod secrets;
pub mod selectors;
pub mod state;
pub mod storage;
pub mod style;
mod tray;
pub mod util;

use state::{AppPaths, AppState};
use std::sync::atomic::Ordering;
use tauri::{Manager, RunEvent};

fn init_state() -> Result<AppState, Box<dyn std::error::Error>> {
    let paths = AppPaths::resolve();
    std::fs::create_dir_all(&paths.data_dir)?;
    let (db, report) = storage::open(&paths.db_path, &paths.backup_dir)?;
    if !report.applied.is_empty() {
        log::info!("migrated database v{} -> v{}", report.from_version, report.to_version);
    }
    let profile_id = storage::repo::ensure_default_profile(&db, &paths.browser_profile_dir.display().to_string())?;
    Ok(AppState::new(paths, db, profile_id))
}

pub fn run() {
    if let Err(e) = logging::init(&AppPaths::resolve().log_dir) {
        eprintln!("file logging unavailable: {e}");
    }
    log::info!("starting Social Growth Helper {}", env!("CARGO_PKG_VERSION"));
    let builder = tauri::Builder::default().plugin(tauri_plugin_notification::init());
    // The in-window File/Edit/View/Window/Help bar only exists on Linux and Windows, where it is
    // clutter. macOS keeps its system menu bar, which lives outside the window.
    #[cfg(target_os = "macos")]
    let builder = builder
        .menu(|handle| menu::build(handle))
        .on_menu_event(|app, event| menu::handle_event(app, event.id().as_ref()));
    let app = builder
        .setup(|app| {
            #[cfg(not(target_os = "macos"))]
            {
                // Tauri attaches a default menu on every platform; drop it so no bar shows in the window.
                let _ = app.remove_menu();
                for window in app.webview_windows().values() {
                    let _ = window.remove_menu();
                    let _ = window.hide_menu();
                }
            }
            let state = init_state()?;
            let profile_dir = state.paths.browser_profile_dir.clone();
            let publish_profile_dir = state.paths.publish_browser_profile_dir.clone();
            let scout_profile_dir = state.paths.scout_browser_profile_dir.clone();
            let kill_engaged = {
                let db = state.db.lock().unwrap();
                let _ = scout::repo::close_orphans(&db);
                let _ = scout::repo::ensure_default_rubric(&db, &state.profile_id);
                let _ = publish::repo::recover_interrupted(&db);
                phase3::load_kill_state(&db)
            };
            phase3::purge_media(&state.paths.data_dir, phase3::retention_days(&state.db.lock().unwrap()));
            let p3 = phase3::Phase3::new(kill_engaged);
            p3.set_completion(std::sync::Arc::new(llm::phase3_bridge::RouterCompletion::new(state.llm_router.clone(), state.db.clone())));
            app.manage(state);
            app.manage(p3);
            publish::commands::spawn_worker(app.handle());
            analytics::worker::spawn(app.handle());
            growth::worker::spawn(app.handle());
            if let Err(e) = tray::install(app.handle()) {
                log::warn!("tray unavailable: {e}");
            }
            phase3::install_notification_click_handler(app.handle());
            commands::restore_app_window_layout(app.handle());
            // A Chrome left running by a crashed or force-killed previous session is closed before anything else.
            tauri::async_runtime::spawn(async move {
                browser::launcher::reclaim_stale_chrome(&profile_dir).await;
                browser::launcher::reclaim_stale_chrome(&publish_profile_dir).await;
                browser::launcher::reclaim_stale_chrome(&scout_profile_dir).await;
            });
            browser::health::spawn_crash_watcher(app.handle());
            // Download/repair managed Chrome for Testing, then periodically stage Stable updates
            // without swapping the binary under a live Scout/Publish session.
            {
                let handle = app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    let Some(state) = handle.try_state::<AppState>() else { return };
                    let root = state.paths.managed_chrome_dir.clone();
                    let http = state.http.clone();
                    match browser::managed::ensure_installed(&http, &root).await {
                        Ok(install) => log::info!("managed Chrome ready at {}", install.path.display()),
                        Err(e) => log::warn!("managed Chrome install deferred: {e}"),
                    }
                    let mut interval = tokio::time::interval(std::time::Duration::from_secs(6 * 60 * 60));
                    interval.tick().await;
                    loop {
                        interval.tick().await;
                        let Some(state) = handle.try_state::<AppState>() else { break };
                        let idle = !state.browser.is_running().await && !state.publish_browser.is_running().await && !state.scout_browser.is_running().await;
                        match browser::managed::check_and_stage_update(&state.http, &state.paths.managed_chrome_dir, idle).await
                        {
                            Ok(browser::managed::UpdateDecision::Keep) => {}
                            Ok(decision) => log::info!("managed Chrome update check: {decision:?}"),
                            Err(e) => log::warn!("managed Chrome update check failed: {e}"),
                        }
                    }
                });
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_app_info,
            commands::open_external,
            commands::open_post_in_x,
            commands::get_onboarding_status,
            commands::get_rules_notice,
            commands::acknowledge_rules,
            commands::complete_tour,
            commands::get_preferences,
            commands::save_preferences,
            commands::secrets_status,
            commands::browser_info,
            commands::set_browser_path,
            commands::get_scout_visible_browser,
            commands::set_scout_visible_browser,
            commands::browser_launch_x,
            commands::browser_close,
            commands::browser_status,
            commands::browser_focus_x,
            commands::browser_resume,
            commands::browser_abort,
            commands::browser_current_url,
            commands::window_layout_status,
            commands::save_window_layout,
            commands::apply_window_layout,
            commands::reset_window_layout,
            commands::get_diagnostics,
            commands::browser_read_visible_tweets,
            commands::active_jobs,
            commands::quit_app,
            commands::llm_list_providers,
            commands::llm_detect_claude_cli,
            commands::llm_connect_claude_cli,
            commands::llm_connect_grok_web,
            commands::llm_save_api_key_provider,
            commands::llm_xai_oauth_start,
            commands::llm_xai_oauth_poll,
            commands::llm_health_check_provider,
            commands::llm_refresh_provider_models,
            commands::llm_add_custom_model,
            commands::llm_disconnect_provider,
            commands::llm_list_task_routes,
            commands::llm_save_task_route,
            commands::llm_usage_dashboard,
            commands::llm_list_prompts,
            commands::llm_save_prompt_override,
            commands::llm_reset_prompt,
            commands::style_get_active_guide,
            commands::style_list_guide_versions,
            commands::style_save_guide_version,
            commands::style_activate_guide_version,
            commands::style_list_examples,
            commands::style_search_examples,
            commands::style_upsert_example,
            commands::style_delete_example,
            commands::style_parse_pasted_examples,
            commands::style_import_examples_from_browser,
            commands::style_run_bench,
            learning::commands::learning_overview,
            learning::commands::learning_proposed_count,
            learning::commands::learning_reflect,
            learning::commands::learning_reflect_if_due,
            learning::commands::learning_accept,
            learning::commands::learning_reject,
            learning::commands::learning_versions,
            learning::commands::learning_rollback,
            learning::commands::learning_changelog,
            learning::commands::learning_examples,
            learning::commands::learning_remove_example,
            learning::commands::learning_set_min_sample,
            learning::commands::data_default_export_path,
            learning::commands::data_export,
            learning::commands::data_inspect_export,
            learning::commands::data_import,
            learning::commands::data_wipe,
            // Phase 4: analytics & dynamic dashboard
            analytics::commands::analytics_get_dashboard,
            analytics::commands::analytics_list_views,
            analytics::commands::analytics_switch_layout,
            analytics::commands::analytics_save_layout_version,
            analytics::commands::analytics_rename_layout,
            analytics::commands::analytics_duplicate_layout,
            analytics::commands::analytics_delete_layout,
            analytics::commands::analytics_reset_starter_layout,
            analytics::commands::analytics_add_widget,
            analytics::commands::analytics_update_widget,
            analytics::commands::analytics_remove_widget,
            analytics::commands::analytics_update_widget_positions,
            analytics::commands::analytics_preview_widget_spec,
            analytics::commands::analytics_reprompt_widget,
            analytics::commands::analytics_export_widget_csv,
            phase3::get_kill_switch,
            phase3::set_kill_switch,
            phase3::get_notifications,
            phase3::set_notifications,
            phase3::completion_status,
            phase3::retention_get,
            phase3::retention_set,
            phase3::watchlist_get,
            phase3::watchlist_set,
            phase3::activity_list,
            scout::commands::scout_status,
            scout::commands::scout_start,
            scout::commands::scout_stop,
            scout::commands::scout_pause,
            scout::commands::scout_queue,
            scout::commands::scout_dismiss,
            scout::commands::scout_set_threshold,
            drafts::commands::draft_open,
            drafts::commands::draft_get,
            drafts::commands::draft_save_edit,
            drafts::commands::draft_select_variant,
            drafts::commands::draft_set_actions,
            drafts::commands::draft_discard,
            drafts::commands::draft_check,
            drafts::commands::draft_generate,
            drafts::commands::draft_model_options,
            replyvoice::commands::reply_voice_get,
            replyvoice::commands::reply_voice_set_prompt,
            replyvoice::commands::reply_format_set_enabled,
            replyvoice::commands::reply_format_delete,
            replyvoice::commands::reply_formats_fetch,
            research::commands::research_last,
            research::commands::research_run,
            research::commands::research_add_meta,
            research::commands::research_learned,
            research::commands::research_retire_meta,
            research::commands::research_retire_template,
            publish::commands::publish_draft,
            publish::commands::engage_action,
            publish::commands::get_action_state,
            publish::commands::checklist_run,
            publish::commands::checklist_reports,
            publish::commands::get_pacing,
            publish::commands::set_pacing,
            publish::commands::pacing_usage,
            formats::commands::formats_list,
            formats::commands::formats_create,
            formats::commands::formats_update,
            formats::commands::formats_set_status,
            formats::commands::formats_candidates,
            formats::commands::formats_dismiss_candidate,
            formats::commands::formats_extract,
            formats::commands::formats_extract_pending,
            formats::commands::formats_add_post,
            formats::commands::formats_get_thresholds,
            formats::commands::formats_set_thresholds,
            formats::commands::formats_watchlist,
            formats::commands::formats_watch_add,
            formats::commands::formats_watch_remove,
            formats::commands::formats_watch_scan,
            creator::commands::creator_get_settings,
            creator::commands::creator_save_settings,
            creator::commands::creator_match_formats,
            creator::commands::creator_generate,
            creator::commands::creator_variation,
            creator::commands::creator_assist,
            creator::commands::creator_create_blank,
            creator::commands::creator_drafts,
            creator::commands::creator_edit,
            creator::commands::creator_set_media,
            creator::commands::creator_discard,
            creator::commands::creator_reopen,
            creator::commands::creator_publish,
            creator::commands::creator_queue_list,
            creator::commands::creator_queue_add,
            creator::commands::creator_queue_remove,
            creator::commands::creator_queue_reschedule,
            growth::commands::growth_get_settings,
            growth::commands::growth_save_settings,
            growth::commands::growth_first_hour_list,
            growth::commands::growth_first_hour_check,
            growth::commands::growth_first_hour_watch_link,
            growth::commands::growth_first_hour_unwatch,
            growth::commands::growth_first_hour_open_draft,
            growth::commands::growth_first_hour_skip,
            growth::commands::growth_profiles,
            growth::commands::growth_add_niche,
            growth::commands::growth_profile_watch,
            growth::commands::growth_profile_unwatch,
            growth::commands::growth_profile_dismiss,
            growth::commands::growth_profile_follow,
            growth::commands::growth_profile_analysis,
            growth::commands::growth_profile_read,
            growth::commands::growth_profile_post_candidate,
            growth::commands::growth_library_list,
            growth::commands::growth_library_save,
            growth::commands::growth_library_unsave,
            growth::commands::growth_library_search,
            growth::commands::growth_library_picked,
            growth::commands::growth_what_worked,
            growth::commands::growth_own_post_candidate,
            auto_dm::commands::auto_dm_get_settings,
            auto_dm::commands::auto_dm_save_settings,
            auto_dm::commands::auto_dm_queue,
            auto_dm::commands::auto_dm_suggest,
            auto_dm::commands::auto_dm_edit,
            auto_dm::commands::auto_dm_discard,
            auto_dm::commands::auto_dm_send,
        ])
        .build(tauri::generate_context!())
        .expect("error while building Social Growth Helper");

    app.run(|handle, event| match event {
        RunEvent::ExitRequested { api, .. } => {
            if !handle.state::<AppState>().quit_approved.load(Ordering::SeqCst) {
                api.prevent_exit();
                commands::request_quit(handle);
            }
        }
        RunEvent::Exit => {
            // Backstop for signals and abnormal exits: the driver's Drop kills a still-running Chrome.
            log::info!("exiting");
        }
        _ => {}
    });
}
