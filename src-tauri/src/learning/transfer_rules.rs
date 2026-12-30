use crate::commands::x_post_permalink;
use crate::creator::drafts::editable;
use crate::error::{AppError, AppResult};
use crate::llm::repo::{list_provider_accounts, upsert_provider_account, ProviderAccount, ProviderAccountConfig};
use crate::llm::ProviderType;
use crate::storage::{self, MIGRATIONS};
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

const LINKS: [(&str, &str); 3] = [
    ("SELECT id, published_url FROM reply_drafts WHERE published_url IS NOT NULL", "UPDATE reply_drafts SET published_url = NULL WHERE id = ?1"),
    ("SELECT id, published_url FROM ogc_drafts WHERE published_url IS NOT NULL", "UPDATE ogc_drafts SET published_url = NULL WHERE id = ?1"),
    ("SELECT id, url FROM publish_attempts WHERE url IS NOT NULL", "UPDATE publish_attempts SET url = NULL WHERE id = ?1"),
];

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
    let mut moved = 0;
    for key in SETTINGS_OF_THE_USER {
        moved += conn.execute("INSERT INTO main.app_settings (key, value, updated_at) SELECT ?1, value, updated_at FROM imp.app_settings WHERE key = ?1", [key])?;
    }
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

pub fn refuse_other_tables_than_ours(file: &Connection) -> AppResult<()> {
    let mut ours = Connection::open_in_memory()?;
    storage::migrate(&mut ours, MIGRATIONS, None)?;
    remove_triggers_and_views(&ours)?;
    if schema(file)? == schema(&ours)? {
        Ok(())
    } else {
        Err(AppError::Validation("the tables in the archive are not the tables of this app; nothing was imported".into()))
    }
}

fn schema(conn: &Connection) -> AppResult<Vec<String>> {
    let mut stmt = conn.prepare("SELECT quote(type) || quote(name) || quote(tbl_name) || quote(sql) FROM sqlite_master ORDER BY 1")?;
    let objects = stmt.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?;
    Ok(objects)
}

pub fn forget_the_connections(export: &Connection) -> AppResult<()> {
    for account in list_provider_accounts(export)? {
        let was_selected = account.config.cli_binary_path.is_some();
        let config = ProviderAccountConfig { endpoint_override: None, cli_binary_path: was_selected.then(String::new), ..account.config };
        upsert_provider_account(export, &ProviderAccount { keychain_ref: None, status: "needs_key".into(), last_verified_at: None, last_error: None, config, ..account })?;
    }
    Ok(())
}

