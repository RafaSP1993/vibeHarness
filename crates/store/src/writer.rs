use std::panic::{AssertUnwindSafe, catch_unwind};
use std::{io, thread};

use rusqlite::{Connection, ffi};
use tokio::sync::{mpsc, oneshot};

use crate::StoreError;
use crate::queue::Queue;

/// Jobs that share one commit, at most.
const BATCH: usize = 64;

/// Runs inside the shared transaction. With an error, it only reports it.
pub(crate) type Job = Box<dyn FnOnce(rusqlite::Result<&Connection>) -> Reply + Send>;
/// Answers the caller once the result of the commit is known.
type Reply = Box<dyn FnOnce(rusqlite::Result<()>) + Send>;

pub(crate) fn start(connection: Connection) -> io::Result<Queue<Job>> {
    let (queue, mut jobs, alive) = Queue::new();
    thread::Builder::new()
        .name("store-writer".into())
        .spawn(move || {
            run(&connection, &mut jobs);
            drop(connection);
            drop(alive);
        })?;
    Ok(queue)
}

pub(crate) fn job<T, F>(work: F) -> (Job, oneshot::Receiver<Result<T, StoreError>>)
where
    T: Send + 'static,
    F: FnOnce(&Connection) -> Result<T, StoreError> + Send + 'static,
{
    let (sender, receiver) = oneshot::channel();
    let job: Job = Box::new(move |connection| {
        let result = connection
            .map_err(StoreError::from)
            .and_then(|connection| in_savepoint(connection, work));
        Box::new(move |commit| {
            let result = result.and_then(|value| commit.map(|()| value).map_err(StoreError::from));
            // The caller may have stopped waiting.
            let _ = sender.send(result);
        })
    });
    (job, receiver)
}

fn run(connection: &Connection, jobs: &mut mpsc::Receiver<Job>) {
    let mut batch = Vec::with_capacity(BATCH);
    while jobs.blocking_recv_many(&mut batch, BATCH) > 0 {
        let mut pending = batch.drain(..);
        while pending.len() > 0 {
            commit_together(connection, &mut pending);
        }
    }
}

/// Runs jobs in one transaction. Stops early if the transaction is lost.
fn commit_together(connection: &Connection, jobs: &mut dyn Iterator<Item = Job>) {
    let mut replies: Vec<Reply> = Vec::with_capacity(BATCH);
    let result = match connection.execute_batch("BEGIN IMMEDIATE") {
        Ok(()) => {
            for job in jobs {
                replies.push(job(Ok(connection)));
                if connection.is_autocommit() {
                    break;
                }
            }
            commit(connection)
        }
        Err(error) => {
            replies.extend(jobs.map(|job| job(Err(copy(&error)))));
            Err(error)
        }
    };
    for reply in replies {
        reply(result.as_ref().copied().map_err(copy));
    }
}

fn commit(connection: &Connection) -> rusqlite::Result<()> {
    if connection.is_autocommit() {
        // SQLite undid the whole transaction, for example because the disk is full.
        let code = ffi::Error::new(ffi::SQLITE_ABORT_ROLLBACK);
        return Err(rusqlite::Error::SqliteFailure(code, None));
    }
    let result = connection.execute_batch("COMMIT");
    if result.is_err() {
        roll_back(connection);
    }
    result
}

fn in_savepoint<T>(
    connection: &Connection,
    work: impl FnOnce(&Connection) -> Result<T, StoreError>,
) -> Result<T, StoreError> {
    connection.execute_batch("SAVEPOINT job")?;
    let result = catch(|| work(connection)).and_then(|value| {
        connection.execute_batch("RELEASE job")?;
        Ok(value)
    });
    if result.is_err()
        && connection
            .execute_batch("ROLLBACK TO job; RELEASE job")
            .is_err()
    {
        // Without its savepoint, a failed job cannot be separated from the others.
        roll_back(connection);
    }
    result
}

fn roll_back(connection: &Connection) {
    if !connection.is_autocommit() {
        let _ = connection.execute_batch("ROLLBACK");
    }
}

pub(crate) fn catch<T>(work: impl FnOnce() -> Result<T, StoreError>) -> Result<T, StoreError> {
    catch_unwind(AssertUnwindSafe(work)).unwrap_or(Err(StoreError::Panicked))
}

/// `rusqlite::Error` is not `Clone`, and each job needs its own.
fn copy(error: &rusqlite::Error) -> rusqlite::Error {
    let code = error
        .sqlite_error()
        .copied()
        .unwrap_or(ffi::Error::new(ffi::SQLITE_ERROR));
    rusqlite::Error::SqliteFailure(code, Some(error.to_string()))
}
