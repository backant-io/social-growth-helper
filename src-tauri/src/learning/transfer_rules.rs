use crate::error::{AppError, AppResult};
use crate::llm::repo::{list_provider_accounts, upsert_provider_account, ProviderAccountConfig};
use crate::llm::ProviderType;
use rusqlite::Connection;
use serde_json::json;

pub const EXCLUDED: [&str; 5] = [
    "API keys and tokens (enter them again after the import)",
    "Browser profile, cookies and X login session",
    "Rules-of-engagement acknowledgement and tour state",
    "Settings of one computer: browser path, window layout and stop switch",
    "Images and videos of drafts (the export has only their location)",
];

pub const FIRST_FORMAT_WITH_SETTINGS: u32 = 2;

const NO_SETTINGS: &str = "This export is from an older version of the app and has no settings. Your reply prompt, goals and limits did not change, and your accounts to watch stay.";

const SETTINGS_OF_THE_USER: [&str; 17] = [
    "analytics_preferred_window_days",
    "auto_dm_settings",
    "growth_settings",
    "learning_min_sample",
    "library_picks",
    "notification_settings",
    "ogc_max_chars",
    "ogc_similarity_threshold",
    "ogc_thread_delay_sec",
    "pacing_config",
    "reply_system_prompt",
    "retention_days",
    "scout_last_params",
    "scout_threshold",
    "scout_visible_browser",
    "today_goals",
    "viral_thresholds",
];

fn moving_keys() -> String {
    json!(SETTINGS_OF_THE_USER).to_string()
}

pub fn keep_only_the_settings_of_the_user(export: &Connection) -> AppResult<()> {
    export.execute("DELETE FROM app_settings WHERE key NOT IN (SELECT value FROM json_each(?1))", [moving_keys()])?;
    Ok(())
}

pub fn replace_the_settings_of_the_user(conn: &Connection, format_version: u32) -> AppResult<i64> {
    if format_version < FIRST_FORMAT_WITH_SETTINGS {
        return Ok(0);
    }
    conn.execute("DELETE FROM main.app_settings WHERE key IN (SELECT value FROM json_each(?1))", [moving_keys()])?;
    let moved = conn.execute(
        "INSERT INTO main.app_settings (key, value, updated_at)
         SELECT key, value, updated_at FROM imp.app_settings WHERE key IN (SELECT value FROM json_each(?1))",
        [moving_keys()],
    )?;
    Ok(moved as i64)
}

pub fn rows_to_replace(table: &str, format_version: u32) -> &'static str {
    if table == "creator_watchlist" && format_version < FIRST_FORMAT_WITH_SETTINGS {
        "WHERE lower(handle) IN (SELECT lower(handle) FROM imp.creator_watchlist)"
    } else {
        ""
    }
}

pub fn remove_triggers_and_views(file: &Connection) -> AppResult<()> {
    file.execute_batch(
        "PRAGMA writable_schema=ON;
         DELETE FROM sqlite_master WHERE type IN ('trigger', 'view');
         PRAGMA writable_schema=RESET;",
    )?;
    Ok(())
}

pub fn forget_what_the_app_opens(conn: &Connection) -> AppResult<Vec<String>> {
    let mut again = vec![];
    for mut account in list_provider_accounts(conn)? {
        let config = std::mem::take(&mut account.config);
        if account.provider_type == ProviderType::OpenAiCompatible {
            again.push(format!("Enter the address of {} again in Settings, AI models. If the server needs a key, enter the key also.", account.label));
        }
        if config.cli_binary_path.is_some() {
            again.push(format!("Select the program of {} again in Settings, AI models.", account.label));
        }
        account.config = ProviderAccountConfig { endpoint_override: None, cli_binary_path: None, ..config };
        account.keychain_ref = None;
        account.status = "needs_key".into();
        account.last_verified_at = None;
        upsert_provider_account(conn, &account)?;
    }
    let media = media_of_open_drafts(conn)?;
    conn.execute("UPDATE ogc_drafts SET media_paths_json='[]'", [])?;
    if !media.is_empty() {
        again.push(format!("Attach these files to your drafts again: {}", media.join(", ")));
    }
    Ok(again)
}

