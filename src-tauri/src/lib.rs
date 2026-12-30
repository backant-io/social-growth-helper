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
pub mod inbox;
pub mod lifecycle;
pub mod llm;
pub mod logging;
#[cfg(target_os = "macos")]
mod menu;
pub mod onboarding;
pub mod phase3;
pub mod post_length;
#[cfg(test)]
mod property_tests;
pub mod publish;
pub mod quit;
pub mod replyvoice;
pub mod research;
pub mod scout;
pub mod secrets;
pub mod selectors;
pub mod state;
pub mod storage;
pub mod style;
pub mod today;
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
    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_updater::Builder::new().build());
    // The in-window File/Edit/View/Window/Help bar only exists on Linux and Windows, where it is
    // clutter. macOS keeps its system menu bar, which lives outside the window.
    #[cfg(target_os = "macos")]
    let builder = builder
        .menu(menu::build)
        .on_menu_event(|app, event| menu::handle_event(app, event.id().as_ref()));
    start(builder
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
                if let Err(e) = publish::outcome::recover_interrupted(&db) {
                    log::error!("interrupted publishes were not recovered: {e}");
                }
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
            creator::reminder::spawn(app.handle());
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
            // Scout / View on X / Publish use system Google Chrome (or Chromium/Brave), not CfT.
            // Profiles stay app-owned under browser-profiles/; cookies are not shared with the user's
            // everyday Chrome profile unless they override the binary path in Settings.
            Ok(())
        }));
}

pub fn with_commands(builder: tauri::Builder<tauri::Wry>) -> tauri::Builder<tauri::Wry> {
    builder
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
            llm::accounts::llm_connect_openai_compatible,
            commands::llm_xai_oauth_start,
            commands::llm_xai_oauth_poll,
            commands::llm_health_check_provider,
            llm::accounts::llm_refresh_provider_models,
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
            learning::commands::data_pick_export_file,
            learning::commands::data_pick_import_file,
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
            phase3::llm_task_problem,
            phase3::retention_get,
            phase3::retention_set,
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
            drafts::commands::draft_set_mode,
            drafts::commands::draft_discard,
            drafts::commands::draft_generate,
            drafts::commands::draft_model_options,
            replyvoice::commands::reply_voice_get,
            replyvoice::commands::reply_voice_set_prompt,
            replyvoice::commands::reply_format_set_enabled,
            replyvoice::commands::reply_format_delete,
            replyvoice::commands::reply_formats_fetch,
            research::commands::research_last,
            research::commands::research_run,
            research::commands::research_template,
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
            formats::commands::formats_watch_scan,
            formats::commands::formats_find_viral,
            creator::commands::creator_get_settings,
            creator::commands::creator_save_settings,
            creator::commands::creator_match_formats,
            creator::commands::creator_generate,
            creator::commands::creator_variation,
            creator::commands::creator_assist,
            creator::commands::creator_create_blank,
            creator::commands::creator_drafts,
            creator::commands::creator_edit,
            creator::commands::creator_check_media,
            creator::commands::creator_set_media,
            creator::commands::creator_pick_media_files,
            creator::commands::creator_discard,
            publish::commands::needs_answer,
            publish::commands::publish_is_on_x,
            publish::commands::publish_is_not_on_x,
            creator::commands::creator_publish,
            creator::commands::creator_publish_thread,
            creator::commands::creator_thread_progress,
            creator::commands::creator_stop_thread,
            creator::commands::creator_best_time,
            creator::commands::creator_queue_list,
            creator::commands::creator_queue_add,
            creator::commands::creator_queue_add_thread,
            creator::commands::creator_queue_reschedule,
            creator::commands::creator_saves_list,
            creator::commands::creator_draft_save,
            creator::commands::creator_draft_resume,
            creator::commands::creator_draft_save_delete,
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
            growth::commands::growth_library_candidate,
            growth::commands::growth_what_worked,
            growth::commands::growth_own_post_candidate,
            growth::commands::growth_follow_up,
            today::commands::today_summary,
            today::commands::today_set_goals,
            inbox::commands::inbox_list,
            inbox::commands::inbox_check,
            inbox::commands::inbox_dismiss,
            inbox::commands::inbox_restore,
            auto_dm::commands::auto_dm_get_settings,
            auto_dm::commands::auto_dm_save_settings,
            auto_dm::commands::auto_dm_queue,
            auto_dm::commands::auto_dm_suggest,
            auto_dm::commands::auto_dm_open_x,
            auto_dm::commands::auto_dm_edit,
            auto_dm::commands::auto_dm_discard,
            auto_dm::commands::auto_dm_send,
        ])
}

fn start(builder: tauri::Builder<tauri::Wry>) {
    let app = with_commands(builder)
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
            if let Some(state) = handle.try_state::<AppState>() {
                browser::quit::close_app_owned_profiles_now(&state.paths.managed_browser_profile_dirs());
            }
            log::info!("exiting");
        }
        _ => {}
    });
}
