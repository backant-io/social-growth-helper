use super::queue::{self, QueueItem};
use crate::control::EventSink;
use crate::error::AppResult;
use crate::learning::outcomes::parse_ts;
use crate::phase3::TauriSink;
use crate::state::AppState;
use crate::util::now_epoch_secs;
use rusqlite::Connection;
use std::collections::BTreeSet;
use std::ops::Range;
use std::time::Duration;
use tauri::{AppHandle, Manager};

pub const NOTICE_KIND: &str = "queue_due";
const LOOK_EVERY: Duration = Duration::from_secs(30);
const SHOWN_CHARS: usize = 120;

fn came_due(conn: &Connection, profile_id: &str, time: Range<i64>) -> AppResult<Vec<QueueItem>> {
    let mut threads = BTreeSet::new();
    let mut items = queue::list(conn, profile_id)?;
    items.retain(|item| {
        let is_due = item.scheduled_for.as_deref().and_then(parse_ts).is_some_and(|at| time.contains(&at));
        is_due && item.thread_id.as_ref().is_none_or(|thread| threads.insert(thread.clone()))
    });
    Ok(items)
}

pub fn spawn(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let mut start = now_epoch_secs();
        loop {
            tokio::time::sleep(LOOK_EVERY).await;
            let end = now_epoch_secs();
            let state = app.state::<AppState>();
            let due = came_due(&state.db.lock().unwrap(), &state.profile_id, start..end);
            match due {
                Ok(items) => {
                    start = end;
                    items.iter().for_each(|item| remind(&app, item));
                }
                Err(e) => log::error!("the times of the queue were not read: {e}"),
            }
        }
    });
}

fn remind(app: &AppHandle, item: &QueueItem) {
    let text: String = item.draft.edited_text.chars().take(SHOWN_CHARS).collect();
    TauriSink(app.clone()).emit("notify", serde_json::json!({ "kind": NOTICE_KIND, "title": "A post from your queue is ready", "body": text }));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::creator::create_blank;
    use crate::formats::repo::testing::db;

    #[test]
    fn a_post_of_the_queue_gives_one_reminder_at_its_time() {
        let (conn, pid, _dir) = db();
        let id = |text: &str| create_blank(&conn, &pid, None, text).unwrap().id;
        let nine = parse_ts("2026-03-01T09:00:00Z").unwrap();
        queue::enqueue(&conn, &pid, &id("at nine"), Some("2026-03-01T09:00:00Z")).unwrap();
        queue::enqueue(&conn, &pid, &id("at ten"), Some("2026-03-01T10:00:00Z")).unwrap();
        queue::enqueue(&conn, &pid, &id("no time"), None).unwrap();
        for item in queue::enqueue_thread(&conn, &pid, &[id("part one"), id("part two")], 0).unwrap() {
            queue::reschedule(&conn, &pid, &item.id, Some("2026-03-01T09:00:10Z")).unwrap();
        }
        let due = |time: Range<i64>| came_due(&conn, &pid, time).unwrap().into_iter().map(|item| item.draft.edited_text).collect::<Vec<_>>();
        assert_eq!(due(nine - 60..nine), Vec::<String>::new());
        assert_eq!(due(nine..nine + 30), ["at nine", "part one"]);
        assert_eq!(due(nine + 30..nine + 60), Vec::<String>::new());
        assert_eq!(due(nine + 60..nine + 7200), ["at ten"], "also after the computer slept");
    }
}
