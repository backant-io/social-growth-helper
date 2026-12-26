use crate::error::AppResult;
use rusqlite::Connection;
use std::path::Path;

pub const EXCLUDED: [&str; 5] = [
    "API keys and tokens (enter them again after the import)",
    "Browser profile, cookies and X login session",
    "Rules-of-engagement acknowledgement and tour state",
    "Settings of one computer: browser path, window layout and stop switch",
    "Images and videos of drafts (the export has only their location)",
];

pub const FIRST_FORMAT_WITH_SETTINGS: u32 = 2;

const NO_SETTINGS: &str = "This export is from an older version of the app and has no settings. Your reply prompt, goals, accounts to watch and limits did not change.";

const EACH_SETTING: &str = "*";
const SETTINGS_OF_ONE_COMPUTER: [&str; 12] = [
    "browser_path_override",
    "window_layout",
    "kill_switch",
    "tour_completed_notice_version",
    "scout.adaptive_extract_js",
    "inbox_checked_at",
    "templates_prepared_at",
    "growth_follow_log",
    "analytics_last_sweep_at",
    "analytics_sweep_stage",
    "analytics_sync_*",
    "analytics_period_*",
];

pub fn remove_settings_of_one_computer(export: &Connection) -> AppResult<()> {
    for keys in SETTINGS_OF_ONE_COMPUTER {
        export.execute("DELETE FROM app_settings WHERE key GLOB ?1", [keys])?;
    }
    Ok(())
}

pub fn put_kept_settings_into_import(conn: &Connection, format_version: u32) -> AppResult<()> {
    let kept: &[&str] = if format_version < FIRST_FORMAT_WITH_SETTINGS { &[EACH_SETTING] } else { &SETTINGS_OF_ONE_COMPUTER };
    for keys in kept {
        conn.execute(
            "INSERT OR REPLACE INTO imp.app_settings (key, value, updated_at) SELECT key, value, updated_at FROM main.app_settings WHERE key GLOB ?1",
            [keys],
        )?;
    }
    Ok(())
}

pub fn warnings(conn: &Connection, format_version: u32, accounts_needing_keys: i64) -> AppResult<Vec<String>> {
    let mut all = vec![];
    if format_version < FIRST_FORMAT_WITH_SETTINGS {
        all.push(NO_SETTINGS.to_string());
    }
    let missing = missing_media(conn)?;
    if !missing.is_empty() {
        all.push(format!("These files of your drafts are not on this computer. Attach them again: {}", missing.join(", ")));
    }
    if accounts_needing_keys > 0 {
        all.push(format!("{accounts_needing_keys} provider account(s) need their API key entered again on this machine"));
    }
    Ok(all)
}

fn missing_media(conn: &Connection) -> AppResult<Vec<String>> {
    let mut stmt = conn.prepare(
        "SELECT DISTINCT file.value FROM ogc_drafts, json_each(ogc_drafts.media_paths_json) AS file
         WHERE ogc_drafts.status NOT IN ('published', 'discarded') ORDER BY file.value",
    )?;
    let files = stmt.query_map([], |r| r.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?;
    Ok(files.into_iter().filter(|file| !Path::new(file).exists()).collect())
}

#[cfg(test)]
mod tests {
    use super::super::patch::tests::db;
    use super::super::transfer::{export_to, import_from, ImportSummary, Manifest};
    use crate::phase3::get_watchlist;
    use crate::replyvoice::{get_custom_prompt, set_custom_prompt};
    use crate::secrets::{MemoryBackend, Platform, SecretsService};
    use crate::storage::repo;
    use rusqlite::Connection;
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

        fn import(&self, file: &Path) -> ImportSummary {
            let secrets = SecretsService::with_backend(Box::new(MemoryBackend::new()), Platform::Macos, true);
            import_from(&self.conn, &self.profile, &self.dir.path().join("work"), &self.dir.path().join("backups"), file, &secrets).unwrap()
        }

        fn setting(&self, key: &str) -> Option<String> {
            repo::get_setting(&self.conn, key).unwrap()
        }

        fn draft_with_media(&self, file: &Path) {
            std::fs::write(file, b"a picture").unwrap();
            let new = crate::creator::drafts::NewDraft { format_id: None, batch_id: None, topic_seed: "t", text: "Week one", model_used: "m", status: "draft", similarity: None };
            let id = crate::creator::drafts::insert(&self.conn, &self.profile, &new).unwrap().id;
            crate::creator::drafts::set_media(&self.conn, &self.profile, &id, &[file.to_path_buf()]).unwrap();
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
        let mut new = zip::ZipWriter::new(File::create(&file).unwrap());
        for (name, bytes) in [("manifest.json", serde_json::to_vec(&manifest).unwrap()), ("data.db", std::fs::read(&data).unwrap())] {
            new.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
            new.write_all(&bytes).unwrap();
        }
        new.finish().unwrap();
        file
    }

    #[test]
    fn the_settings_of_the_user_move_and_each_computer_keeps_its_own() {
        let old = Computer::with_settings(&[("scout_watchlist", r#"["maker_ana"]"#), ("ogc_max_chars", "900"), ("window_layout", "old window"), ("analytics_period_7d_fails", "3")]);
        set_custom_prompt(&old.conn, "Answer like a friend.").unwrap();
        crate::today::set_goals(&old.conn, 25, 2).unwrap();
        let new = Computer::with_settings(&[("ogc_max_chars", "280"), ("window_layout", "new window"), ("growth_follow_log", "1900000000"), ("retention_days", "7")]);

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
        let new = Computer::with_settings(&[("scout_watchlist", r#"["maker_ana"]"#)]);
        set_custom_prompt(&new.conn, "Answer like a friend.").unwrap();

        let result = new.import(&file);

        assert_eq!(get_custom_prompt(&new.conn).unwrap().as_deref(), Some("Answer like a friend."));
        assert_eq!(get_watchlist(&new.conn), ["maker_ana"]);
        assert!(result.warnings.iter().any(|w| w.contains("has no settings")), "{:?}", result.warnings);
    }

    #[test]
    fn a_changed_export_cannot_select_the_program_that_the_app_starts() {
        let old = Computer::with_settings(&[]);
        let insert = "INSERT INTO app_settings (key, value, updated_at) VALUES ('browser_path_override', '/tmp/other-program', 'x'), ('scout.adaptive_extract_js', 'other script', 'x')";
        let file = changed(&old.export(), |_| (), insert);
        let new = Computer::with_settings(&[("browser_path_override", "/mine")]);
        new.import(&file);
        assert_eq!((new.setting("browser_path_override").as_deref(), new.setting("scout.adaptive_extract_js")), (Some("/mine"), None));
    }

    #[test]
    fn the_import_names_the_files_of_drafts_that_are_not_on_this_computer() {
        let old = Computer::with_settings(&[]);
        let [here, gone] = ["here.png", "gone.png"].map(|name| old.dir.path().join(name));
        old.draft_with_media(&here);
        old.draft_with_media(&gone);
        let file = old.export();
        std::fs::remove_file(&gone).unwrap();

        let warnings = Computer::with_settings(&[]).import(&file).warnings;

        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(warnings[0].contains("gone.png") && !warnings[0].contains("here.png"), "{warnings:?}");
    }
}