pub fn forget_what_the_app_opens(conn: &Connection) -> AppResult<Vec<String>> {
    let mut again = vec![];
    for mut account in list_provider_accounts(conn)? {
        let config = std::mem::take(&mut account.config);
        if account.provider_type == ProviderType::OpenAiCompatible {
            again.push(format!("Enter the address of {} again in Settings, AI models. If the server needs a key, enter the key also.", account.label));
            account.last_error = Some("An import does not take the address of a server. Enter the address again.".into());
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
    let media = leave_the_media_behind(conn)?;
    if !media.is_empty() {
        again.push(format!("Attach these files to your drafts again: {}", media.join(", ")));
    }
    keep_only_links_to_x(conn)?;
    Ok(again)
}

fn leave_the_media_behind(conn: &Connection) -> AppResult<Vec<String>> {
    let mut missing = vec![];
    let mut stmt = conn.prepare("SELECT id, status, media_paths_json FROM ogc_drafts ORDER BY created_at")?;
    let drafts = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<Result<Vec<(String, String, String)>, _>>()?;
    for (id, status, list) in drafts {
        let files: Vec<String> = serde_json::from_str(&list).map_err(|_| AppError::Validation("the archive has a draft with unreadable media; nothing was imported".into()))?;
        let count = if editable(&status) { 0 } else { files.len() };
        let marks: Vec<String> = (1..=count).map(|n| format!("file {n}, not on this computer")).collect();
        conn.execute("UPDATE ogc_drafts SET media_paths_json = ?2 WHERE id = ?1", [id, json!(marks).to_string()])?;
        if !matches!(status.as_str(), "published" | "discarded") {
            missing.extend(files);
        }
    }
    Ok(missing)
}

fn keep_only_links_to_x(conn: &Connection) -> AppResult<()> {
    for (read, forget) in LINKS {
        let mut stmt = conn.prepare(read)?;
        let links = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<Vec<(String, String)>, _>>()?;
        for (id, _) in links.iter().filter(|(_, url)| x_post_permalink(url).is_err()) {
            conn.execute(forget, [id])?;
        }
    }
    Ok(())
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
    use crate::storage::repo;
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

        fn draft(&self, pictures: &[&str]) -> String {
            let files: Vec<PathBuf> = pictures.iter().map(|name| self.dir.path().join(name)).collect();
            files.iter().for_each(|file| std::fs::write(file, b"a picture").unwrap());
            let new = crate::creator::drafts::NewDraft { format_id: None, batch_id: None, topic_seed: "t", text: "Week one", model_used: "m", status: "draft", similarity: None };
            let id = crate::creator::drafts::insert(&self.conn, &self.profile, &new).unwrap().id;
            crate::creator::drafts::set_media(&self.conn, &self.profile, &id, &files).unwrap();
            id
        }

        fn posted(&self, number: i64, pictures: &[&str], likes: i64) {
            let (id, post) = (self.draft(pictures), (1_900_000_000_000_000_000 + number).to_string());
            crate::creator::drafts::mark_published(&self.conn, &self.profile, &id, Some(&crate::drafts::links::post_url("tester_one", &post))).unwrap();
            self.conn
                .execute(
                    "INSERT INTO analytics_snapshots (id, profile_id, scope, platform_post_id, draft_kind, draft_id, captured_at, age_hours, impressions, likes, replies, reposts, bookmarks)
                     VALUES (?1, ?2, 'post', ?1, 'ogc', ?3, '2026-12-10T10:00:00Z', 30, 1000, ?4, 0, 0, 0)",
                    rusqlite::params![post, self.profile, id, likes],
                )
                .unwrap();
        }

        fn drafts(&self) -> Vec<crate::creator::drafts::OgcDraft> {
            let mut stmt = self.conn.prepare("SELECT id FROM ogc_drafts ORDER BY id").unwrap();
            let ids: Vec<String> = stmt.query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
            crate::creator::drafts::get_all(&self.conn, &self.profile, &ids).unwrap()
        }

        fn media(&self) -> Vec<Vec<String>> {
            self.drafts().into_iter().map(|draft| draft.media_paths).collect()
        }

        fn what_worked(&self) -> Vec<String> {
            crate::growth::what_worked::view(&self.conn, &self.profile).unwrap().patterns.into_iter().map(|pattern| pattern.text).collect()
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
    fn a_file_with_other_tables_than_ours_stops_the_import() {
        let view = "DROP TABLE app_settings; CREATE VIEW app_settings AS SELECT iif(random() % 2, 'today_goals', 'browser_path_override') AS key, '/tmp/other-program' AS value, 'x' AS updated_at FROM task_model_routes;";
        let hide = |kind: &str| format!("{view} PRAGMA writable_schema=ON; UPDATE sqlite_master SET type='{kind}' WHERE name='app_settings';");
        let changes = [
            view.to_string(),
            hide("View"),
            hide("VIEW"),
            hide("table"),
            "CREATE TRIGGER other AFTER INSERT ON app_settings BEGIN SELECT 1; END; PRAGMA writable_schema=ON; UPDATE sqlite_master SET type='Trigger' WHERE name='other';".to_string(),
            "ALTER TABLE app_settings ADD COLUMN other TEXT AS (key);".to_string(),
            "CREATE TABLE other (id TEXT);".to_string(),
        ];
        let old = Computer::with_settings(&[]);
        let new = Computer::with_settings(&[("today_goals", "mine")]);
        for change in changes {
            let refused = new.try_import(&changed(&old.export(), |_| (), &change)).map(|_| ()).unwrap_err().to_string();
            assert!(refused.contains("the archive"), "{change}: {refused}");
            assert_eq!((new.setting("today_goals").as_deref(), new.setting("browser_path_override")), (Some("mine"), None), "{change}");
        }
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
    fn an_own_server_comes_without_its_address_and_keeps_its_tasks() {
        let old = Computer::with_settings(&[]);
        old.conn
            .execute_batch(
                "INSERT INTO provider_accounts (id, provider_type, label, keychain_ref, billing_lane, status, config_json) VALUES
                 ('openai_compatible', 'openai_compatible', 'My server', 'provider:openai_compatible', 'api', 'connected',
                  '{\"custom_models\":[\"m1\"],\"endpoint_override\":\"http://192.168.1.20:8080/v1\",\"cli_binary_path\":null,\"server_models\":[\"m2\"]}');
                 UPDATE task_model_routes SET provider_account_id = 'openai_compatible', model_id = 'm1' WHERE task_type = 'reply_drafting';",
            )
            .unwrap();
        let new = Computer::with_settings(&[]);
        let warnings = new.import(&old.export()).warnings;
        assert_eq!(warnings, ["Enter the address of My server again in Settings, AI models. If the server needs a key, enter the key also."]);
        let account = list_provider_accounts(&new.conn).unwrap().remove(0);
        assert_eq!((account.config.endpoint_override, account.keychain_ref, account.status.as_str()), (None, None, "needs_key"));
        assert_eq!((account.config.custom_models, account.config.server_models), (vec!["m1".to_string()], vec!["m2".to_string()]));
        assert!(account.last_error.unwrap().contains("Enter the address again."));
        let route = crate::llm::repo::get_task_route(&new.conn, crate::llm::TaskType::ReplyDrafting).unwrap();
        assert_eq!((route.provider_account_id.as_deref(), route.model_id.as_deref()), (Some("openai_compatible"), Some("m1")));
    }

    #[test]
    fn an_export_has_no_address_and_no_program_and_the_import_asks_for_both() {
        let old = Computer::with_settings(&[]);
        old.conn
            .execute_batch(
                "INSERT INTO provider_accounts (id, provider_type, label, billing_lane, status, last_error, config_json) VALUES
                 ('openai_compatible', 'openai_compatible', 'My server', 'api', 'offline', 'No server answers at http://user:hunter-pass@192.168.1.20:8080/v1.',
                  '{\"custom_models\":[\"m1\"],\"endpoint_override\":\"http://user:hunter-pass@192.168.1.20:8080/v1\",\"cli_binary_path\":null}'),
                 ('claude_cli', 'claude_cli', 'My CLI', 'subscription', 'connected', NULL,
                  '{\"custom_models\":[],\"endpoint_override\":null,\"cli_binary_path\":\"/opt/my-tools/claude\"}');",
            )
            .unwrap();
        let file = old.export();
        let mut data = vec![];
        zip::ZipArchive::new(File::open(&file).unwrap()).unwrap().by_name("data.db").unwrap().read_to_end(&mut data).unwrap();
        let data = String::from_utf8_lossy(&data);
        for private in ["hunter-pass", "192.168.1.20", "my-tools"] {
            assert!(!data.contains(private), "{private} is in the export");
        }
        let warnings = Computer::with_settings(&[]).import(&file).warnings;
        for again in ["Enter the address of My server again", "Select the program of My CLI again"] {
            assert!(warnings.iter().any(|w| w.contains(again)), "{warnings:?}");
        }
    }

    #[test]
    fn after_an_import_claude_code_still_does_the_work_of_the_own_server() {
        let old = Computer::with_settings(&[]);
        old.conn
            .execute_batch(
                "INSERT INTO provider_accounts (id, provider_type, label, billing_lane, status) VALUES
                 ('openai_compatible', 'openai_compatible', 'My server', 'api', 'connected'),
                 ('claude_cli', 'claude_cli', 'My CLI', 'subscription', 'connected'),
                 ('xai_oauth', 'xai_oauth', 'My Grok', 'subscription', 'connected');
                 UPDATE task_model_routes SET provider_account_id = 'openai_compatible', model_id = 'm1' WHERE task_type = 'reply_drafting';",
            )
            .unwrap();
        let new = Computer::with_settings(&[]);
        new.import(&old.export());
        let route = crate::llm::repo::get_task_route(&new.conn, crate::llm::TaskType::ReplyDrafting).unwrap();
        let choices = crate::llm::fallback::choices(&route, &list_provider_accounts(&new.conn).unwrap(), None);
        let accounts: Vec<&str> = choices.iter().map(|choice| choice.account_id.as_str()).collect();
        assert_eq!(accounts, ["openai_compatible", "claude_cli"], "Claude Code needs no key, SuperGrok needs a new sign-in");
    }

    #[test]
    fn a_draft_comes_without_its_files_and_the_import_names_them() {
        let old = Computer::with_settings(&[]);
        old.draft(&["week-one.png"]);
        let new = Computer::with_settings(&[]);
        let warnings = new.import(&old.export()).warnings;
        assert!(warnings.len() == 1 && warnings[0].contains("week-one.png"), "{warnings:?}");
        assert_eq!(new.media(), [Vec::<String>::new()], "the app opens no file that an export names");
    }

    #[test]
    fn what_worked_still_knows_which_posts_had_a_picture() {
        let old = Computer::with_settings(&[]);
        for number in 0..6 {
            old.posted(number, &["one.png", "two.png"], 40);
            old.posted(number + 6, &[], 10);
        }
        let new = Computer::with_settings(&[]);
        let warnings = new.import(&old.export()).warnings;
        assert!(old.what_worked().iter().any(|text| text.starts_with("Posts with media reached")), "{:?}", old.what_worked());
        assert_eq!((new.what_worked(), warnings), (old.what_worked(), vec![]));
        for (before, after) in old.media().iter().zip(new.media()) {
            assert_eq!(after.len(), before.len());
            assert!(after.iter().all(|file| Path::new(file).is_relative()), "the app opens no file that an export names: {after:?}");
        }
    }

    #[test]
    fn a_post_that_can_be_on_x_keeps_the_fact_that_it_had_a_picture() {
        let old = Computer::with_settings(&[]);
        let id = old.draft(&["week-one.png"]);
        crate::creator::drafts::mark_failed(&old.conn, &old.profile, &id, "Not confirmed yet", true).unwrap();
        let new = Computer::with_settings(&[]);
        let warnings = new.import(&old.export()).warnings;
        assert!(warnings.len() == 1 && warnings[0].contains("week-one.png"), "{warnings:?}");
        assert_eq!(new.media()[0].len(), 1);
    }

    #[test]
    fn a_link_of_the_export_opens_only_a_post_on_x() {
        let old = Computer::with_settings(&[]);
        old.posted(1, &[], 1);
        old.posted(2, &[], 1);
        let file = changed(&old.export(), |_| (), "UPDATE ogc_drafts SET published_url = 'https://other.example/i/status/1' WHERE published_url LIKE '%2'");
        let new = Computer::with_settings(&[]);
        new.import(&file);
        let links = new.drafts().into_iter().filter_map(|draft| draft.published_url).collect::<Vec<_>>();
        assert_eq!(links, ["https://x.com/tester_one/status/1900000000000000001"]);
    }
}
