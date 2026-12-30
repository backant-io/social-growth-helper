use crate::desk::Desk;
use crate::read::{scout, sync};
use crate::send::{link, own_post};
use serde_json::{json, Value};
use social_growth_helper_lib::browser::launcher::find_processes_for_profile;
use std::io::Read;
use std::path::{Path, PathBuf};

const KEY: &str = "sk-ant-this-key-stays-here";
const POSTED: &str = "Move your tools before you move your team.";
const EVERYTHING: [&str; 27] = [
    "get_preferences",
    "get_notifications",
    "get_scout_visible_browser",
    "get_pacing",
    "retention_get",
    "scout_queue",
    "reply_voice_get",
    "style_get_active_guide",
    "style_list_guide_versions",
    "style_list_examples",
    "llm_list_task_routes",
    "llm_list_prompts",
    "learning_examples",
    "formats_list",
    "formats_get_thresholds",
    "formats_watchlist",
    "creator_get_settings",
    "creator_queue_list",
    "creator_saves_list",
    "growth_get_settings",
    "growth_library_list",
    "growth_what_worked",
    "growth_first_hour_list",
    "auto_dm_get_settings",
    "auto_dm_queue",
    "inbox_list",
    "needs_answer",
];

async fn everything(d: &Desk, drafts: &[Value]) -> Vec<(&'static str, Value)> {
    let mut all = vec![];
    for command in EVERYTHING {
        all.push((command, d.call(command, json!({})).await));
    }
    all.push(("creator_drafts", d.call("creator_drafts", json!({ "ids": drafts })).await));
    all.push(("today_summary", d.call("today_summary", json!({ "tzOffsetMinutes": 0 })).await));
    all.push(("learning_versions", d.call("learning_versions", json!({ "kind": "rubric" })).await));
    all
}

fn picture(d: &Desk, name: &str) -> PathBuf {
    let file = d.home.join(name);
    std::fs::write(&file, include_bytes!("../../icons/32x32.png")).expect("a picture");
    file
}

async fn change_each_setting(d: &Desk, picture: &Path) -> [Value; 2] {
    let queued = d.call("creator_create_blank", json!({ "formatId": null, "text": "This one waits in the queue." })).await["id"].clone();
    let saved = d.call("creator_create_blank", json!({ "formatId": null, "text": "This one has a picture." })).await["id"].clone();
    let limits = json!({ "enabled": true, "like": 50, "reply": 40, "repost": 10, "quote": 10, "bookmark": 50, "follow": 5, "min_gap_sec": 0 });
    let thresholds = json!({ "min_engagement": 90.0, "reach_multiple": 0.5, "bookmark_ratio": 0.2, "min_bookmarks": 9, "assumed_followers": 900 });
    let mut creator = d.call("creator_get_settings", json!({})).await;
    creator["max_chars"] = json!(900);
    let mut growth = d.call("growth_get_settings", json!({})).await;
    growth["follow_enabled"] = json!(true);
    let changes = [
        ("save_preferences", json!({ "preferences": { "niche_topics": ["local tools"], "prefer_accounts": ["maker_ana"], "avoid_accounts": ["spam_account"], "languages": ["en", "de"] } })),
        ("reply_voice_set_prompt", json!({ "prompt": "Answer like a friend who built it." })),
        ("growth_profile_watch", json!({ "handle": "rust_ben" })),
        ("growth_profile_watch", json!({ "handle": "eva_data" })),
        ("today_set_goals", json!({ "replyGoal": 25, "postGoal": 2, "tzOffsetMinutes": 0 })),
        ("set_pacing", json!({ "config": limits })),
        ("formats_set_thresholds", json!({ "thresholds": thresholds })),
        ("retention_set", json!({ "days": 9 })),
        ("set_scout_visible_browser", json!({ "visible": true })),
        ("scout_set_threshold", json!({ "threshold": 64.0 })),
        ("creator_save_settings", json!({ "settings": creator })),
        ("growth_save_settings", json!({ "settings": growth })),
        ("auto_dm_save_settings", json!({ "settings": { "enabled": true, "daily_cap": 5 } })),
        ("auto_dm_suggest", json!({ "input": { "recipient_handle": "cleo_ships", "trigger_kind": "prior_ask", "trigger_note": "asked for it", "text": "Here is the checklist." } })),
        ("style_save_guide_version", json!({ "input": { "free_text_guide": "Short sentences.", "banned_patterns": ["great point"], "note": null } })),
        ("style_upsert_example", json!({ "input": { "id": null, "kind": "reply", "source_context_text": null, "example_text": "We deleted it. Nobody asked.", "why_it_works": null, "source": null, "performance_score": null } })),
        ("set_notifications", json!({ "settings": { "enabled": false, "scout_done": true, "publish_done": false, "publish_failed": true, "attention": false, "queue_due": false } })),
        ("formats_create", json!({ "blueprint": { "name": "Before and after", "archetype": "story", "hook_formula": "Say what changed", "structural_pattern": "Before, after, lesson", "skeleton": "We had {thing}. Now we have {other}.", "slots": [{ "key": "thing", "label": "The old way" }, { "key": "other", "label": "The new way" }] } })),
        ("growth_library_save", json!({ "item": { "post_id": "1900000000000000777", "handle": "eva_data", "text": "Measure one thing.", "metrics": { "likes": 610, "reposts": 40, "replies": 12, "bookmarks": 90, "views": 24_000 }, "source_query": "tools" } })),
        ("creator_queue_add", json!({ "draftId": queued, "scheduledFor": null })),
        ("creator_set_media", json!({ "id": saved, "paths": [picture] })),
        ("creator_draft_save", json!({ "draftId": saved, "formatId": null, "topic": null })),
        ("llm_save_api_key_provider", json!({ "providerType": "anthropic_api", "label": "Work", "apiKey": KEY })),
        ("llm_save_task_route", json!({ "patch": { "task_type": "reply_drafting", "provider_account_id": "anthropic_api", "model_id": "local-test-model" } })),
        ("llm_save_prompt_override", json!({ "taskType": "reply_drafting", "systemPrompt": "Write one answer.", "userTemplate": "Post: {{post_text}}" })),
        ("inbox_check", json!({})),
    ];
    for (command, args) in changes {
        d.call(command, args).await;
    }
    [queued, saved]
}

