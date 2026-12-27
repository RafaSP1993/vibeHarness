use std::sync::{Arc, Mutex, PoisonError};
use std::{io, thread};

use rusqlite::Connection;
use tokio::sync::oneshot;

use crate::StoreError;
use crate::queue::Queue;
use crate::writer::catch;

pub(crate) type Job = Box<dyn FnOnce(&Connection) + Send>;

/// Starts one thread for each read-only connection.
pub(crate) fn start(connections: Vec<Connection>) -> io::Result<Queue<Job>> {
    let (queue, jobs, alive) = Queue::<Job>::new();
    let shared = Arc::new((Mutex::new(jobs), alive));
    for connection in connections {
        let shared = shared.clone();
        thread::Builder::new()
            .name("store-reader".into())
            .spawn(move || {
                let next = || {
                    let mut jobs = shared.0.lock().unwrap_or_else(PoisonError::into_inner);
                    jobs.blocking_recv()
                };
                while let Some(job) = next() {
                    job(&connection);
                }
                drop(connection);
                drop(shared);
            })?;
    }
    Ok(queue)
}

pub(crate) fn job<T, F>(work: F) -> (Job, oneshot::Receiver<Result<T, StoreError>>)
where
    T: Send + 'static,
    F: FnOnce(&Connection) -> Result<T, StoreError> + Send + 'static,
{
    let (sender, receiver) = oneshot::channel();
    let job: Job = Box::new(move |connection| {
        // The caller may have stopped waiting.
        let _ = sender.send(in_snapshot(connection, work));
    });
    (job, receiver)
}

/// All queries of one job see the same moment of the database.
fn in_snapshot<T>(
    connection: &Connection,
    work: impl FnOnce(&Connection) -> Result<T, StoreError>,
) -> Result<T, StoreError> {
    connection.execute_batch("BEGIN")?;
    let result = catch(|| work(connection));
    if !connection.is_autocommit() {
        connection.execute_batch("ROLLBACK")?;
    }
    result
}
