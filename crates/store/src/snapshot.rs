//! Copies of the database as one file, also while it is used.

use std::path::{Path, PathBuf};
use std::{fs, io};

use rusqlite::backup::{Backup, StepResult};
use rusqlite::{Connection, OpenFlags};

use crate::open::{BUSY_TIMEOUT, MIGRATIONS, check_existing, explain, file_size, io_error};
use crate::{Store, StoreError};

impl Store {
    /// Copies the database to one file, replacing it. The writes do not wait.
    pub async fn snapshot(&self, to: &Path) -> Result<(), StoreError> {
        let to = to.to_owned();
        self.read(move |connection| copy(connection, &to)).await
    }
}

/// Copies a database that is not open, without changing its version.
pub fn snapshot_of(path: &Path, to: &Path) -> Result<(), StoreError> {
    check_existing(path)?;
    // It writes, because a WAL that was left behind has to be read.
    let connection = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE)
        .map_err(|error| explain(path, error))?;
    connection.busy_timeout(BUSY_TIMEOUT)?;
    copy(&connection, to)
}

/// If opening the database would change its version.
pub fn needs_migration(path: &Path) -> Result<bool, StoreError> {
    if file_size(path)? == 0 {
        return Ok(false);
    }
    check_existing(path)?;
    let connection = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE)
        .map_err(|error| explain(path, error))?;
    let version = version(&connection).map_err(|error| explain(path, error))?;
    Ok(version > 0 && version < MIGRATIONS.len())
}

/// Checks that a copy is a whole database of this app.
pub fn check_copy(path: &Path) -> Result<(), StoreError> {
    if file_size(path)? == 0 && fs::metadata(path).is_err() {
        return Err(io_error(path, io::ErrorKind::NotFound.into()));
    }
    let failed = |error| explain(path, error);
    let corrupt = || StoreError::Corrupt { path: path.into() };
    check_existing(path)?;
    let connection =
        Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(failed)?;
    if version(&connection).map_err(failed)? == 0 {
        return Err(corrupt());
    }
    let found: String = connection
        .query_row("PRAGMA quick_check(1)", [], |row| row.get(0))
        .map_err(failed)?;
    let orphans = connection
        .prepare("PRAGMA foreign_key_check")
        .and_then(|mut check| check.exists([]))
        .map_err(failed)?;
    if found == "ok" && !orphans {
        Ok(())
    } else {
        Err(corrupt())
    }
}

fn version(connection: &Connection) -> rusqlite::Result<usize> {
    connection.pragma_query_value(None, "user_version", |row| row.get(0))
}

/// In a single step, which reads the database as it is at one moment.
fn copy(from: &Connection, to: &Path) -> Result<(), StoreError> {
    for left in [to.to_owned(), beside(to, "-wal"), beside(to, "-shm")] {
        match fs::remove_file(&left) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => {
                return Err(io_error(&left, error));
            }
            _ => {}
        }
    }
    let failed = |error| explain(to, error);
    let mut copy = Connection::open(to).map_err(failed)?;
    let step = Backup::new(from, &mut copy)
        .and_then(|backup| backup.step(-1))
        .map_err(failed)?;
    if step != StepResult::Done {
        return Err(io_error(to, io::Error::other("the database is busy")));
    }
    // One single file, without a WAL next to it.
    copy.pragma_update(None, "journal_mode", "DELETE")
        .map_err(failed)?;
    copy.close().map_err(|(_, error)| failed(error))
}

fn beside(path: &Path, end: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(end);
    name.into()
}