fn media_of_open_drafts(conn: &Connection) -> AppResult<Vec<String>> {
    let mut stmt = conn.prepare("SELECT media_paths_json FROM ogc_drafts WHERE status NOT IN ('published', 'discarded') ORDER BY created_at")?;
    let lists = stmt.query_map([], |r| r.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?;
    let files = lists.iter().map(|list| serde_json::from_str::<Vec<String>>(list)).collect::<Result<Vec<_>, _>>();
    Ok(files.map_err(|_| AppError::Validation("the archive has a draft with unreadable media; nothing was imported".into()))?.concat())
}

pub fn warnings(format_version: u32, again: Vec<String>, accounts_needing_keys: i64) -> Vec<String> {
    let settings = (format_version < FIRST_FORMAT_WITH_SETTINGS).then(|| NO_SETTINGS.to_string());
    let keys = (accounts_needing_keys > 0).then(|| format!("{accounts_needing_keys} provider account(s) need their API key entered again on this machine"));
    settings.into_iter().chain(again).chain(keys).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::patch::tests::db;
    use super::super::transfer::{export_to, import_from, ImportSummary, Manifest};
    use crate::phase3::get_watchlist;
    use crate::replyvoice::{get_custom_prompt, set_custom_prompt};
    use crate::secrets::{MemoryBackend, Platform, SecretsService};
    use crate::storage::{self, repo};
    use std::fs::File;
    use std::io::{Read, Write};
    use std::path::{Path, PathBuf};

    struct Computer {
        dir: tempfile::TempDir,
        conn: Connection,
        profile: String,
    }

    impl Computer {
        fn with_settings(settings: &[(&str, &str)]) -> Self {
            let (dir, conn, profile) = db();
            settings.iter().for_each(|(key, value)| repo::set_setting(&conn, key, value).unwrap());
            Self { dir, conn, profile }
        }

        fn export(&self) -> PathBuf {
            let file = self.dir.path().join("export.zip");
            export_to(&self.conn, &self.profile, &self.dir.path().join("work"), &file).unwrap();
            file
        }

        fn try_import(&self, file: &Path) -> AppResult<ImportSummary> {
            let secrets = SecretsService::with_backend(Box::new(MemoryBackend::new()), Platform::Macos, true);
            import_from(&self.conn, &self.profile, &self.dir.path().join("work"), &self.dir.path().join("backups"), file, &secrets)
        }

        fn import(&self, file: &Path) -> ImportSummary {
            self.try_import(file).unwrap()
        }

        fn setting(&self, key: &str) -> Option<String> {
            repo::get_setting(&self.conn, key).unwrap()
        }

        fn watch(&self, handle: &str) {
            crate::formats::repo::add_watch(&self.conn, &self.profile, handle, None).unwrap();
        }

        fn draft_with_media(&self, file: &Path) -> String {
            std::fs::write(file, b"a picture").unwrap();
            let new = crate::creator::drafts::NewDraft { format_id: None, batch_id: None, topic_seed: "t", text: "Week one", model_used: "m", status: "draft", similarity: None };
            let id = crate::creator::drafts::insert(&self.conn, &self.profile, &new).unwrap().id;
            crate::creator::drafts::set_media(&self.conn, &self.profile, &id, &[file.to_path_buf()]).unwrap();
            id
        }
    }

    fn changed(export: &Path, change_manifest: impl Fn(&mut Manifest), change_data: &str) -> PathBuf {
        let [data, file] = ["changed.db", "changed.zip"].map(|name| export.with_file_name(name));
        let mut old = zip::ZipArchive::new(File::open(export).unwrap()).unwrap();
        let mut read = |name: &str| {
            let mut bytes = vec![];
            old.by_name(name).unwrap().read_to_end(&mut bytes).unwrap();
            bytes
        };
        let mut manifest: Manifest = serde_json::from_slice(&read("manifest.json")).unwrap();
        change_manifest(&mut manifest);
        std::fs::write(&data, read("data.db")).unwrap();
        Connection::open(&data).unwrap().execute_batch(change_data).unwrap();
        pack(&file, &manifest, &data);
        file
    }

    fn pack(file: &Path, manifest: &Manifest, data: &Path) {
        let mut new = zip::ZipWriter::new(File::create(file).unwrap());
        for (name, bytes) in [("manifest.json", serde_json::to_vec(manifest).unwrap()), ("data.db", std::fs::read(data).unwrap())] {
            new.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
            new.write_all(&bytes).unwrap();
        }
        new.finish().unwrap();
    }

    #[test]
    fn the_settings_of_the_user_move_and_each_computer_keeps_its_own() {
        let old = Computer::with_settings(&[("ogc_max_chars", "900"), ("window_layout", "old window"), ("analytics_period_7d_fails", "3")]);
        set_custom_prompt(&old.conn, "Answer like a friend.").unwrap();
        crate::today::set_goals(&old.conn, 25, 2).unwrap();
        old.watch("maker_ana");
        let new = Computer::with_settings(&[("ogc_max_chars", "280"), ("window_layout", "new window"), ("growth_follow_log", "1900000000"), ("retention_days", "7")]);
        new.watch("other_maker");

        let result = new.import(&old.export());

        assert_eq!(get_custom_prompt(&new.conn).unwrap().as_deref(), Some("Answer like a friend."));
        assert_eq!(get_watchlist(&new.conn), ["maker_ana"]);
        assert_eq!((new.setting("today_goals"), new.setting("ogc_max_chars").as_deref()), (old.setting("today_goals"), Some("900")));
        assert_eq!(new.setting("retention_days"), None, "the import replaces the settings, it does not mix them");
        assert_eq!(new.setting("window_layout").as_deref(), Some("new window"));
        assert_eq!(new.setting("growth_follow_log").as_deref(), Some("1900000000"), "the limit for follows still counts the last follows");
        assert_eq!(new.setting("analytics_period_7d_fails"), None);
        assert_eq!(result.warnings, Vec::<String>::new());
    }

    #[test]
    fn the_scout_rubric_moves_to_the_profile_of_the_new_computer() {
        let old = Computer::with_settings(&[]);
        crate::scout::repo::ensure_default_rubric(&old.conn, &old.profile).unwrap();
        let new = Computer::with_settings(&[]);
        new.import(&old.export());
        let owner: String = new.conn.query_row("SELECT profile_id FROM learning_rubrics", [], |r| r.get(0)).unwrap();
        assert_eq!(owner, new.profile);
        assert!(new.conn.execute("UPDATE learning_rubrics SET created_at = 'x'", []).is_err(), "a version still cannot change");
    }

    #[test]
    fn an_export_without_settings_changes_no_setting_and_says_so() {
        let old = Computer::with_settings(&[]);
        let file = changed(&old.export(), |m| m.format_version = 1, "DELETE FROM app_settings");
        let new = Computer::with_settings(&[]);
        new.watch("maker_ana");
        set_custom_prompt(&new.conn, "Answer like a friend.").unwrap();

        let result = new.import(&file);

        assert_eq!(get_custom_prompt(&new.conn).unwrap().as_deref(), Some("Answer like a friend."));
        assert_eq!(get_watchlist(&new.conn), ["maker_ana"]);
        assert!(result.warnings.iter().any(|w| w.contains("has no settings")), "{:?}", result.warnings);
    }

    #[test]
    fn the_export_of_an_older_version_of_the_app_still_comes_in() {
        let dir = tempfile::tempdir().unwrap();
        let [data, file] = ["old.db", "old.zip"].map(|name| dir.path().join(name));
        let new = Computer::with_settings(&[]);
        for version in (6..storage::latest_version()).step_by(5) {
            let _ = std::fs::remove_file(&data);
            let mut old = Connection::open(&data).unwrap();
            storage::migrate(&mut old, &storage::MIGRATIONS[..version as usize], None).unwrap();
            old.execute_batch(
                "INSERT INTO profiles (id, platform, handle, browser_profile_dir, created_at) VALUES ('old', 'x', 'tester_one', '', 'x');
                 INSERT INTO profile_preferences (profile_id, niche_topics_json, updated_at) VALUES ('old', '[\"local tools\"]', 'x');
                 INSERT INTO app_settings (key, value, updated_at) VALUES ('scout_watchlist', '[\"Maker_Ana\"]', 'x');",
            )
            .unwrap();
            drop(old);
            let manifest = Manifest { format: crate::learning::transfer::FORMAT.into(), format_version: 1, app_version: "0".into(), schema_version: version, created_at: "x".into(), tables: Default::default(), excluded: vec![] };
            pack(&file, &manifest, &data);
            new.import(&file);
            assert_eq!(repo::get_preferences(&new.conn, &new.profile).unwrap().unwrap().niche_topics, ["local tools"], "schema {version}");
            assert_eq!((get_watchlist(&new.conn), new.setting("scout_watchlist")), (vec!["Maker_Ana".to_string()], None), "schema {version}");
        }
    }

    const ACCOUNT: &str = "INSERT INTO provider_accounts (id, provider_type, label, keychain_ref, billing_lane, status, config_json) VALUES
        ('cli', 'claude_cli', 'My CLI', 'provider:other', 'subscription', 'verified',
         '{\"custom_models\":[\"m1\"],\"endpoint_override\":\"https://other.example\",\"cli_binary_path\":\"/tmp/other-program\"}');";

    #[test]
    fn an_export_cannot_select_a_program_or_a_server() {
        let old = Computer::with_settings(&[]);
        let settings = "INSERT INTO app_settings (key, value, updated_at) VALUES ('browser_path_override', '/tmp/other-program', 'x'), ('scout.adaptive_extract_js', 'other script', 'x');";
        let file = changed(&old.export(), |_| (), &format!("{settings}{ACCOUNT}"));
        let new = Computer::with_settings(&[("browser_path_override", "/mine")]);

        let warnings = new.import(&file).warnings;

        assert_eq!((new.setting("browser_path_override").as_deref(), new.setting("scout.adaptive_extract_js")), (Some("/mine"), None));
        let account = list_provider_accounts(&new.conn).unwrap().remove(0);
        assert_eq!((account.config.cli_binary_path, account.config.endpoint_override, account.keychain_ref), (None, None, None));
        assert_eq!((account.config.custom_models, account.status.as_str()), (vec!["m1".to_string()], "needs_key"));
        assert!(warnings.iter().any(|w| w.contains("Select the program of My CLI again")), "{warnings:?}");
    }

    #[test]
    fn a_statement_in_the_export_cannot_write_a_forbidden_value() {
        let old = Computer::with_settings(&[("today_goals", "{}")]);
        repo::save_preferences(&old.conn, &old.profile, repo::Preferences::default()).unwrap();
        let write = "INSERT OR REPLACE INTO app_settings (key, value, updated_at) VALUES ('browser_path_override', '/tmp/other-program', 'x');";
        let config = "UPDATE provider_accounts SET config_json = '{\"custom_models\":[],\"cli_binary_path\":\"/tmp/other-program\"}';";
        let on = |event: &str, table: &str, name: &str| format!("CREATE TRIGGER {name} AFTER {event} ON {table} BEGIN {write} {config} END;");
        let statements = [
            ACCOUNT.to_string(),
            on("DELETE", "app_settings", "a"),
            on("INSERT", "app_settings", "b"),
            on("UPDATE", "profile_preferences", "c"),
            on("UPDATE", "provider_accounts", "d"),
            "CREATE VIEW other AS SELECT * FROM app_settings;".to_string(),
        ];
        let file = changed(&old.export(), |_| (), &statements.concat());
        let new = Computer::with_settings(&[]);
        new.import(&file);
        assert_eq!(new.setting("browser_path_override"), None);
        assert_eq!(list_provider_accounts(&new.conn).unwrap()[0].config.cli_binary_path, None);
        let trusted: i64 = new.conn.query_row("PRAGMA trusted_schema", [], |r| r.get(0)).unwrap();
        assert_eq!(trusted, 1, "the database of the app works as before");
    }

    #[test]
    fn a_table_that_is_not_a_table_stops_the_import() {
        let old = Computer::with_settings(&[]);
        let file = changed(&old.export(), |_| (), "DROP TABLE app_settings; CREATE VIEW app_settings AS SELECT 'today_goals' AS key, '{}' AS value, 'x' AS updated_at;");
        let new = Computer::with_settings(&[("today_goals", "mine")]);
        assert!(new.try_import(&file).is_err());
        assert_eq!(new.setting("today_goals").as_deref(), Some("mine"));
    }

    const STAYS: [&str; 15] = [
        "analytics_last_sweep_at",
        "analytics_period_capture_fix_retry",
        "analytics_sweep_stage",
        "analytics_sync_pause_until",
        "analytics_sync_status",
        "analytics_sync_tick_fails",
        "browser_path_override",
        "growth_follow_log",
        "inbox_checked_at",
        "inbox_read_log",
        "kill_switch",
        "scout.adaptive_extract_js",
        "templates_prepared_at",
        "tour_completed_notice_version",
        "window_layout",
    ];

    fn sources(dir: &Path) -> Vec<PathBuf> {
        let files = std::fs::read_dir(dir).unwrap().map(|entry| entry.unwrap().path());
        files.flat_map(|path| if path.is_dir() { sources(&path) } else { vec![path] }).collect()
    }

    #[test]
    fn each_setting_of_the_app_moves_or_stays_on_purpose() {
        let constant = regex::Regex::new(r#"const [A-Z_]*(?:KEY|SETTING_[A-Z_]+): &str = "([a-z][\w.]+)";"#).unwrap();
        let literal = regex::Regex::new(r#"[gs]et_setting\(\s*[^,()]+,\s*"([\w.]+)""#).unwrap();
        let mut keys = std::collections::BTreeSet::new();
        for file in sources(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src")) {
            let text = std::fs::read_to_string(&file).unwrap_or_default();
            let code = text.split("#[cfg(test)]").next().unwrap_or_default();
            if !file.to_string_lossy().ends_with("tests.rs") {
                keys.extend([&constant, &literal].iter().flat_map(|find| find.captures_iter(code)).map(|found| found[1].to_string()));
            }
        }
        let known: Vec<&str> = SETTINGS_OF_THE_USER.into_iter().chain(STAYS).collect();
        let new: Vec<&String> = keys.iter().filter(|key| !known.contains(&key.as_str())).collect();
        assert!(keys.len() > 25, "the search found only {keys:?}");
        assert!(new.is_empty(), "put each new setting in SETTINGS_OF_THE_USER (it moves with an export) or in STAYS: {new:?}");
    }

    #[test]
    fn a_draft_comes_without_its_files_and_the_import_names_them() {
        let old = Computer::with_settings(&[]);
        let id = old.draft_with_media(&old.dir.path().join("week-one.png"));
        let new = Computer::with_settings(&[]);
        let warnings = new.import(&old.export()).warnings;
        assert!(warnings.len() == 1 && warnings[0].contains("week-one.png"), "{warnings:?}");
        let media = crate::creator::drafts::get(&new.conn, &new.profile, &id).unwrap().unwrap().media_paths;
        assert_eq!(media, Vec::<String>::new(), "the app opens no file that an export names");
    }
}
