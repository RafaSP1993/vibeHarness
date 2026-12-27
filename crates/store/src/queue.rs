use std::fmt;
use std::sync::{Mutex, PoisonError};

use tokio::sync::{mpsc, watch};

use crate::StoreError;

/// Jobs that can wait. When it is full, callers wait too.
const CAPACITY: usize = 1024;

/// Sends jobs to worker threads and knows when they have ended.
pub(crate) struct Queue<J> {
    jobs: Mutex<Option<mpsc::Sender<J>>>,
    ended: watch::Receiver<()>,
}

/// A worker keeps this until it ends.
pub(crate) type Alive = watch::Sender<()>;

impl<J> Queue<J> {
    pub(crate) fn new() -> (Self, mpsc::Receiver<J>, Alive) {
        let (sender, receiver) = mpsc::channel(CAPACITY);
        let (alive, ended) = watch::channel(());
        let jobs = Mutex::new(Some(sender));
        (Self { jobs, ended }, receiver, alive)
    }

    pub(crate) async fn send(&self, job: J) -> Result<(), StoreError> {
        let sender = self
            .jobs
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let sender = sender.ok_or(StoreError::Closed)?;
        sender.send(job).await.map_err(|_| StoreError::Closed)
    }

    /// Accepts no more jobs. The workers finish the pending ones.
    pub(crate) fn stop(&self) {
        self.jobs
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
    }

    /// Waits until the workers have ended.
    pub(crate) async fn ended(&self) {
        let mut ended = self.ended.clone();
        while ended.changed().await.is_ok() {}
    }
}

impl<J> fmt::Debug for Queue<J> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Queue").finish_non_exhaustive()
    }
}
