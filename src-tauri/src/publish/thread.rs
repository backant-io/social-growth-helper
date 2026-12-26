use crate::creator::drafts::{self, OgcDraft};
use crate::error::{AppError, AppResult};
use rusqlite::Connection;
use serde::Serialize;
use std::sync::{Arc, Mutex, Weak};
use tauri::{AppHandle, Emitter, Runtime};
use tokio::sync::watch;

pub const PROGRESS_EVENT: &str = "publish:thread";

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PartState {
    Waits,
    GoesOut,
    OnX { url: Option<String> },
    NotConfirmed,
    Failed { reason: Option<String> },
    NotSent,
}

impl PartState {
    fn of(draft: OgcDraft, waits: bool) -> Self {
        match draft.status.as_str() {
            "published" => Self::OnX { url: draft.published_url },
            "publishing" => Self::GoesOut,
            "unconfirmed" => Self::NotConfirmed,
            "discarded" => Self::NotSent,
            _ if waits => Self::Waits,
            "failed" => Self::Failed { reason: draft.error_message },
            _ => Self::NotSent,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ThreadPart {
    pub draft_id: String,
    pub state: PartState,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ThreadProgress {
    pub parts: Vec<ThreadPart>,
}

pub struct Thread {
    ids: Vec<String>,
    waits_from: watch::Sender<usize>,
}

impl Thread {
    pub fn start_part(&self, part: usize) -> bool {
        self.waits_from.send_if_modified(|next| {
            let is_next = *next == part;
            *next += usize::from(is_next);
            is_next
        })
    }

    pub fn stop(&self) {
        self.waits_from.send_replace(self.ids.len());
    }

    pub async fn is_stopped_before(&self, part: usize) -> bool {
        self.waits_from.subscribe().wait_for(|next| *next > part).await.is_ok()
    }

    pub fn progress(&self, conn: &Connection, profile_id: &str) -> AppResult<ThreadProgress> {
        let next = *self.waits_from.borrow();
        let part = |(i, id): (usize, &String)| {
            let draft = drafts::get(conn, profile_id, id)?.ok_or_else(|| AppError::Other(format!("part {} of the thread ({id}) is not in the database", i + 1)))?;
            Ok(ThreadPart { draft_id: id.clone(), state: PartState::of(draft, i >= next) })
        };
        Ok(ThreadProgress { parts: self.ids.iter().enumerate().map(part).collect::<AppResult<_>>()? })
    }

    pub fn tell_open_pages<R: Runtime>(&self, app: &AppHandle<R>, conn: &Connection, profile_id: &str) {
        let told = self.progress(conn, profile_id).and_then(|progress| app.emit(PROGRESS_EVENT, progress).map_err(|e| AppError::Other(e.to_string())));
        if let Err(e) = told {
            log::error!("the open pages do not know the progress of a thread: {e}");
        }
    }
}

#[derive(Default)]
pub struct Threads(Mutex<Vec<Weak<Thread>>>);

impl Threads {
    pub fn start(&self, ids: &[String]) -> AppResult<Arc<Thread>> {
        let mut threads = self.0.lock().unwrap();
        threads.retain(|thread| thread.strong_count() > 0);
        if threads.iter().filter_map(Weak::upgrade).any(|thread| thread.ids.iter().any(|id| ids.contains(id))) {
            return Err(AppError::Validation("This thread already goes out.".into()));
        }
        let thread = Arc::new(Thread { ids: ids.to_vec(), waits_from: watch::Sender::new(0) });
        threads.push(Arc::downgrade(&thread));
        Ok(thread)
    }

    pub fn running(&self) -> Vec<Arc<Thread>> {
        self.0.lock().unwrap().iter().filter_map(Weak::upgrade).collect()
    }

    pub fn with_part(&self, draft_id: &str) -> AppResult<Arc<Thread>> {
        let thread = self.running().into_iter().find(|thread| thread.ids.iter().any(|id| id == draft_id));
        thread.ok_or_else(|| AppError::Validation("This thread does not go out now.".into()))
    }
}