fn text_of_archive(file: &Path) -> String {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(file).expect("the export")).expect("a zip file");
    let mut bytes = vec![];
    for i in 0..archive.len() {
        archive.by_index(i).expect("a file of the export").read_to_end(&mut bytes).expect("its bytes");
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

pub async fn move_to_a_new_computer(d: Desk) {
    d.log_in().await;
    let empty = everything(&d, &[]).await;
    scout(&d, "for_you", &[]).await;
    let (sent_picture, picture) = (picture(&d, "sent.png"), picture(&d, "week-one.png"));
    let posted = d.call("creator_create_blank", json!({ "formatId": null, "text": POSTED })).await["id"].clone();
    d.call("creator_set_media", json!({ "id": posted, "paths": [sent_picture] })).await;
    d.call("creator_publish", json!({ "id": posted, "expectedText": POSTED, "expectedMedia": [sent_picture] })).await;
    let sent = link(&d.x.sent_one_time(POSTED).await);
    sync(&d).await;
    let [queued, saved] = change_each_setting(&d, &picture).await;
    let drafts = [posted.clone(), queued, saved];
    let before = everything(&d, &drafts).await;
    let same: Vec<&str> = empty.iter().zip(&before).filter(|(a, b)| a == b).map(|((command, _), _)| *command).collect();
    assert_eq!(same, ["needs_answer", "learning_versions"], "the part must change what it moves");

    for (command, path) in [("data_export", "~/export.zip"), ("data_inspect_export", "~/export.zip"), ("data_import", "export.zip")] {
        let refused = d.try_call(command, json!({ "path": path })).await;
        assert!(refused.as_ref().is_err_and(|why| why.contains("not a full path")), "{command} {path}: {refused:?}");
    }
    let file = d.home.join("export.zip");
    d.call("data_export", json!({ "path": file })).await;
    let content = text_of_archive(&file);
    let chrome = d.x.chrome(&d.home);
    for secret in [KEY, "auth_token", chrome.to_str().expect("a path")] {
        assert!(!content.contains(secret), "{secret} is in the export");
    }
    d.call("data_wipe", json!({ "confirmation": "DELETE", "ignoreKeychainErrors": false })).await;
    assert_eq!(d.call("formats_watchlist", json!({})).await, json!([]));

    let manifest = d.call("data_inspect_export", json!({ "path": file })).await;
    let done = d.call("data_import", json!({ "path": file })).await;
    assert_eq!(done["exported_at"], manifest["created_at"]);
    let files = format!("Attach these files to your drafts again: {}", picture.display());
    assert_eq!(done["warnings"], json!([files, "1 provider account(s) need their API key entered again on this machine"]));
    for ((command, old), (_, new)) in before.iter().zip(&everything(&d, &drafts).await) {
        let old = old.to_string().replace(&json!([picture]).to_string(), "[]").replace(&json!([sent_picture]).to_string(), r#"["file 1, not on this computer"]"#);
        assert_eq!(new.to_string(), old, "{command} is different after the import");
    }
    let accounts = d.call("llm_list_providers", json!({})).await;
    assert_eq!((&accounts[0]["label"], &accounts[0]["has_secret"]), (&json!("Work"), &json!(false)), "{accounts}");
    assert_ne!(d.call("browser_info", json!({})).await["override_path"], json!(chrome), "the path of the browser stays on the old computer");

    let shown = d.call("creator_drafts", json!({ "ids": [posted] })).await[0].clone();
    assert_eq!((&shown["status"], &shown["published_url"]), (&json!("published"), &sent));
}

pub async fn wipe_closes_each_chrome(d: Desk) {
    d.log_in().await;
    d.call("browser_launch_x", json!({})).await;
    scout(&d, "for_you", &[]).await;
    own_post(&d, POSTED).await;
    let state = d.state();
    let profiles = state.paths.managed_browser_profile_dirs();
    let open = || profiles.iter().map(|dir| !find_processes_for_profile(dir).is_empty()).collect::<Vec<_>>();
    assert_eq!(open(), [true; 3], "the window of X, Scout and the browser that posts are open");

    let refused = d.try_call("data_wipe", json!({ "confirmation": "delete", "ignoreKeychainErrors": false })).await;
    assert!(refused.is_err() && open() == [true; 3], "without the word DELETE nothing closes");

    let report = d.call("data_wipe", json!({ "confirmation": "DELETE", "ignoreKeychainErrors": false })).await;
    assert_eq!(report["warnings"], json!([]), "{report}");
    assert_eq!(open(), [false; 3], "each Chrome is closed");
    let mut left: Vec<String> = std::fs::read_dir(&state.paths.data_dir).expect("the data folder").map(|f| f.expect("a file").file_name().to_string_lossy().into_owned()).collect();
    left.retain(|name| !name.starts_with("app.db"));
    assert!(left.is_empty(), "the wipe left {left:?}");
    assert_eq!(d.call("browser_info", json!({})).await["x_logged_in"], false);
}
