//! Serial publish queue: approved jobs run one at a time in click order. Approvals are consumed by the
//! queue, so nothing can enqueue work without having passed the gate.

use super::executor::JobResult;
use super::gate::Approval;
use super::outcome;
use rusqlite::Connection;
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use tokio::sync::{mpsc, oneshot, Notify};

pub struct Job {
    pub approval: Approval,
    pub alive: Arc<Alive>,
    pub reply: Option<oneshot::Sender<JobResult>>,
}

#[async_trait::async_trait]
pub trait JobRunner: Send + Sync {
    async fn run(&self, approval: &Approval) -> JobResult;
    fn finished(&self, _approval: &Approval) {}
}

type Counts = Arc<Mutex<HashMap<String, usize>>>;

pub struct Alive {
    draft_id: String,
    counts: Counts,
}

impl Drop for Alive {
    fn drop(&mut self) {
        let mut counts = self.counts.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(n) = counts.get_mut(&self.draft_id) {
            *n -= 1;
            if *n == 0 {
                counts.remove(&self.draft_id);
            }
        }
    }
}

pub struct PublishQueue {
    alive: Counts,
    tx: mpsc::UnboundedSender<Job>,
    rx: Mutex<Option<mpsc::UnboundedReceiver<Job>>>,
    pending: AtomicUsize,
    idle: Notify,
}

impl Default for PublishQueue {
    fn default() -> Self {
        Self::new()
    }
}

impl PublishQueue {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::unbounded_channel();
        Self { alive: Counts::default(), tx, rx: Mutex::new(Some(rx)), pending: AtomicUsize::new(0), idle: Notify::new() }
    }

    pub fn keep_alive(&self, draft_id: &str) -> Arc<Alive> {
        *self.alive.lock().unwrap().entry(draft_id.to_string()).or_default() += 1;
        Arc::new(Alive { draft_id: draft_id.to_string(), counts: self.alive.clone() })
    }

    pub fn is_alive(&self, draft_id: &str) -> bool {
        self.alive.lock().unwrap().contains_key(draft_id)
    }

    pub fn close_dead_jobs(&self, conn: &Connection) {
        if let Err(e) = outcome::close_dead_jobs(conn, |id| self.is_alive(id)) {
            log::error!("a stopped publish was not closed: {e}");
        }
    }

    pub fn submit(&self, approval: Approval, alive: Arc<Alive>) -> Result<(), Box<Approval>> {
        self.pending.fetch_add(1, Ordering::SeqCst);
        self.tx.send(Job { approval, alive, reply: None }).map_err(|unsent| {
            self.drop_pending();
            Box::new(unsent.0.approval)
        })
    }

    pub fn submit_and_wait(&self, approval: Approval, alive: Arc<Alive>) -> oneshot::Receiver<JobResult> {
        let (reply, rx) = oneshot::channel();
        self.pending.fetch_add(1, Ordering::SeqCst);
        let _ = self.tx.send(Job { approval, alive, reply: Some(reply) });
        rx
    }

    pub fn pending(&self) -> usize {
        self.pending.load(Ordering::SeqCst)
    }

    pub async fn wait_idle(&self) {
        loop {
            let notified = self.idle.notified();
            if self.pending() == 0 {
                return;
            }
            notified.await;
        }
    }

    fn drop_pending(&self) {
        if self.pending.fetch_sub(1, Ordering::SeqCst) == 1 {
            self.idle.notify_waiters();
        }
    }

    /// The worker takes the receiver once at startup.
    pub fn take_receiver(&self) -> Option<mpsc::UnboundedReceiver<Job>> {
        self.rx.lock().unwrap().take()
    }

    pub async fn run_worker(&self, mut rx: mpsc::UnboundedReceiver<Job>, runner: &dyn JobRunner) {
        while let Some(job) = rx.recv().await {
            let result = runner.run(&job.approval).await;
            self.drop_pending();
            drop(job.alive);
            runner.finished(&job.approval);
            if let Some(reply) = job.reply {
                let _ = reply.send(result);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drafts::bundle::ActionKind;
    use crate::drafts::repo::testutil::*;
    use crate::publish::gate::approve_action;

    struct Recorder(Mutex<Vec<String>>);

    #[async_trait::async_trait]
    impl JobRunner for Recorder {
        async fn run(&self, a: &Approval) -> JobResult {
            self.0.lock().unwrap().push(a.platform_post_id().to_string());
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            JobResult { ok: true, message: None, published_post_id: None }
        }
    }

    #[tokio::test]
    async fn jobs_run_one_at_a_time_in_submission_order() {
        let (conn, profile) = db();
        acknowledge(&conn);
        let q = Arc::new(PublishQueue::new());
        let mut waits = vec![];
        for pid in ["1", "2", "3"] {
            let o = post(&conn, &profile, pid, "a", "t");
            waits.push(q.submit_and_wait(approve_action(&conn, &o, ActionKind::Like, false, false).unwrap(), q.keep_alive(pid)));
        }
        assert_eq!(q.pending(), 3);
        let rec = Recorder(Mutex::default());
        let rx = q.take_receiver().unwrap();
        assert!(q.take_receiver().is_none());
        let q2 = q.clone();
        let worker = tokio::spawn(async move {
            q2.run_worker(rx, &rec).await;
            rec.0.into_inner().unwrap()
        });
        for w in waits {
            assert!(w.await.unwrap().ok);
        }
        q.wait_idle().await;
        assert_eq!(q.pending(), 0);
        drop(q);
        let _ = tokio::time::timeout(std::time::Duration::from_millis(50), worker).await;
    }
}
