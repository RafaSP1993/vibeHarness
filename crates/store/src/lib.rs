//! Local storage: SQLite with one writer and many readers.

mod allowed;
mod approvals;
pub mod audit;
mod budgets;
mod calls;
mod catalog;
mod conversations;
mod deletion;
mod domains;
mod error;
mod names;
mod open;
mod projects;
mod queue;
mod readers;
mod search;
mod snapshot;
mod stats;
mod waiting;
mod writer;

use std::path::Path;
use std::sync::Arc;

use rusqlite::Connection;

pub use allowed::{AllowedProviders, ProjectProviders};
pub use approvals::{Approval, ApprovalError, Choice};
pub use audit::now;
pub use budgets::{BudgetError, DaySpending, Limits, Reservation, Scope, Spent};
pub use calls::{Call, CallEnd, Setup, StartError};
pub use catalog::{LOCAL, Model};
pub use conversations::{
    ConversationError, Instance, NewMessage, Page, PastReply, PastTurn, Started, Status,
    StoredCall, StoredMessage,
};
pub use deletion::Retention;
pub use error::StoreError;
pub use projects::{Instructions, Project, ProjectError};
use queue::Queue;
pub use search::{Found, Piece};
pub use snapshot::{check_copy, needs_migration, snapshot_of};
pub use stats::{DayCost, ModelStats, StatsFilter, Times};
pub use waiting::{Ended, Hurried, Waiting};

/// A time in UTC milliseconds.
pub type Millis = i64;

/// The application database. Clones share the same connections.
#[derive(Clone, Debug)]
pub struct Store {
    writer: Arc<Queue<writer::Job>>,
    readers: Arc<Queue<readers::Job>>,
}

impl Store {
    /// Opens the database, creating or migrating it if needed.
    /// A damaged or newer file is reported and never changed.
    pub fn open(path: &Path) -> Result<Self, StoreError> {
        let failed = |source| open::io_error(path, source);
        let writer = open::open_writer(path)?;
        let readers = open::open_readers(path)?;
        Ok(Self {
            writer: Arc::new(writer::start(writer).map_err(failed)?),
            readers: Arc::new(readers::start(readers).map_err(failed)?),
        })
    }

    /// Runs `work` in a transaction and returns once it is saved on disk.
    /// If it fails, nothing of it is saved. Dropping the future does not cancel a queued write.
    /// Keep it short: the other writes wait.
    pub async fn write<T, F>(&self, work: F) -> Result<T, StoreError>
    where
        T: Send + 'static,
        F: FnOnce(&Connection) -> Result<T, StoreError> + Send + 'static,
    {
        let (job, result) = writer::job(work);
        self.writer.send(job).await?;
        result.await.unwrap_or(Err(StoreError::Closed))
    }

    /// Runs read-only `work`, without waiting for writes.
    pub async fn read<T, F>(&self, work: F) -> Result<T, StoreError>
    where
        T: Send + 'static,
        F: FnOnce(&Connection) -> Result<T, StoreError> + Send + 'static,
    {
        let (job, result) = readers::job(work);
        self.readers.send(job).await?;
        result.await.unwrap_or(Err(StoreError::Closed))
    }

    /// Finishes the pending jobs and closes the database. Call it before the app ends.
    /// It waits for every running `write` and `read`, so drop those you no longer poll.
    pub async fn close(&self) {
        self.readers.stop();
        self.readers.ended().await;
        // The last one, because a read-only connection cannot empty the write-ahead log.
        self.writer.stop();
        self.writer.ended().await;
    }
}

/// Version of the bundled SQLite library.
pub fn sqlite_version() -> &'static str {
    rusqlite::version()
}
